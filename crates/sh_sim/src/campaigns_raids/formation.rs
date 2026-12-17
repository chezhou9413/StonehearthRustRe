use glam::{IVec3, Vec3};
use sh_assets::vanilla::raids::{Departure, Group, Party, PartyRole};
use crate::{BulletinKind, GameWorld, MonsterKind};
use crate::campaigns_orcs::orc_kind;
use super::{Raid, SIM_SECONDS_PER_HOUR, Warband};

//骨架由种群决定，具体属性、掉落和装备按成员的调校模板读取。
fn kind(role: PartyRole) -> MonsterKind {
    match role {
        PartyRole::Orc(rank) => orc_kind(rank),
        PartyRole::Entling => MonsterKind::Entling,
        PartyRole::Alligator => MonsterKind::Alligator,
        PartyRole::Wolf => MonsterKind::Wolf,
        PartyRole::StoneGolem => MonsterKind::StoneGolem,
        PartyRole::LittleStoneGolem => MonsterKind::LittleStoneGolem,
        PartyRole::Zilla => MonsterKind::Zilla,
        PartyRole::Skeleton => MonsterKind::Skeleton,
        PartyRole::Zombie => MonsterKind::Zombie,
    }
}

impl GameWorld {
    //不能出发的任务不占权重，亡灵按出发时的游戏时钟判断。
    fn choose_ambient<'a>(&mut self, choices: &'a [Party]) -> Option<&'a Party> {
        let minute = (self.calendar.hour * 60.0).floor() as u16;
        let biome = self.biome.key();
        let eligible = choices.iter().filter(|p| {
            p.biome.as_deref().is_none_or(|key| key == biome)
                && !p.blocked_hours.is_some_and(|[min, max]| (u16::from(min) * 60..=u16::from(max) * 60).contains(&minute))
        });
        let total = eligible.clone().map(|p| p.weight).sum::<u32>();
        if total == 0 { return None; }
        let mut pick = self.loot_count([0, total - 1]);
        for p in eligible {
            if pick < p.weight { return Some(p); }
            pick -= p.weight;
        }
        unreachable!("袭击编队权重总和与候选集一致")
    }

    //手动召袭显示结果，自然袭击由首次目击的小队成员触发警报。
    pub(super) fn send_ambient_party(&mut self, owner: u8, tier: usize, manual: Option<String>) {
        let data = self.resources.vanilla.clone().expect("袭击需要编队数据");
        let choice = self.choose_ambient(&data.raid_parties.tiers[tier].choices);
        let result = choice.and_then(|party| self.deploy_ambient_party(owner, party, manual.is_some(), data.raid_parties.departure));
        let Some(metric) = manual else { return };
        let (title, text, point) = if let Some((wave, count, pos)) = result {
            (format!("敌袭警报 · 第 {wave} 波"),
                format!("本城{metric}，召来第 {} 档袭击，共 {count} 名敌人。", tier + 1), Some(pos))
        } else {
            let reason = if let Some(p) = choice {
                let [near, far] = p.distance;
                format!("距本城 {near} 至 {far} 格的荒野中没有足够空间让整队抵达。")
            } else { "当前群系或时段没有可出发的队伍。".to_owned() };
            ("袭击者无法抵达".to_owned(), reason, None)
        };
        let category = if point.is_some() { BulletinKind::Alert } else { BulletinKind::Info };
        let id = self.push_bulletin(category, title, text, None, Vec::new());
        if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == id) {
            b.recipient = Some(owner);
            b.focus_pos = point;
        }
    }

    //先为整队分配连通且不重叠的地面，所有成员都有落点后才建立波次。
    pub(super) fn deploy_ambient_party(&mut self, owner: u8, party: &Party, manual: bool,
        departure: Departure) -> Option<(u32, usize, [f32; 3])> {
        self.topology.ensure_fresh(&mut self.terrain);
        let regions: Vec<_> = self.citizens.iter().filter(|c| c.owner == owner && !c.is_incapacitated())
            .map(|c| self.topology.region_of(c.cell_pos())).filter(|&region| region != 0).collect();
        if regions.is_empty() { return None; }
        let origin = self.pillage_site(owner, party.distance, &regions)?;
        let region = self.topology.region_of(origin);
        let destination = self.pillage_site(owner, party.pillage, &[region])?;
        let run = self.town(owner).raid_runs.get(&party.key).copied().unwrap_or(0) + 1;
        let (wave, count) = self.form_encounter(owner, origin, &party.groups, run, &[])?;
        let center = (origin.as_vec3() + Vec3::new(0.5, 0.0, 0.5)).to_array();
        let data = self.resources.vanilla.as_ref().expect("袭击需要战役数据");
        let mut band = Warband::new(owner, wave, destination, self.sim_time, &data.tribute.aftermath.invasion);
        if manual { band.reveal(); }
        self.campaigns.raiders.push(Raid {
            band, pillage: party.pillage, sighting: party.sighting.clone(), leaving: Vec::new(),
            cleanup: self.sim_time + departure.lifetime * SIM_SECONDS_PER_HOUR, departure: departure.delay,
        });
        if party.groups.iter().any(|g| g.scale.is_some()) {
            self.town_mut(owner).raid_runs.insert(party.key.clone(), run);
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        Some((wave, count, center))
    }

    //袭击、野外守军和兽群共用落位与调校，预留火塘等不能站人的格子。
    pub(crate) fn form_encounter(&mut self, owner: u8, origin: IVec3, groups: &[Group], run: u32,
        blocked: &[[i32; 2]]) -> Option<(u32, usize)> {
        let town = self.players.iter().find(|p| p.player_id == owner)?;
        let home = Vec3::from_array(town.camp_center);
        let worth = town.net_worth;
        let region = self.topology.region_of(origin);
        let mut squad = Vec::new();
        let mut members = Vec::new();
        let mut occupied = std::collections::HashSet::new();
        for group in groups {
            let [x, z] = group.offset;
            let center = origin + IVec3::new(x, 0, z);
            let counts = if let Some((factor, cap)) = group.scale {
                let scale = factor.powi((run.min(cap) - 1) as i32);
                group.count.map(|n| (n as f32 * scale).round() as u32)
            } else { group.count };
            let end = members.len() + self.loot_count(counts) as usize;
            for p in self.placement_cells(center, 0, group.radius) {
                if members.len() == end { break; }
                if blocked.contains(&[p.x - origin.x, p.z - origin.z]) { continue; }
                let Some((pos, area)) = self.encounter_ground(p.x, p.z) else { continue };
                if area != region || self.is_plot_blocked_by_obstacle(Vec3::from_array(pos).floor().as_ivec3())
                    || !occupied.insert((p.x, p.z)) { continue; }
                members.push((pos, group));
                squad.push(kind(group.role));
            }
            if members.len() != end { return None; }
        }
        if squad.is_empty() { return None; }
        let center = (origin.as_vec3() + Vec3::new(0.5, 0.0, 0.5)).to_array();
        let start = self.hostiles.len();
        let wave = self.spawn_town_squad(Some(owner), center, &squad, squad.len());
        let data = self.resources.vanilla.as_ref().expect("野外队伍需要怪物模板");
        for (h, (pos, group)) in self.hostiles[start..].iter_mut().zip(members) {
            let key = &group.template;
            h.guard = group.leash.map(|leash| crate::combat::Guard { leash, leave: None });
            h.raiding = h.guard.is_none();
            let unit = &data.monsters_gm.monsters[key];
            h.pos = pos;
            h.spawn_pos = pos;
            h.yaw = (home.x - pos[0]).atan2(home.z - pos[2]);
            h.assign_template(unit, worth, self.game_mode, data);
        }
        Some((wave, squad.len()))
    }
}

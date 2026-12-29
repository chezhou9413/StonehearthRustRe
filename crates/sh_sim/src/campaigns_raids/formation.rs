use sh_assets::i18n::{self as lang, ExpectText as _};
use glam::{IVec3, Vec3};
use sh_assets::vanilla::raids::{Departure, Group, Party, PartyRole};
use crate::{BulletinKind, GameWorld, MonsterKind};
use sh_assets::modifiers::Raid as RaidSettings;
use crate::campaigns_orcs::orc_kind;
use super::{PendingRaid, Raid, SIM_SECONDS_PER_HOUR, Warband};

//选址和实际编队使用相同的散开范围。
fn raid_radius(radius: i32, settings: RaidSettings) -> i32 {
    radius.saturating_mul(settings.radius).saturating_add(settings.padding)
}

//编队最外缘为组中心的偏移加散开半径。
fn spread(party: &Party, settings: RaidSettings) -> i32 {
    party.groups.iter().map(|g| g.offset[0].abs().max(g.offset[1].abs()) + raid_radius(g.radius, settings)).max()
        .expect_text("sim.campaigns_raids.s_least_one_group_attack")
}

//骨架由种群决定，具体属性、掉落和装备按成员的调校模板读取。
pub(crate) fn kind(role: PartyRole) -> MonsterKind {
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
        let calendar = self.calendar.clone();
        let biome = self.biome.slot;
        let eligible = choices.iter().filter(|p| {
            (p.biomes.is_empty() || p.biomes.contains(&biome))
                && !p.blocked_hours.is_some_and(|hours| calendar.in_encounter_hours(hours))
        });
        let total = eligible.clone().map(|p| p.weight).sum::<u32>();
        if total == 0 { return None; }
        let mut pick = self.loot_count([0, total - 1]);
        for p in eligible {
            if pick < p.weight { return Some(p); }
            pick -= p.weight;
        }
        unreachable!("{}", lang::tr("sim.campaigns_raids.sum_weight_attack_team_same"))
    }

    //手动召袭先检查一批位置，尚未找到入口时和自然袭击一起排队。
    pub(super) fn send_ambient_party(&mut self, owner: u8, tier: usize, manual: Option<String>) {
        let data = self.resources.vanilla.clone().expect_text("sim.campaigns_raids.attack_requires_data_formation");
        let Some(party) = self.choose_ambient(&data.raid_parties.tiers[tier].choices) else {
            if manual.is_some() {
                self.report_failed_raid(owner, "i18n(sim.campaigns_raids.teams_current_group_time_frame)".into());
            }
            return;
        };
        let immediate = manual.is_some() && self.campaigns.raid_searches.is_empty();
        let announcement = manual.map(|metric| lang::message("sim.campaigns_raids.city_called_d_serial_assault", &[format_args!("{metric}"), format_args!("{}", tier + 1)]));
        self.queue_raid_search(owner, Some((tier, party.key.clone())), announcement);
        if immediate { self.advance_raid_search(); }
    }

    //仅向发起召袭的玩家报告最终结果，自然袭击仍由首次目击触发警报。
    fn report_failed_raid(&mut self, owner: u8, text: String) {
        self.push_bulletin_for(owner, BulletinKind::Info, "i18n(sim.campaigns_raids.attackers_t_get)".into(), text, None, Vec::new());
    }

    //队伍只抽取一次。多次森林反击分别排队，不能覆盖尚未完成的选址。
    pub(super) fn queue_raid_search(&mut self, owner: u8, party: Option<(usize, String)>, announcement: Option<String>) {
        self.campaigns.raid_searches.push_back(PendingRaid {
            owner, party, announcement, search: crate::encounter_ground::OutskirtsSearch::new(),
        });
    }

    //每步只推进一个在线城镇的队伍，末尾续排。读档和重连时从剩余次数继续。
    pub(super) fn advance_raid_search(&mut self) {
        let queue = &mut self.campaigns.raid_searches;
        let Some(index) = queue.iter().position(|r| {
            self.players.iter().any(|p| p.player_id == r.owner && p.online && p.is_camp_placed)
                && (r.announcement.is_some() || self.tick_count >= self.towns[r.owner as usize].raid_rest_until
                    && !self.campaigns.raiders.iter().any(|active| active.band.owner == r.owner))
        }) else { return };
        let mut req = queue.remove(index).expect_text("sim.campaigns_raids.team_still_line");
        let data = self.resources.vanilla.clone().expect_text("sim.campaigns_raids.attack_requires_data_formation");
        let rules = &data.raid_parties;
        let (party, departure) = if let Some((tier, key)) = &req.party {
            let Some(party) = rules.tiers.get(*tier).and_then(|t| t.choices.iter().find(|p| &p.key == key)) else {
                log::error!("{}", lang::trf("sim.campaigns_raids.town_we_ve_got_get", &[format_args!("{}", req.owner), format_args!("{}", tier + 1), format_args!("{key}")]));
                return;
            };
            (party, rules.departure)
        } else { (&rules.forest.wrath, rules.forest.departure) };
        let settings = self.raid_settings();
        if let Some(origin) = req.search.entrance(self, req.owner, party.distance, spread(party, settings))
            && let Some((wave, pos)) = self.deploy_ambient_party(req.owner, party, origin, req.announcement.is_some(), departure) {
            self.mark_raid(req.owner);
            if let Some(text) = req.announcement {
                self.announce_raid(req.owner, wave, None, "i18n(sim.campaigns_raids.contact_alert)".into(), text, pos, true);
            }
            return;
        }
        if req.search.pending() {
            self.campaigns.raid_searches.push_back(req);
        } else if req.announcement.is_some() {
            let [near, far] = party.distance;
            self.report_failed_raid(req.owner,
                lang::message("sim.campaigns_raids.out_territory_gane_doesn_t", &[format_args!("{near}"), format_args!("{far}")]));
        } else {
            log::debug!("{}", lang::trf("sim.campaigns_raids.town_found_ground_connected_attack", &[format_args!("{}", req.owner), format_args!("{}", party.key)]));
        }
    }

    //先为整队分配连通且不重叠的地面，所有成员都有落点后才建立波次。
    fn deploy_ambient_party(&mut self, owner: u8, party: &Party, origin: IVec3, manual: bool,
        departure: Departure) -> Option<(u32, [f32; 3])> {
        let region = self.topology.region_of(origin);
        let destination = self.pillage_site(owner, party.pillage, &[region])?;
        let run = self.town(owner).raid_runs.get(&party.key).copied().unwrap_or(0) + 1;
        let settings = self.raid_settings();
        let scaled_groups = (settings.count != 1 || settings.radius != 1 || settings.padding != 0).then(|| party.groups.iter().cloned().map(|mut g| {
            g.count = g.count.map(|n| n.saturating_mul(settings.count));
            g.radius = raid_radius(g.radius, settings);
            g
        }).collect::<Vec<_>>());
        let (wave, _) = self.form_encounter(owner, origin, scaled_groups.as_deref().unwrap_or(&party.groups), run, &[])?;
        let center = (origin.as_vec3() + Vec3::new(0.5, 0.0, 0.5)).to_array();
        let data = self.resources.vanilla.as_ref().expect_text("sim.campaigns_raids.attack_requires_battle_data");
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
        Some((wave, center))
    }

    //袭击、野外守军和兽群共用落位与调校，预留火塘等不能站人的格子。
    pub(crate) fn form_encounter(&mut self, owner: u8, origin: IVec3, groups: &[Group], run: u32,
        blocked: &[[i32; 2]]) -> Option<(u32, usize)> {
        let town = self.players.iter().find(|p| p.player_id == owner)?;
        let home = Vec3::from_array(town.camp_center);
        let worth = self.town(owner).scores.net_worth();
        let region = self.topology.region_of(origin);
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
            }
            if members.len() != end { return None; }
        }
        let count = members.len();
        if count == 0 { return None; }
        self.wave_counter += 1;
        let data = self.resources.vanilla.clone().expect_text("sim.campaigns_raids.field_team_needs_monster_template");
        //只有按军力成长的兵种才需要统计本城军力，同队只清点一次。
        let mut military = None;
        let early = self.resources.creatures.early_hard_raid;
        let small_town = self.game_mode == crate::GameModeKind::Hard && self.city_tier(owner) == 1
            && self.immigration_capacity(owner).0 <= early.max_population;
        for (i, (pos, group)) in members.into_iter().enumerate() {
            let def = &data.monsters_gm.monsters[&group.template];
            let score = if def.military.is_some() {
                *military.get_or_insert_with(|| self.town_military_strength(owner))
            } else { worth };
            let mut h = self.raid_member(Some(owner), kind(group.role), pos, score, Some(def.key.clone()), i);
            if small_town && !h.kind.is_boss() && group.leash.is_none() {
                h.max_hp *= early.health;
                h.hp = h.max_hp;
                h.stats.power *= early.attack;
            }
            h.guard = group.leash.map(|leash| crate::combat::Guard { leash, leave: None });
            h.raiding = h.guard.is_none();
            h.yaw = (home.x - pos[0]).atan2(home.z - pos[2]);
            self.hostiles.push(h);
        }
        Some((self.wave_counter, count))
    }
}

use sh_assets::i18n::{self as lang, ExpectText as _};
use glam::{IVec3, Vec3};
use sh_assets::vanilla::orc_war::Group;

use super::{Chapter, GameWorld, Progress, Role, Rules, Stage, Tier};
use crate::campaigns_tribute::scouts::prop;
use crate::{CampKind, HostileUnit, MonsterKind, SimEvent};

//行动和动画使用已有的种族控制器，具体数值和服装来自该成员的调校。
pub(crate) fn kind(role: Role) -> MonsterKind {
    match role {
        Role::Archer | Role::Scout | Role::Elite | Role::Master | Role::General => MonsterKind::KoboldArcher,
        Role::KoboldThief => MonsterKind::KoboldThief,
        Role::KoboldWolf => MonsterKind::KoboldWolf,
        Role::Worker => MonsterKind::OrcWorker,
        Role::Footman => MonsterKind::OrcFootman,
        Role::Knight => MonsterKind::OrcKnight,
        Role::Cleric => MonsterKind::OrcCleric,
        Role::Thief => MonsterKind::OrcThief,
        Role::Warchief => MonsterKind::OrcWarchief,
        Role::Tank => MonsterKind::OgreTank,
        Role::Breaker => MonsterKind::OgreDestroyer,
        Role::Guard => MonsterKind::GoblinGuard,
        Role::GoblinWorker => MonsterKind::GoblinWorker,
        Role::Wolf => MonsterKind::GoblinWolf,
    }
}

impl Progress {
    //已结束的营地仍可清剿，守军保持各自的驻防半径。
    pub(crate) fn guard_tier(&self, id: u32) -> Option<Tier> {
        self.units.get(&id).map(|&(_, tier)| tier)
    }
}

impl GameWorld {
    //按分组位置布置队员，先完成整队选址，避免生成缺失首领的营地。
    pub(super) fn khan_positions(&mut self, center: [f32; 3], groups: &[Group]) -> Option<Vec<(Role, [f32; 3])>> {
        let origin = Vec3::from_array(center).floor().as_ivec3();
        let region = self.topology.region_of(origin);
        if region == 0 { return None; }
        let mut members = Vec::new();
        for group in groups {
            let [x, z] = group.offset;
            let anchor = origin + IVec3::new(x, 0, z);
            let goal = members.len() + self.loot_count(group.counts) as usize;
            for p in self.placement_cells(anchor, 0, group.radius) {
                if members.len() == goal { break; }
                let Some((pos, area)) = self.encounter_ground(p.x, p.z) else { continue };
                if area != region || members.iter().any(|&(_, at)| pos == at)
                    || self.is_plot_blocked_by_obstacle(Vec3::from_array(pos).floor().as_ivec3()) { continue; }
                members.push((group.role, pos));
            }
            if members.len() != goal { return None; }
        }
        Some(members)
    }

    //营地和袭扰队在最终落点直接创建，按实体编号登记角色与首领。
    pub(crate) fn place_khan_units(&mut self, owner: u8, tier: Tier, camp: Option<u32>, members: Vec<(Role, [f32; 3])>, rules: &Rules) -> u32 {
        let worth = self.town(owner).scores.net_worth();
        let home = self.player_camp(owner);
        if camp.is_none() { self.wave_counter += 1; }
        let mut leader = None;
        for (i, (role, pos)) in members.into_iter().enumerate() {
            let template = Some(rules.units[&role].template.clone());
            let h = if let Some(id) = camp {
                let mut h = self.make_hostile(kind(role), pos, worth, template);
                h.station_at_camp(owner, self.wave_counter, id, i, home);
                h
            } else {
                let mut h = self.raid_member(Some(owner), kind(role), pos, worth, template, i);
                h.yaw = (home.x - pos[0]).atan2(home.z - pos[2]);
                h
            };
            leader.get_or_insert(h.id);
            self.towns[owner as usize].story.khan.units.insert(h.id, (role, tier));
            self.hostiles.push(h);
        }
        leader.expect_text("sim.campaigns_orcs.s_least_one_member_battle")
    }

    //战役和模组共用营地部件与物资，驻军位置由各自的编队决定。
    pub(crate) fn finish_khan_camp(&mut self, owner: u8, tier: Tier, id: u32,
        members: Vec<(Role, [f32; 3])>, rules: &Rules) -> u32 {
        let boss = self.place_khan_units(owner, tier, Some(id), members, rules);
        self.install_raid_stores(id, CampKind::Khan(tier));
        self.enemy_camps.last_mut().unwrap().props = rules.camps[&tier].props.iter().map(prop).collect();
        self.scout_camp(id);
        boss
    }

    //兵营、物资与宝箱各自使用营地部件的偏移。
    pub(super) fn establish_khan_camp(&mut self, owner: u8, tier: Tier, rules: &Rules) {
        let spec = &rules.camps[&tier];
        let mut offsets = vec![spec.groups[0].offset];
        offsets.extend(spec.props.iter().map(|p| p.offset));
        offsets.extend(spec.stores.iter().filter(|s| s.initial.is_some()).map(|s| s.offset));
        let site = self.campaign_camp_site(owner, spec.distance, spec.radius, &offsets)
            .and_then(|p| Some((p, self.khan_positions(p, &spec.groups)?)));
        let Some((center, members)) = site else {
            self.towns[owner as usize].story.khan.due = Some(self.khan_deadline(spec.retry));
            log::warn!("{}", lang::trf("sim.campaigns_orcs.connected_ground_military_presence_building", &[format_args!("{}", spec.name)]));
            return;
        };
        let id = self.begin_enemy_camp(owner, CampKind::Khan(tier), &spec.name, center);
        self.enemy_camps.last_mut().unwrap().peaceful_truce = spec.neutral;
        let boss = self.finish_khan_camp(owner, tier, id, members, rules);
        let state = &mut self.towns[owner as usize].story.khan;
        state.boss = Some(boss);
        state.camp = Some(id);
        state.sent = 0;
        self.set_orc_stage(owner, Stage::Challenge(tier), None);
        if tier != Tier::Warchief { self.post_khan(owner, Chapter::Begin(tier), center); }
    }

    //停止当前营地的出兵，保留其他驻军和仍在路上的队伍。
    pub(super) fn end_khan_camp(&mut self, owner: u8, tier: Tier) {
        self.close_khan_chapter(owner, Chapter::Begin(tier));
        let state = &mut self.towns[owner as usize].story.khan;
        state.raid_at = None;
        state.boss = None;
        if let Some(id) = state.camp.take() {
            self.release_raid_stores(id);
            self.reveal_camp_treasure(id);
        }
    }

    //装备和帽子由单位模板结算，只有当前营地首领会触发战后剧情。
    pub(crate) fn resolve_khan_casualty(&mut self, owner: u8, id: u32, pos: Vec3) -> bool {
        if self.towns[owner as usize].story.khan.units.remove(&id).is_none() { return false; }
        let data = self.resources.vanilla.clone().expect_text("sim.campaigns_orcs.orcs_will_need_data");
        let rules = &data.orc_war;
        if self.towns[owner as usize].story.khan.boss == Some(id) && let Stage::Challenge(tier) = self.towns[owner as usize].story.orc_war {
            if tier == Tier::Blue {
                self.finish_blue_camp(owner, rules);
            } else {
                self.end_khan_camp(owner, tier);
                self.set_orc_stage(owner, Stage::Debrief(tier), None);
                let chapter = if tier == Tier::Warchief { Chapter::Defeated } else { Chapter::Victory(tier) };
                self.post_khan(owner, chapter, pos.to_array());
            }
            self.events.push(SimEvent::QuestCompleted { owner, quest_id: id, pos, is_epic: tier == Tier::Warchief });
        }
        true
    }

    //同一角色在战役营地和野外袭击中使用相同的衣装。
    pub(crate) fn khan_outfit(&self, h: &HostileUnit) -> Option<&str> {
        let data = self.resources.vanilla.as_ref()?;
        let role = h.target_story(&self.towns).and_then(|story| story.khan.units.get(&h.id)).map(|&(role, _)| role)
            .or_else(|| data.raid_parties.profiles.get(h.template.as_ref()?)?.orc)?;
        data.orc_war.units[&role].outfit.as_deref()
    }
}

use sh_assets::i18n::ExpectText as _;
use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::{GameWorld, MonsterKind};

//交战由袭击或恐慌触发。保留一名可见敌人的编号，便于区分阵亡和暂时脱离视野。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct TownCombat {
    witness: Option<u32>,
    unseen: f32,
    #[serde(skip)]
    incoming: Option<u32>,
}

impl TownCombat {
    //同一步内的第一次交战决定守护兽赶往的位置。
    pub(crate) fn engage(&mut self, attacker: u32) {
        self.incoming.get_or_insert(attacker);
    }

    //最后一名敌人失去踪影时，等待期内仍算交战。
    pub(super) fn active(&self) -> bool {
        self.witness.is_some()
    }
}

impl GameWorld {
    //守军和城镇交战判定共用视距、地形遮挡与本城居民的空间索引。
    pub(crate) fn town_sees(&self, owner: u8, pos: Vec3, sight: f32, nearby: &mut Vec<usize>) -> bool {
        self.spatial.citizens.query_radius(pos.floor(), sight, nearby);
        nearby.iter().any(|&i| {
            let c = &self.citizens[i];
            c.owner == owner && !c.is_incapacitated() && !self.on_expedition(c) && self.sees_opponent(c, pos)
        })
    }

    //每半秒共享一次目击地点。守军只向目击点移动，接敌仍须通过个人索敌。
    pub(crate) fn spot_raiders(&mut self, nearby: &mut Vec<usize>) {
        if self.tick_count % 10 != 0 { return; }
        let rules = &self.resources.vanilla.as_ref().expect_text("sim.town.vigilance_requires_combat_parameters").constants.battle;
        let sight = rules.sight_sq.sqrt();
        self.spatial.raid_contacts.resize_with(self.towns.len(), Default::default);
        for contacts in &mut self.spatial.raid_contacts { contacts.clear(); }
        for (j, h) in self.hostiles.iter().enumerate() {
            if !h.raiding || h.hp <= 0.0 || h.kind == MonsterKind::TitanGary
                || self.spatial.battle_menace[j] <= 0.0 || self.hostile_at_truce(h)
                || h.raid_order(&self.towns).is_some_and(|(_, leaving, _)| leaving) { continue; }
            let point = Vec3::from_array(h.pos);
            let region = self.topology.region_of(crate::world_gameplay::standing_cell(point));
            if region == 0 { continue; }
            let attacked = h.target_citizen.and_then(|id| self.spatial.battle_citizens.get(id))
                .map(|i| self.citizens[i].owner);
            //跨城增援若先接敌，来援者和原目标城镇各自按实际目击决定是否接应。
            for owner in attacked.into_iter().chain(h.target_town.filter(|town| Some(*town) != attacked)) {
                let engaged = attacked == Some(owner);
                if let Some(other) = self.spatial.raid_contacts[owner as usize].get(&region) {
                    let home = self.player_camp(owner);
                    if (!engaged, home.distance_squared(point), h.id) >=
                        (!other.engaged, home.distance_squared(other.point), other.id) { continue; }
                }
                if self.town_sees(owner, point, sight, nearby) {
                    self.spatial.raid_contacts[owner as usize].insert(region,
                        crate::nav::spatial_grid::RaidContact { id: h.id, point, engaged });
                }
            }
        }
    }

    //先核对上次看见的敌人。只有威胁仍不足时才继续查找，同一敌人被多人看见也只计算一次。
    fn visible_threat(&self, owner: u8, first: Option<usize>, nearby: &mut Vec<usize>) -> Option<u32> {
        let rules = &self.resources.vanilla.as_ref().expect_text("sim.town.combat_parameters_required_war").constants.battle;
        let sight = rules.sight_sq.sqrt();
        let mut total = 0.0;
        for j in first.into_iter().chain((0..self.hostiles.len()).filter(|&j| Some(j) != first)) {
            let h = &self.hostiles[j];
            let menace = self.spatial.battle_menace[j];
            if h.hp <= 0.0 || menace <= 0.0 || h.kind == MonsterKind::TitanGary || self.hostile_at_truce(h) { continue; }
            let pos = Vec3::from_array(h.pos);
            if self.town_sees(owner, pos, sight, nearby) {
                total += menace;
                if total > rules.town_threat_threshold { return Some(h.id); }
            }
        }
        None
    }

    //交战判定放在命中之后、清理阵亡者之前，复用本轮双方的空间索引。
    pub(crate) fn update_town_combat(&mut self, dt: f32, nearby: &mut Vec<usize>) {
        let grace = self.resources.vanilla.as_ref().expect_text("sim.town.combat_parameters_required_war").constants.battle.threat_escaped_seconds;
        let elapsed = dt / self.time_scale;
        for owner in 0..self.towns.len() {
            let state = &mut self.towns[owner].combat;
            let incoming = state.incoming.take();
            if !state.active() && incoming.is_none() { continue; }
            let previous = state.witness.and_then(|id| self.spatial.battle_hostiles.get(id));
            let attacker = incoming.and_then(|id| self.spatial.battle_hostiles.get(id));
            if let Some(id) = self.visible_threat(owner as u8, previous.or(attacker), nearby) {
                let state = &mut self.towns[owner].combat;
                state.witness = Some(id);
                state.unseen = 0.0;
                if let Some(j) = attacker {
                    self.alert_jacko(owner as u8, j);
                }
            } else {
                //失去视野的等待按未加速时间计算，死亡、离场和停战立即结束。
                let escaped = previous.is_some_and(|j| {
                    let h = &self.hostiles[j];
                    h.hp > 0.0 && !self.hostile_at_truce(h)
                });
                let state = &mut self.towns[owner].combat;
                state.unseen += elapsed;
                if !escaped || state.unseen >= grace { *state = TownCombat::default(); }
            }
        }
    }
}

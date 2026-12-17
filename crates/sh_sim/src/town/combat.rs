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
    //先核对上次看见的敌人。只有威胁仍不足时才继续查找，同一敌人被多人看见也只计算一次。
    fn visible_threat(&self, owner: u8, first: Option<usize>, nearby: &mut Vec<usize>) -> Option<u32> {
        let rules = &self.resources.vanilla.as_ref().expect("交战判定需要战斗参数").constants.battle;
        let sight = rules.sight_sq.sqrt();
        let mut total = 0.0;
        for j in first.into_iter().chain((0..self.hostiles.len()).filter(|&j| Some(j) != first)) {
            let h = &self.hostiles[j];
            let menace = self.spatial.battle_menace[j];
            if h.hp <= 0.0 || menace <= 0.0 || h.kind == MonsterKind::TitanGary || self.hostile_at_truce(h) { continue; }
            let pos = Vec3::from_array(h.pos);
            self.spatial.citizens.query_radius(pos.floor(), sight, nearby);
            if nearby.iter().any(|&i| {
                let c = &self.citizens[i];
                c.owner == owner && !c.is_incapacitated() && !self.on_expedition(c) && self.sees_opponent(c, pos)
            }) {
                total += menace;
                if total > rules.town_threat_threshold { return Some(h.id); }
            }
        }
        None
    }

    //交战判定放在命中之后、清理阵亡者之前，复用本轮双方的空间索引。
    pub(crate) fn update_town_combat(&mut self, dt: f32, nearby: &mut Vec<usize>) {
        let grace = self.resources.vanilla.as_ref().expect("交战判定需要战斗参数").constants.battle.threat_escaped_seconds;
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
                if owner == 0 && let Some(j) = attacker {
                    self.alert_jacko(j);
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

use sh_assets::i18n::ExpectText as _;
use std::collections::BTreeMap;

use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::jobs::CombatStance;

use crate::{Citizen, CitizenTask, GameWorld, PartyOrder};

mod formation;
mod garrison;
mod patrol;
mod routes;
mod siege;
pub use routes::PatrolRoute;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Assignment {
    order: PartyOrder,
    target: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Patrol {
    //只有围绕仓库或设施的自动巡逻才登记对象访问时间。
    object: Option<u32>,
    corners: Vec<IVec3>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TownOrders {
    routes: [PatrolRoute; crate::PARTY_COUNT],
    pub(crate) gear_priorities: BTreeMap<u32, BTreeMap<crate::ResourceId, i16>>,
    personal: BTreeMap<u32, Assignment>,
    //框选狩猎跟随动物编号，优先级低于个人和编队命令。
    #[serde(default)]
    pub marked_prey: std::collections::BTreeSet<u32>,
    patrols: BTreeMap<u32, Patrol>,
    //寻路失败只影响当前模拟，不写入存档与联机快照。
    #[serde(skip)]
    siege_blocks: BTreeMap<u32, siege::SiegeBlock>,
    visited: BTreeMap<u32, u64>,
    #[serde(default)]
    pub barracks: Option<u32>,
    #[serde(default)]
    pub(crate) duty: BTreeMap<u32, PartyOrder>,
}

impl TownOrders {
    //个人命令同时提供点名目标，供名册和地图区分锁敌与攻移。
    pub fn personal_order(&self, id: u32) -> Option<(PartyOrder, Option<u32>)> {
        self.personal.get(&id).map(|a| (a.order, a.target))
    }

    pub(crate) fn has_orders(&self) -> bool {
        !self.personal.is_empty() || !self.duty.is_empty()
    }
}

impl GameWorld {
    //单人命令优先于队令，界面只标记玩家点名的敌人。
    pub fn ordered_enemy(&self, c: &Citizen) -> Option<u32> {
        let (order, target) = self.current_order(c);
        target.filter(|_| matches!(order, PartyOrder::Attack(_)))
    }

    //光标和服务端共用同一套可攻击条件，场外泰坦只能通过触手交战。
    pub fn can_target_enemy(&self, unit: &crate::HostileUnit) -> bool {
        unit.hp > 0.0 && unit.kind != crate::MonsterKind::TitanGary
            && self.hostile_in_view(unit) && !self.hostile_at_truce(unit)
    }

    //护理、狩猎和战斗都按居民当前的有效姿态行动。
    pub fn combat_stance(&self, c: &Citizen) -> CombatStance {
        self.combat_role(c).1
    }

    //发怒只改变平民的临时姿态，战斗职业仍服从本职开关和明确的作战命令。
    pub(crate) fn combat_role(&self, c: &Citizen) -> (bool, CombatStance) {
        let job = self.job_work(c);
        let stance = if !job.is_combat && c.buffs.has(crate::buffs::BuffKind::Furious) {
            CombatStance::Aggressive
        } else if job.is_combat && !(c.work_orders.job && self.town(c.owner).work_enabled.job) {
            CombatStance::Defensive
        } else {
            job.default_stance
        };
        (job.is_combat, stance)
    }

    //驻防工具、守卫和牧师都以旗帜所在格为中心，向四边各延伸相同格数。
    pub fn defense_radius(&self) -> i32 {
        self.resources.vanilla.as_ref().expect_text("sim.orders.we_need_rules_engagement").constants.battle.defense_radius
    }

    //按地面投影计算越界距离的平方，不因岗楼或坡地的高度把同一防区切开。
    pub(crate) fn outside_defense_sq(center: Vec3, radius: f32, pos: Vec3) -> f32 {
        let delta = (center.floor() - pos.floor()).abs();
        let x = (delta.x - radius).max(0.0);
        let z = (delta.z - radius).max(0.0);
        x * x + z * z
    }

    //站位只看水平投影，索敌和治疗则按旗帜平面到目标格的实际距离扣分。
    pub(crate) fn defense_penalty(center: Vec3, radius: f32, target: Vec3, reach: f32, penalty: f32) -> Option<f32> {
        let outside = Self::outside_defense_sq(center, radius, target);
        if outside > reach * reach { return None; }
        let height = center.y.floor() - target.y.floor();
        Some((outside + height * height).sqrt() * penalty)
    }

    //由服务端核实编队、施令者和目标的归属。
    pub(crate) fn issue_order(&mut self, owner: u8, index: u8, citizen: Option<u32>,
        kind: u8, position: [f32; 3], target: Option<u32>)
    {
        let p = Vec3::from_array(position);
        if !p.is_finite() || index as usize >= crate::PARTY_COUNT { return; }
        if kind == 6 && target.is_none() {
            self.recall_soldiers(owner, index, citizen);
            return;
        }
        if kind != 0 && !self.terrain.in_bounds(p.x as i32, p.y as i32, p.z as i32) { return; }
        let mut order = match kind {
            0 => PartyOrder::None,
            1 => PartyOrder::Defend(position),
            2 => PartyOrder::Attack(position),
            3 => PartyOrder::Patrol(position),
            4 => PartyOrder::Move(position),
            5 if target.is_some() && self.can_order_hunt(owner, index, citizen) => PartyOrder::Hunt(position),
            _ => return,
        };
        if let Some(id) = target {
            order = match order {
                PartyOrder::Defend(_) if Some(id) != citizen => {
                    let Some(c) = self.citizens.by_id(id).filter(|c| c.owner == owner) else { return; };
                    PartyOrder::Defend(c.pos.to_array())
                }
                PartyOrder::Attack(_) => {
                    let Some(m) = self.hostiles.by_id(id).filter(|h| self.can_target_enemy(h)) else { return; };
                    PartyOrder::Attack(m.pos)
                }
                PartyOrder::Hunt(_) => {
                    let Some(pos) = self.visible_prey_position(id) else { return };
                    PartyOrder::Hunt(pos)
                }
                _ => return,
            };
        }
        self.assign_order(owner, index, citizen, order, target);
    }

    //营地和普通战术命令共用个人优先级、编队归属与撤令规则。
    fn assign_order(&mut self, owner: u8, index: u8, citizen: Option<u32>, order: PartyOrder, target: Option<u32>) {
        if let Some(id) = citizen {
            let Some(i) = self.citizen_index_if(id, |c| c.owner == owner && (c.job.is_combat() || c.party.is_some())) else { return };
            if order == PartyOrder::None {
                if self.town_mut(owner).orders.personal.remove(&id).is_none() { return; }
                self.join_party_order(i);
            } else {
                self.release_party_order(i);
                let commands = &mut self.town_mut(owner).orders;
                commands.patrols.remove(&id);
                commands.personal.insert(id, Assignment { order, target });
            }
            self.interrupt_order_task(i);
        } else {
            self.issue_party_order(owner, index, order, target);
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //接到新指令时交还旧路径、巡逻点或护理预约。
    fn interrupt_order_task(&mut self, i: usize) {
        //再次点名正在攻击的敌人时保留拉弓、连射和近战的出手进度。
        let c = &self.citizens[i];
        self.towns[c.owner as usize].orders.siege_blocks.remove(&c.id);
        self.towns[c.owner as usize].orders.duty.remove(&c.id);
        let (order, target) = self.current_order(c);
        if let Some(id) = target {
            if matches!(order, PartyOrder::Attack(_)) && c.fighting_monster() == Some(id) { return; }
            if matches!(order, PartyOrder::Hunt(_))
                && matches!(c.task, CitizenTask::Fight {
                    target: Some(crate::combat::CombatTarget::Wildlife { id: current, .. }), ..
                } if current == id) { return; }
        }
        //明确的行军命令允许原地放下伤员，其他换令保留护送。
        if matches!(c.task, CitizenTask::Rescue { .. }) {
            if matches!(order, PartyOrder::Move(_)) {
                crate::scheduler::interrupt_citizen_task(self, i, false);
            }
            return;
        }
        //进攻和驻防不抢占战地治疗，新防区在选位时生效。强制行军和撤令仍会中断任务。
        if matches!(c.task, CitizenTask::ClericCare { .. } | CitizenTask::HealPatient { magic: true, .. })
            && !matches!(order, PartyOrder::Move(_) | PartyOrder::None) { return; }
        let redirect_meal = matches!(order, PartyOrder::Defend(_) | PartyOrder::Patrol(_))
            && matches!(c.task, CitizenTask::SeekFood { .. } | CitizenTask::Eat { .. });
        if (redirect_meal || matches!(order, PartyOrder::Attack(_) | PartyOrder::Siege { .. } | PartyOrder::Hunt(_)))
            && self.can_join_party(c) && !c.is_incapacitated() && !self.campaigns.titan.snared(c.id)
            && !matches!(c.task, CitizenTask::Fight { .. } | CitizenTask::Teleport { .. } | CitizenTask::Panic { .. }) {
            //新指令接管执行中的任务，归还工作或取餐预约，撤令时仍能继续吃饭。
            self.begin_fighter_task(i, None);
        } else if matches!(c.task, CitizenTask::Fight { .. } | CitizenTask::MoveTo | CitizenTask::Manual { .. } | CitizenTask::Idle
            | CitizenTask::PatrolDuty { .. } | CitizenTask::ConsumeNeed(_) | CitizenTask::ClericCare { .. }
            | CitizenTask::HealPatient { magic: true, .. }) {
            crate::scheduler::interrupt_citizen_task(self, i, false);
        }
    }

    //猎物被捕、被领养或离开视野时撤令，不追踪迷雾中的实时位置。
    fn visible_prey_position(&self, id: u32) -> Option<[f32; 3]> {
        self.wild_critters.iter().find(|w| w.id == id && self.can_target_prey(w)).map(|w| w.pos)
    }

    //敌人消失后只前往最后目击点，猎物消失则结束追猎。
    fn follow_order(&self, order: &mut PartyOrder, target: Option<u32>) -> bool {
        if let PartyOrder::Siege { camp, part, position } = order {
            if let Some(pos) = self.siege_position_for_order(*camp, *part) {
                *position = pos;
                return true;
            }
            return part.is_none() && self.camp_defenders(*camp).next().is_some();
        }
        let Some(id) = target else { return true };
        match order {
            PartyOrder::Attack(pos) => {
                let Some(m) = self.hostiles.by_id(id).filter(|m| m.hp > 0.0) else { return false };
                if self.hostile_at_truce(m) { return false; }
                if self.hostile_in_view(m) { *pos = m.pos; }
            }
            PartyOrder::Defend(pos) => {
                let Some(c) = self.citizens.by_id(id) else { return false };
                *pos = c.pos.to_array();
            }
            PartyOrder::Hunt(pos) => {
                let Some(at) = self.visible_prey_position(id) else { return false };
                *pos = at;
            }
            _ => return false,
        }
        true
    }

    //跟随目标消失或停战时清掉对应命令，其他队伍的旗帜不受影响。
    pub(crate) fn refresh_orders(&mut self) {
        for index in 0..self.players.len() {
            let owner = self.players[index].player_id;
            let mut assignments = std::mem::take(&mut self.towns[owner as usize].orders.personal);
            assignments.retain(|&id, a| {
                let Some(c) = self.citizens.by_id(id).filter(|c| c.owner == owner) else { return false; };
                if c.is_incapacitated() || !(c.job.is_combat() || c.party.is_some()) { return false; }
                if matches!(a.order, PartyOrder::Hunt(_)) && !self.can_direct_hunter(c) { return false; }
                self.follow_order(&mut a.order, a.target)
            });
            self.towns[owner as usize].orders.personal = assignments;
            for i in 0..crate::PARTY_COUNT {
                let party = &self.towns[owner as usize].parties[i];
                if party.target_id.is_none() && !matches!(party.order, PartyOrder::Siege { .. }) { continue; }
                let mut order = party.order;
                let mut keep = self.follow_order(&mut order, party.target_id);
                if keep && matches!(order, PartyOrder::Hunt(_)) {
                    let mut members = std::mem::take(&mut self.towns[owner as usize].parties[i].destinations);
                    members.retain(|&id, _| self.can_order_hunt(owner, i as u8, Some(id)));
                    keep = !members.is_empty();
                    self.towns[owner as usize].parties[i].destinations = members;
                }
                let party = &mut self.towns[owner as usize].parties[i];
                if keep {
                    party.order = order;
                } else {
                    party.clear_order();
                }
            }
            if !self.towns[owner as usize].orders.siege_blocks.is_empty() {
                self.refresh_siege_blocks(owner);
            }
        }
        if self.tick_count % 20 == 0 {
            self.refresh_duties();
            self.refresh_patrols();
        }
    }

    //个人命令优先，其余队员按尚未完成的队令行动。
    pub fn current_order(&self, c: &Citizen) -> (PartyOrder, Option<u32>) {
        let town = self.town(c.owner);
        if let Some(a) = town.orders.personal.get(&c.id) { return (a.order, a.target); }
        if !town.preferences.issue_party_commands_when_job_disabled && !(c.work_orders.job && town.work_enabled.job) {
            return (PartyOrder::None, None);
        }
        if let Some(p) = c.party.and_then(|i| town.parties.get(i as usize)) && p.has_order_for(c.id) {
            return (p.order, p.target_id);
        }
        if !town.town_alert && !town.in_combat() && c.job.is_combat() && c.work_orders.job && town.work_enabled.job
            && matches!(c.task, CitizenTask::Idle | CitizenTask::PatrolDuty { .. } | CitizenTask::Fight { target: None, .. })
            && let Some(&order) = town.orders.duty.get(&c.id) {
            return (order, None);
        }
        (PartyOrder::None, None)
    }

    //名册和服务端共用入队条件，普通居民也允许手动编队。
    pub fn can_join_party(&self, c: &Citizen) -> bool {
        c.golem.is_none() && !self.on_expedition(c)
            && !matches!(c.task, CitizenTask::CollectTool(_) | CitizenTask::Promoting { .. } | CitizenTask::DepartTown { .. })
    }

    //调队后领取新队伍的有效指令，新队待命时保留可继续执行的个人指令。
    pub(crate) fn assign_party_member(&mut self, owner: u8, id: u32, party: Option<u8>) {
        if party.is_some_and(|p| usize::from(p) >= crate::PARTY_COUNT) { return; }
        let Some(i) = self.owned_citizen_index(owner, id) else { return };
        let c = &self.citizens[i];
        if c.party == party || (party.is_some() && !self.can_join_party(c)) { return; }
        let ordered = party.is_some_and(|p| self.town(owner).parties[p as usize].order != PartyOrder::None);
        let keep_personal = !ordered && (party.is_some() || c.job.is_combat()) && self.town(owner).orders.personal.contains_key(&id);
        self.detach_party(i);
        if !keep_personal { self.finish_personal_order(i); }
        self.citizens[i].party = party;
        self.join_party_order(i);
        if !keep_personal { self.interrupt_order_task(i); }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //远行前留下成品，同时解除外借和编队。
    pub(crate) fn clear_expedition_duties(&mut self, i: usize) {
        crate::work_supplies::drop_craft_pack(self, i);
        self.citizens[i].working_for = None;
        self.clear_party_duties(i);
    }

    //转为生产职业时保留外借关系，交回原职业的所有指令。
    pub(crate) fn clear_party_duties(&mut self, i: usize) {
        self.finish_personal_order(i);
        self.detach_party(i);
    }

    //离开编队后原队可以重新选出领队。
    fn detach_party(&mut self, i: usize) {
        let (owner, id) = (self.citizens[i].owner, self.citizens[i].id);
        self.release_party_order(i);
        self.citizens[i].party = None;
        let town = self.town_mut(owner);
        town.orders.patrols.remove(&id);
        for party in &mut town.parties {
            if party.patrol_leader == Some(id) { party.patrol_leader = None; }
        }
    }

    //交回个人指令不影响任何仍在执行的队令。
    pub(crate) fn finish_personal_order(&mut self, index: usize) {
        let c = &self.citizens[index];
        self.towns[c.owner as usize].orders.personal.remove(&c.id);
    }

    //个人改令、离队和行军结束都只移除本人的队令。
    fn release_party_order(&mut self, i: usize) {
        let c = &self.citizens[i];
        if let Some(p) = c.party {
            self.towns[c.owner as usize].parties[p as usize].release_member(c.id);
        }
    }

    //正常到达不会像手动取消那样重领旧队令。
    pub(crate) fn finish_position_order(&mut self, i: usize) {
        let c = &self.citizens[i];
        self.towns[c.owner as usize].orders.duty.remove(&c.id);
        self.finish_personal_order(i);
        self.release_party_order(i);
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }
}

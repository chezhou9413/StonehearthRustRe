use glam::{IVec3, Vec3};

use crate::{GameWorld, HostileUnit, PlacedFurniture, SimEvent, CombatEffect, VoxelWorld};
use crate::combat::SiegeTarget;
use crate::pathfinder::find_path_hostile_to_any;
use super::combat_sight;

//本模拟步内的进攻目标。动作和飞行物只保存稳定的目标标识。
#[derive(Clone, Copy)]
pub(super) struct Objective {
    pub target: SiegeTarget,
    pub pos: Vec3,
    pub owner: u8,
    pub door: bool,
}

//杰克与居民一起参与索敌，实际出手仍然锁定守护形态的编号。
#[derive(Clone, Copy)]
pub(super) struct GuardianTarget {
    pub id: u32,
    pub site: Objective,
    pub menace: f32,
    pub radius: f32,
}

impl Objective {
    //已安装的门、结界和机关才占用进攻目标，蓝图不会吸引敌人。
    fn fixture(f: &PlacedFurniture) -> Option<Self> {
        let door = f.door_work_units.is_some();
        if !f.built || f.hp <= 0.0 || !f.is_repairable() { return None; }
        Some(Self { target: SiegeTarget::Fixture { id: f.id, cell: f.cell }, pos: f.pos, owner: f.owner, door })
    }

    //来访任务中的保护对象属于主城。
    pub(super) fn story(target: SiegeTarget, pos: Vec3) -> Self {
        Self { target, pos, owner: 0, door: false }
    }
}

impl GameWorld {
    //近战接触和远程命中前都复查目标的身份和位置。
    pub(crate) fn siege_position(&self, target: SiegeTarget) -> Option<Vec3> {
        match target {
            SiegeTarget::Fixture { id, cell } => {
                let f = self.furniture.iter().find(|f| f.id == id && f.cell == cell)?;
                Some(Objective::fixture(f)?.pos)
            }
            SiegeTarget::Guardian(id) => {
                if self.campaigns.visits.guardian_target()? != id { return None; }
                self.wild_critters.iter().find(|w| w.id == id).map(|w| w.pos.into())
            }
            _ => self.campaigns.visits.dragon_guard?.target_position(target),
        }
    }

    //设施被毁只释放一次占地和派工。守护任务按原有剧情条件判断胜败。
    pub(crate) fn hit_siege_target(&mut self, target: SiegeTarget, damage: f32, feet: Vec3, contact: Vec3, pierce: f32) {
        match target {
            SiegeTarget::Fixture { id, cell } => {
                let Some(i) = self.furniture.iter().position(|f| f.id == id && f.cell == cell) else { return };
                let f = &mut self.furniture[i];
                if Objective::fixture(f).is_none() { return; }
                f.hp = (f.hp - damage).max(0.0);
                if f.hp <= 0.0 {
                    //原版在销毁事件中检查名额，此时原件尚未从城镇注销。
                    let f = &self.furniture[i];
                    let replace = f.gizmo.filter(|g| !self.dismantling_fixture(f)
                        && self.placement_limit(f.owner, g.kind).is_none());
                    let removed = self.remove_furniture_raw(i);
                    if let Some(gizmo) = replace {
                        self.request_gizmo_replacement(&removed, gizmo.kind);
                    }
                    self.refresh_town_caps(removed.owner);
                    self.ledger.mark_dirty();
                    self.events.push(SimEvent::ObjectDestroyed { pos: removed.pos });
                } else if damage > 0.0 {
                    self.request_repair(i);
                }
            }
            SiegeTarget::Guardian(id) => {
                if self.campaigns.visits.guardian_target() != Some(id) { return; }
                let armor = self.guardian_form().defense(id, 1.0) * (1.0 - pierce.min(1.0));
                let dealt = self.damage_after_armor(damage, armor, None);
                self.campaigns.visits.hurt_guardian(dealt);
            }
            _ => {
                let Some(guard) = &mut self.campaigns.visits.dragon_guard else { return };
                if guard.target_position(target).is_none() { return; }
                guard.strike(target, damage);
            }
        }
        let effect = match target {
            SiegeTarget::Guardian(_) | SiegeTarget::King(_) => CombatEffect::body_impact(feet),
            _ => CombatEffect::SurfaceImpact { pos: contact },
        };
        self.events.push(SimEvent::Combat(effect));
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //所有敌人共用一次设施筛选，只有实际申请破门路线时才枚举操作位。
    pub(super) fn siege_sites(&self) -> Vec<Objective> {
        if self.hostiles.is_empty() { return Vec::new(); }
        self.furniture.iter().filter_map(Objective::fixture).collect()
    }

    //每步只采样一次守护兽的位置和战斗属性。
    pub(super) fn guardian_opponent(&self) -> Option<GuardianTarget> {
        let id = self.campaigns.visits.guardian_target()?;
        let target = SiegeTarget::Guardian(id);
        let site = Objective::story(target, self.siege_position(target)?);
        let form = self.guardian_form();
        Some(GuardianTarget { id, site, menace: form.menace, radius: form.moves.radius })
    }

    //同一城镇的各门扇、火力装置和陷阱共用候选落脚格。
    pub(super) fn siege_stands(&self) -> Vec<(IVec3, u8)> {
        let mut stands = Vec::new();
        for f in &self.furniture {
            if Objective::fixture(f).is_none() { continue; }
            stands.extend(self.installation_stands(f).into_iter().map(|p| (p, f.owner)));
        }
        stands
    }
}

impl HostileUnit {
    //附近居民能直接交战时优先应战，门后不可达的居民不抢占闸门目标。
    pub(super) fn nearby_objective(&self, terrain: &VoxelWorld, sites: &[Objective], range: f32,
        breaker: bool, citizen: Option<Vec3>, castle: Option<Objective>,
        shooting: Option<super::ranged::FiringArea>) -> Option<Objective> {
        let pos = Vec3::from_array(self.pos);
        if sites.is_empty() && castle.is_none() { return None; }
        let can_attack = |at: Vec3| match shooting {
            Some(area) => area.can_shoot(terrain, pos, at),
            None => pos.distance_squared(at) <= range * range && combat_sight(terrain, pos, at),
        };
        let fighting = citizen.is_some_and(can_attack);
        let mut best = None;
        let mut distance = f32::INFINITY;
        for &site in sites {
            let d2 = pos.distance_squared(site.pos);
            if fighting || (site.door && !breaker) || self.target_town.is_some_and(|town| town != site.owner)
                || d2 >= distance { continue; }
            if can_attack(site.pos) { best = Some(site); distance = d2; }
        }
        castle.filter(|site| !fighting && can_attack(site.pos)).or(best)
    }
}

//普通追击无路可走时，破门者在同一防区或目标城镇内寻找可到达的设施外侧。
pub(super) fn breach_path(terrain: &VoxelWorld, start: IVec3, stands: &[(IVec3, u8)], town: Option<u8>,
    guard: Option<(Vec3, f32)>) -> Option<Vec<IVec3>> {
    let goals: Vec<_> = stands.iter().filter_map(|&(p, owner)| {
        if town.is_some_and(|id| owner != id) || guard.is_some_and(|(center, radius)|
            center.distance_squared(p.as_vec3()) > radius * radius) { return None; }
        Some(p)
    }).collect();
    if goals.is_empty() { return None; }
    find_path_hostile_to_any(terrain, start, &goals)
}

//城堡内的实体和闸门本身不能落脚，追兵在有视线的可达格停步。
pub(super) fn castle_path(terrain: &VoxelWorld, start: IVec3, gate: Vec3, range: f32) -> Option<Vec<IVec3>> {
    let extent = IVec3::splat(range.ceil() as i32);
    let center = gate.floor().as_ivec3();
    crate::pathfinder::path_to_stand(terrain, start, (center - extent, center + extent), true, |p| {
        let feet = p.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
        feet.distance_squared(gate) <= range * range && combat_sight(terrain, feet, gate)
    })
}

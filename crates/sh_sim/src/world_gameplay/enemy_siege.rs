use sh_assets::i18n::ExpectText as _;
use glam::{IVec3, Vec3};

use crate::{GameWorld, HostileUnit, PlacedFurniture, SimEvent, CombatEffect, VoxelWorld};
use crate::combat::SiegeTarget;
use crate::pathfinder::find_path_hostile_to_any;
use super::ranged::AttackArea;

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
    //已安装的门窗、围墙、结界和机关才占用进攻目标，蓝图不会吸引敌人。
    fn fixture(f: &PlacedFurniture) -> Option<Self> {
        let door = f.barrier_work_units.is_some();
        if !f.built || f.hp <= 0.0 || !f.is_repairable() { return None; }
        Some(Self { target: SiegeTarget::Fixture { id: f.id, cell: f.cell }, pos: f.pos, owner: f.owner, door })
    }

    //来访任务中的保护对象归来信的城镇。
    pub(super) fn story(owner: u8, target: SiegeTarget, pos: Vec3) -> Self {
        Self { target, pos, owner, door: false }
    }
}

impl GameWorld {
    //近战接触和远程命中前都复查目标的身份和位置。
    pub(crate) fn siege_position(&self, target: SiegeTarget) -> Option<Vec3> {
        match target {
            SiegeTarget::Nest(id) => self.towns.iter().find_map(|t| t.story.gm.egg_position(id)),
            SiegeTarget::Fixture { id, cell } => {
                let f = self.furniture.iter().find(|f| f.id == id && f.cell == cell)?;
                Some(Objective::fixture(f)?.pos)
            }
            SiegeTarget::Guardian(id) => {
                if !self.visits().any(|v| v.guardian_target() == Some(id)) { return None; }
                self.wild_critters.iter().find(|w| w.id == id).map(|w| w.pos.into())
            }
            _ => self.visits().find_map(|v| v.dragon_guard?.target_position(target)),
        }
    }

    //先释放损毁设施占用的名额，再按原址补建。拆除、收起和搬迁中的设施不恢复。
    fn destroy_siege_fixture(&mut self, index: usize) {
        let f = &self.furniture[index];
        let replace = !f.should_restock && !self.dismantling_fixture(f) && !self.fixture_relocating(f.id);
        let removed = self.remove_furniture_raw(index);
        if replace && let Some(kind) = self.resources.find(&removed.uri)
            && self.placement_limit(removed.owner, kind).is_none() {
            self.request_fixture_replacement(&removed, kind);
        }
        self.refresh_town_caps(removed.owner);
        self.ledger.mark_dirty();
        self.events.push(SimEvent::ObjectDestroyed { pos: removed.pos });
        self.empty_removed_storage(removed);
    }

    //结算完本轮接触再移除机关。注销时可能同时移除搬迁蓝图，不能沿用旧下标。
    pub(super) fn remove_spent_gizmos(&mut self, ids: Vec<u32>) {
        for id in ids {
            let index = self.furniture.iter().position(|f| f.id == id).expect_text("sim.world_gameplay.deplete_body_still_scene");
            self.destroy_siege_fixture(index);
        }
    }

    //遭到攻击时分别结算设施损伤和剧情守护目标的生命。
    pub(crate) fn hit_siege_target(&mut self, target: SiegeTarget, damage: f32, feet: Vec3, contact: Vec3, pierce: f32) {
        match target {
            SiegeTarget::Fixture { id, cell } => {
                let Some(i) = self.furniture.iter().position(|f| f.id == id && f.cell == cell) else { return };
                let f = &mut self.furniture[i];
                if Objective::fixture(f).is_none() { return; }
                f.hp = (f.hp - damage).max(0.0);
                if f.hp <= 0.0 {
                    self.destroy_siege_fixture(i);
                } else if damage > 0.0 {
                    self.request_repair(i);
                }
            }
            SiegeTarget::Guardian(id) => {
                let Some(i) = self.towns.iter().position(|t| t.story.visits.guardian_target() == Some(id)) else { return };
                let armor = self.guardian_form().defense(id, 1.0, 0) * (1.0 - pierce.min(1.0));
                let dealt = self.damage_after_armor(damage, armor, None);
                self.towns[i].story.visits.hurt_guardian(dealt);
            }
            SiegeTarget::Nest(id) => {
                if !self.towns.iter_mut().any(|t| t.story.gm.hurt_egg(id, damage)) { return; }
            }
            _ => {
                let Some(guard) = self.towns.iter_mut().filter_map(|t| t.story.visits.dragon_guard.as_mut())
                    .find(|g| g.target_position(target).is_some()) else { return };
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
        self.furniture.iter().filter_map(|f| {
            let mut site = Objective::fixture(f)?;
            if site.door {
                site.door = self.resources.find(&f.uri).and_then(|id| self.resources.get(id).meta.furniture.as_ref())
                    .is_some_and(|spec| spec.door.is_some());
            }
            Some(site)
        }).collect()
    }

    //每步只采样一次守护兽的位置和战斗属性。
    pub(super) fn guardian_opponent(&self, owner: u8) -> Option<GuardianTarget> {
        let id = self.town(owner).story.visits.guardian_target()?;
        let target = SiegeTarget::Guardian(id);
        let site = Objective::story(owner, target, self.siege_position(target)?);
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
    pub(super) fn nearby_objective(&self, terrain: &VoxelWorld, sites: &[Objective],
        breaker: bool, citizen: Option<Vec3>, castle: Option<Objective>, area: AttackArea) -> Option<Objective> {
        let pos = Vec3::from_array(self.pos);
        if sites.is_empty() && castle.is_none() { return None; }
        let can_attack = |at: Vec3| area.can_attack(terrain, pos, at);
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
            GameWorld::outside_defense_sq(center, radius, p.as_vec3()) > 0.0) { return None; }
        Some(p)
    }).collect();
    if goals.is_empty() { return None; }
    find_path_hostile_to_any(terrain, start, &goals)
}

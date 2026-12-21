use sh_assets::i18n::ExpectText as _;
use glam::{IVec3, Vec3};
use sh_assets::vanilla::jobs::HealingRules;

use crate::ai::JobCapabilities;
use crate::buffs::BuffKind;
use crate::nav::FAILED_TARGET_COOLDOWN_TICKS;
use crate::pathfinder::path_to_stand;
use crate::{AnimState, Citizen, CitizenTask, GameWorld, JobId, PartyOrder};

//驻防或警戒时，伤员可以在边界外，但牧师只在防区内选落脚点。
#[derive(Clone, Copy)]
pub(super) struct CareArea {
    pub(super) range: f32,
    pub(super) zone: Option<(Vec3, f32)>,
    pub(super) travel: bool,
}

impl CareArea {
    //没有指定防区的牧师不扣除越界分数。
    fn outside_sq(self, pos: Vec3) -> f32 {
        self.zone.map_or(0.0, |(center, radius)| GameWorld::outside_defense_sq(center, radius, pos))
    }

    //伤势按缺失比例计分，距离与越出防区的代价由同一份治疗规则折算。
    pub(super) fn score(self, rules: HealingRules, d2: f32, pos: Vec3, hp: f32, max_hp: f32) -> Option<f32> {
        let missing = ((max_hp - hp) * 100.0 / max_hp).ceil();
        if missing < rules.minimum_score { return None; }
        let penalty = match self.zone {
            Some((center, radius)) => GameWorld::defense_penalty(center, radius, pos, self.range, rules.outside_penalty)?,
            None => 0.0,
        };
        let score = missing - penalty;
        (score > 0.0).then(|| score / d2.sqrt().max(rules.near_distance))
    }

    //只在防区和施法距离相交的范围内找可见伤员的站位，敌军不能穿过城门。
    pub(super) fn path(self, game: &GameWorld, start: IVec3, pos: Vec3, hostile: bool) -> Option<Vec<IVec3>> {
        let bounds = super::super::ranged::stand_bounds(pos, self.range.floor() as i32, self.zone)?;
        path_to_stand(game, start, bounds, hostile, |cell| {
            self.can_cast(&game.terrain, stand(cell), pos)
        })
    }

    //距离按所在格计算，视线仍从实际站位连到伤员。
    pub(super) fn can_cast(self, terrain: &crate::VoxelWorld, pos: Vec3, patient: Vec3) -> bool {
        let cell = pos.floor().as_ivec3();
        !terrain.is_ladder(cell.x, cell.y, cell.z)
            && self.outside_sq(pos) == 0.0
            && pos.floor().distance_squared(patient.floor()) <= self.range * self.range
            && terrain.has_line_of_sight(pos + Vec3::Y * 1.4, patient + Vec3::Y * 1.2)
    }
}

//寻路只枚举经过的站位，坐标与居民行走时的落点保持一致。
pub(super) fn stand(cell: IVec3) -> Vec3 {
    cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5)
}

//只有仍在赶路且伤员没有离开原格时，才保留暂时超出视野的任务。
fn on_detour(c: &Citizen, p: &Citizen) -> bool {
    !c.path.is_empty() && matches!(c.task, CitizenTask::ClericCare { patient_id, patient_cell, casting: false }
        if patient_id == p.id && patient_cell == p.cell_pos())
}

impl GameWorld {
    //进餐、睡眠、护送和已经接手的实物都不被治疗打断。途中每秒重新比较伤势。
    pub(super) fn can_seek_patient(&self, i: usize) -> bool {
        let c = &self.citizens[i];
        if c.carrying.is_some() || c.carrying_reserve.is_some() || !c.backpack.is_empty()
            || c.conversation.is_some() || c.buffs.has(BuffKind::Lightning) { return false; }
        //进攻行军时跟紧队伍，抵达战斗站位后仍可就地施法。
        if matches!(self.current_order(c).0, PartyOrder::Attack(_) | PartyOrder::Siege { .. })
            && (!c.path.is_empty() || !matches!(c.task, CitizenTask::Fight { target: Some(_), .. })) {
            return false;
        }
        let available = match c.task {
            CitizenTask::Idle | CitizenTask::PatrolDuty { .. }
            | CitizenTask::AdmireFire { .. } | CitizenTask::HaulPickup { .. } => true,
            CitizenTask::Fight { .. } => !c.is_combat_anim_locked(),
            CitizenTask::ClericCare { casting: false, .. } => (self.tick_count + u64::from(c.id)) % 20 == 0,
            _ => false,
        };
        available && self.combat_stance(c) != sh_assets::vanilla::jobs::CombatStance::Passive
            && JobCapabilities::for_citizen(self, c).heal
    }

    //强制行军不接诊，攻移和巡逻途中只原地施法。个人命令沿用小队的优先级规则。
    fn care_area(&self, c: &Citizen, rules: HealingRules) -> Option<CareArea> {
        let order = self.current_order(c).0;
        if matches!(order, PartyOrder::Move(_)) { return None; }
        let range = c.healing_item(self)?.range;
        let zone = match order {
            PartyOrder::Defend(pos) => Some((pos.into(), self.defense_radius() as f32)),
            PartyOrder::None if self.town(c.owner).town_alert =>
                self.town(c.owner).safety.center(c).map(|center| (center, rules.safety_radius)),
            _ => None,
        };
        Some(CareArea { range, zone, travel: matches!(order, PartyOrder::None | PartyOrder::Defend(_)) })
    }

    //先排除轻伤和等待救援者，再扣除防区外距离。近处按伤势排序，远处按路程折算。
    fn patient_score(&self, c: &Citizen, p: &Citizen, rules: HealingRules, area: CareArea) -> Option<f32> {
        if !self.can_receive_spell(p) { return None; }
        let d2 = c.pos.floor().distance_squared(p.pos.floor());
        if d2 > rules.sight_sq && !on_detour(c, p) { return None; }
        area.score(rules, d2, p.pos, p.hp, p.max_hp)
    }

    //绕开障碍时，仍在原处的病人可能暂时位于视野之外。
    fn choose_patient(&self, i: usize, rules: HealingRules, area: CareArea, nearby: &[usize]) -> Option<usize> {
        let c = &self.citizens[i];
        let mut best = None;
        let mut current = None;
        let detour = if let CitizenTask::ClericCare { patient_id, patient_cell, .. } = c.task
            && !c.path.is_empty() && c.pos.floor().distance_squared(patient_cell.as_vec3()) > rules.sight_sq {
            self.citizens.iter().position(|p| p.id == patient_id && on_detour(c, p))
        } else { None };
        for j in nearby.iter().copied().chain(detour) {
            let p = &self.citizens[j];
            let Some(score) = self.patient_score(c, p, rules, area) else { continue };
            let rank = (-score, c.pos.distance_squared(p.pos), p.id);
            let keep = Some(p.id) == c.cleric.patient;
            let better = best.is_none_or(|(previous, _)| rank < previous);
            if !keep && !better { continue; }
            let blocked = c.cleric.blocked.iter().any(|&(id, cell, _)| id == p.id && cell == p.cell_pos());
            if (!area.travel || blocked) && !area.can_cast(&self.terrain, c.pos, p.pos) { continue; }
            if keep { current = Some((score, j)); }
            if better { best = Some((rank, j)); }
        }
        let ((negative, ..), winner) = best?;
        if let Some((score, j)) = current && -negative < score * rules.change_ratio { return Some(j); }
        Some(winner)
    }

    //各牧师独立评估伤势，可同时支援同一人。只有目标变化时才重选路线。
    pub(super) fn choose_cleric_visit(&mut self, i: usize, nearby: &[usize]) {
        let rules = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.priest_needs_treatment_rules").constants.healing;
        self.citizens[i].cleric.blocked.retain(|&(_, _, until)| until > self.tick_count);
        let c = &self.citizens[i];
        let area = self.care_area(c, rules);
        let old = match c.task {
            CitizenTask::ClericCare { patient_id, .. } => Some(patient_id),
            _ => None,
        };
        let Some(j) = area.and_then(|area| self.choose_patient(i, rules, area, nearby)) else {
            if old.is_some() { crate::scheduler::interrupt_citizen_task(self, i, false); }
            self.citizens[i].cleric.patient = None;
            return;
        };
        let patient_id = self.citizens[j].id;
        let patient_cell = self.citizens[j].cell_pos();
        if old == Some(patient_id) { return; }
        crate::scheduler::interrupt_citizen_task(self, i, false);
        let c = &mut self.citizens[i];
        c.cleric.patient = Some(patient_id);
        c.task = CitizenTask::ClericCare { patient_id, patient_cell, casting: false };
    }

    //只在病人移动后原终点失效、道路被封或首次出发时占用一次寻路名额。
    fn approach_patient(&mut self, i: usize, j: usize, area: CareArea, budget: &mut usize) -> bool {
        let c = &self.citizens[i];
        let p = &self.citizens[j];
        let (patient_id, patient_cell, pos) = (p.id, p.cell_pos(), p.pos);
        if let Some(&end) = c.path.back() && area.can_cast(&self.terrain, stand(end), pos) {
            return false;
        }
        if *budget == 0 {
            self.citizens[i].path.clear();
            self.citizens[i].task = CitizenTask::ClericCare { patient_id, patient_cell, casting: false };
            self.citizens[i].set_anim(AnimState::Idle, false);
            return true;
        }
        *budget -= 1;
        let path = area.path(self, c.cell_pos(), pos, false);
        if let Some(path) = path {
            let c = &mut self.citizens[i];
            c.path = path.into();
            c.task = CitizenTask::ClericCare { patient_id, patient_cell, casting: false };
            return false;
        }
        let until = self.tick_count + FAILED_TARGET_COOLDOWN_TICKS;
        self.citizens[i].cleric.blocked.push((patient_id, patient_cell, until));
        crate::scheduler::interrupt_citizen_task(self, i, false);
        true
    }

    //在跨越生效帧的那一步结算一次。保留动作时钟即可在读档后继续收势。
    pub(crate) fn step_cleric_visit(&mut self, i: usize, previous_time: f32, budget: &mut usize) -> bool {
        let c = &self.citizens[i];
        let CitizenTask::ClericCare { patient_id, casting, .. } = c.task else { return false; };
        if c.job != JobId::Cleric || !JobCapabilities::for_citizen(self, c).heal
            || (casting && c.anim_state != AnimState::ClericCast) {
            crate::scheduler::interrupt_citizen_task(self, i, false);
            return true;
        }
        let constants = &self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.priest_needs_treatment_rules").constants;
        let rules = constants.healing;
        let spell = &constants.cleric_spell;
        let end = c.cleric_cast_end(spell);
        if casting && previous_time >= spell.active {
            if c.anim_time >= end { self.finish_cleric_cast(i); }
            return true;
        }
        let Some(area) = self.care_area(c, rules) else {
            crate::scheduler::interrupt_citizen_task(self, i, false);
            return true;
        };
        //起手后锁定伤员，光环回血改变选人评分时不打断。生效时仍检查伤势、距离和视线。
        if casting && c.anim_time < spell.active { return true; }
        let Some(j) = self.citizens.iter().position(|p| p.id == patient_id)
            .filter(|&j| if casting { self.can_receive_spell(&self.citizens[j]) }
                else { self.patient_score(c, &self.citizens[j], rules, area).is_some() }) else {
            crate::scheduler::interrupt_citizen_task(self, i, false);
            return true;
        };
        let p = &self.citizens[j];
        if !area.can_cast(&self.terrain, c.pos, p.pos) {
            if !area.travel || casting {
                crate::scheduler::interrupt_citizen_task(self, i, false);
                return true;
            }
            return self.approach_patient(i, j, area, budget);
        }
        let actual_cell = p.cell_pos();
        let delta = p.pos - c.pos;
        let c = &mut self.citizens[i];
        c.path.clear();
        if delta.x != 0.0 || delta.z != 0.0 { c.yaw = delta.x.atan2(delta.z); }
        if !casting {
            if c.attack_recovery > 0.0 {
                c.set_anim(c.combat_idle_anim(), false);
                return true;
            }
            c.task = CitizenTask::ClericCare { patient_id, patient_cell: actual_cell, casting: true };
            c.cleric.cooldown = spell.cooldown;
            c.set_anim(AnimState::ClericCast, true);
            return true;
        }
        let finished = c.anim_time >= end;
        self.heal_citizen(i, j);
        if finished { self.finish_cleric_cast(i); }
        true
    }

    //动作退出时保留仍需要继续治疗的对象，下一轮按伤势决定是否改派。
    fn finish_cleric_cast(&mut self, i: usize) {
        let c = &mut self.citizens[i];
        c.task = CitizenTask::Idle;
        c.idle_timer = 0.0;
        c.set_anim(AnimState::Idle, true);
    }
}

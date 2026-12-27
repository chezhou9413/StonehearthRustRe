use sh_assets::i18n::ExpectText as _;
use crate::buffs::BuffKind;
use crate::combat::EnemyPanic;
use crate::nav::topology::can_step_between;
use crate::{AnimState, CitizenTask, GameWorld, VoxelWorld};
use glam::{IVec3, Vec3};
use sh_assets::vanilla::jobs::{JobPanic, PanicRules};
use std::collections::VecDeque;
use super::{combat_sight, standing_cell};
mod compelled;

//同一观察者的勇气不变，按威慑平方除以距离平方排序。
pub(super) fn threat_score(menace: f32, courage: f32, d2: f32, min: f32, max: f32) -> f32 {
    if menace <= courage || menace <= 0.0 { return 0.0; }
    let range = if courage > 0.0 { (min * menace / courage).min(max) } else { max };
    if d2 > range * range { return 0.0; }
    menace * menace / d2.max(f32::EPSILON)
}

//逐格走到当前方向上最远的落脚点，不绕墙向敌人折返。
fn direct_route(terrain: &VoxelWorld, start: IVec3, offset: Vec3, min_path_sq: f32) -> Option<VecDeque<IVec3>> {
    let delta = offset.round().as_ivec3();
    let steps = delta.x.abs().max(delta.z.abs());
    let open = |p: IVec3| terrain.is_walkable(p.x, p.y, p.z);
    let mut path = VecDeque::new();
    let mut current = start;
    for i in 1..=steps {
        let target = start + (delta.as_vec3() * (i as f32 / steps as f32)).round().as_ivec3();
        let next = IVec3::new(target.x, current.y, target.z);
        if current.x != next.x && current.z != next.z {
            if !open(next) || !open(IVec3::new(current.x, current.y, next.z))
                || !open(IVec3::new(next.x, current.y, current.z)) { break; }
            current = next;
        } else {
            let Some(cell) = [next, next + IVec3::Y, next - IVec3::Y].into_iter()
                .find(|&cell| open(cell) && can_step_between(terrain, current, cell)) else { break };
            current = cell;
        }
        path.push_back(current);
    }
    (current.as_vec3().distance_squared(start.as_vec3()) > min_path_sq).then_some(path)
}

impl GameWorld {
    //正常命中会打散全部鼓舞。战斗职业只在受击后按剩余生命、勇气和攻击者的威慑判断。
    pub(crate) fn panic_on_hit(&mut self, i: usize, attacker: u32) {
        if self.citizens[i].pavise(self).is_some() { return; }
        self.citizens[i].buffs.active.retain(|b| b.kind != BuffKind::TownAlertCourage);
        let c = &self.citizens[i];
        if c.hp <= 0.0 || matches!(c.task, CitizenTask::Panic { .. })
            || c.conditions(&self.resources).any(|(d, _, _)| d.cannot_panic) { return; }
        let job = self.job_work(c);
        let mining = matches!(c.task, CitizenTask::MineWork { .. });
        let actions = if mining {
            JobPanic { avoid: true, flee: true, cower: true, threshold: None }
        } else if let Some(actions) = job.panic { actions } else { return };
        let Some(j) = self.hostiles.index_of(attacker) else { return };
        let enemy = &self.hostiles[j];
        if enemy.hp <= 0.0 || self.hostile_at_truce(enemy) { return; }
        let rules = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.we_need_rules_engagement_when").constants.battle.panic;
        if mining || !job.is_combat || c.hp <= c.max_hp * actions.threshold.unwrap_or(rules.threshold)
            || self.spatial.battle_menace[j] > c.courage(self)
        {
            self.begin_panic(i, j, actions, rules);
        }
    }

    //居民只避开自己看得见的敌人。
    pub(super) fn avoid_threats(&mut self, i: usize, nearby: &mut Vec<usize>) {
        let c = &self.citizens[i];
        let job = self.job_work(c);
        if job.is_combat || c.golem.is_some() || c.buffs.has(BuffKind::Furious) { return; }
        let Some(actions) = job.panic.filter(|p| p.avoid) else { return };
        let battle = &self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.vision_needs_rules_engagement").constants.battle;
        let rules = battle.panic;
        self.spatial.hostiles.query_radius(c.pos, rules.max_distance.min(battle.sight_sq.sqrt()), nearby);
        if nearby.is_empty() { return; }
        let courage = c.courage(self);
        let mut best = None;
        let mut score = 0.0;
        for &j in nearby.iter() {
            let h = &self.hostiles[j];
            let menace = self.spatial.battle_menace[j];
            if h.hp <= 0.0 { continue; }
            let pos = Vec3::from_array(h.pos);
            let rating = threat_score(menace, courage, c.pos.distance_squared(pos), rules.min_distance, rules.max_distance);
            if rating > score && self.sees_opponent(c, pos) {
                best = Some(j);
                score = rating;
            }
        }
        if let Some(j) = best { self.begin_panic(i, j, actions, rules); }
    }

    //逃到终点或蜷缩结束后记录当日安全感。停战、威胁离场或进入愤怒状态时直接中止。
    pub(super) fn continue_panic(&mut self, i: usize) -> bool {
        let c = &self.citizens[i];
        if matches!(c.task, CitizenTask::Panic { threat: 0, cower: true }) && c.compelled_panic() {
            self.citizens[i].set_anim(AnimState::Cower, false);
            return true;
        }
        if !matches!(c.task, CitizenTask::Panic { threat: 1.., .. })
            && let Some(rule) = self.condition_panic_rule(c) && self.continue_condition_panic(i, rule) {
            return true;
        }
        let c = &self.citizens[i];
        let CitizenTask::Panic { threat, cower } = c.task else { return false };
        let active = !c.buffs.has(BuffKind::Furious) && self.hostiles.index_of(threat)
            .is_some_and(|j| self.hostiles[j].hp > 0.0 && !self.hostile_at_truce(&self.hostiles[j]));
        if active {
            if cower {
                let duration = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.shrink_takes_time_move").constants.battle.panic.cower_seconds;
                if c.anim_time < duration {
                    self.citizens[i].set_anim(AnimState::Cower, false);
                    return true;
                }
            } else if !c.path.is_empty() {
                return true;
            }
            self.journal_note(i, crate::town::journal::JournalEvent::Panic, "");
        }
        crate::scheduler::interrupt_citizen_task(self, i, false);
        false
    }

    //先尝试背离威胁，受阻时随机决定先试左边还是右边。
    pub(super) fn escape_route(&mut self, start: IVec3, threat: Vec3, rules: PanicRules) -> Option<VecDeque<IVec3>> {
        let delta = start.as_vec3() - threat.floor();
        let away = Vec3::new(delta.x, 0.0, delta.z).try_normalize().unwrap_or_else(|| {
            let (x, z) = (self.next_rand_f32() * std::f32::consts::TAU).sin_cos();
            Vec3::new(x, 0.0, z)
        });
        let side = if self.next_rand_u32() & 1 == 0 { away.cross(Vec3::Y) } else { Vec3::Y.cross(away) };
        [away, side, -side].into_iter()
            .find_map(|dir| direct_route(&self.terrain, start, dir * rules.flee_distance, rules.min_path_sq))
    }

    //直线退路被矿壁截断时沿弯道、台阶和梯子脱离，避开攻击者脚下的格子。
    fn tunnel_escape(&self, start: IVec3, at: Vec3, rules: PanicRules) -> Option<VecDeque<IVec3>> {
        let enemy = at.floor().as_ivec3();
        let distance = (start - enemy).length_squared();
        let radius = rules.flee_distance.ceil() as i32;
        crate::pathfinder::nearby_path(&self.terrain, start,
            |_, p| p != enemy && (p - start).abs().max_element() <= radius,
            |p| (p - start).length_squared() as f32 > rules.min_path_sq && (p - enemy).length_squared() > distance
                && !self.terrain.is_ladder(p.x, p.y, p.z)).map(Into::into)
    }

    //空路径代表原地蜷缩，两个动作都不可用时继续当前任务。
    fn panic_path(&mut self, start: IVec3, at: Vec3, actions: JobPanic, rules: PanicRules) -> Option<VecDeque<IVec3>> {
        let can_cower = actions.cower && !self.terrain.is_ladder(start.x, start.y, start.z);
        let route = if actions.flee { self.escape_route(start, at, rules) } else { None };
        if can_cower && (route.is_none() || self.next_rand_f32() >= rules.flee_chance) {
            return Some(VecDeque::new());
        }
        route
    }

    //退路和姿势都确定后才中断工作，避免无法逃跑时丢掉手里的物品。
    fn begin_panic(&mut self, i: usize, j: usize, actions: JobPanic, rules: PanicRules) {
        let c = &self.citizens[i];
        if c.is_incapacitated() || c.golem.is_some() || self.campaigns.titan.snared(c.id) || self.on_expedition(c)
            || c.buffs.has(BuffKind::Furious) || c.buffs.has(BuffKind::Lightning)
            || matches!(c.task, CitizenTask::Panic { .. } | CitizenTask::Rescue { .. } | CitizenTask::Teleport { .. }
                | CitizenTask::DepartTown { .. } | CitizenTask::Promoting { .. } | CitizenTask::CollectTool(_))
        { return; }
        let Some(start) = self.departure_cell(i) else { return };
        let threat = self.hostiles[j].id;
        let at = Vec3::from_array(self.hostiles[j].pos);
        let route = if matches!(c.task, CitizenTask::MineWork { .. }) {
            //挖掘遇袭优先撤离，确实无路时也先停下挖掘。
            self.escape_route(start, at, rules).or_else(|| self.tunnel_escape(start, at, rules)).unwrap_or_default()
        } else if let Some(route) = self.panic_path(start, at, actions, rules) { route } else { return };
        let cower = route.is_empty();

        //仇恨表只保存威慑之外的增量。开始惊逃时只降低这名敌人对该居民的总仇恨。
        let c = &self.citizens[i];
        let sight = self.spatial.battle_sight[j];
        if self.enemy_memory.get(&threat).is_some_and(|m| m.aggro.contains_key(&c.id))
            || (at.floor().distance_squared(c.pos.floor()) <= sight * sight && combat_sight(&self.terrain, at, c.pos))
        {
            let base = self.citizen_menace(c);
            let extra = self.enemy_memory.entry(threat).or_default().aggro.entry(c.id).or_default();
            *extra = ((base + *extra) * rules.player_aggro_multiplier).max(1.0) - base;
        }
        crate::scheduler::interrupt_citizen_task(self, i, false);
        crate::survival_tasks::drop_held_item_now(self, i);
        let c = &mut self.citizens[i];
        c.melee.cancel();
        c.attack_cd = 0.0;
        c.task = CitizenTask::Panic { threat, cower };
        self.towns[c.owner as usize].combat.engage(threat);
        c.bubble = Some((crate::survival::BubbleKind::Alert, 3.0));
        if cower {
            c.set_anim(AnimState::Cower, true);
        } else {
            c.path = route;
            c.set_anim(AnimState::Panic, true);
        }
    }

    //来袭者可以是居民、守护兽或机关，离场后不再引起恐慌。
    fn enemy_threat_position(&self, id: u32) -> Option<Vec3> {
        if let Some(i) = self.citizens.index_of(id) {
            let c = &self.citizens[i];
            return (!c.is_incapacitated() && !self.on_expedition(c)).then_some(c.pos);
        }
        if self.visits().any(|v| v.guardian_target() == Some(id)) {
            return self.siege_position(crate::combat::SiegeTarget::Guardian(id));
        }
        self.furniture.iter().find(|f| f.id == id && f.built && f.hp > 0.0 && f.gizmo.is_some())
            .map(|f| f.pos)
    }

    //只在实际受击时判断战斗职业的勇气。纯嘲讽和持续灼烧不算新的攻击。
    pub(crate) fn enemy_panic_on_hit(&mut self, j: usize, attacker: u32) {
        let m = &self.hostiles[j];
        if m.hp <= 0.0 || m.panic.is_some() || m.hit_stunned() { return; }
        let data = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.enemy_needs_rules_engagement");
        let Some(def) = m.tuning(data) else { return };
        let Some(actions) = def.moves.panic else { return };
        let rules = data.constants.battle.panic;
        if def.moves.is_combat && m.hp > m.max_hp * actions.threshold.unwrap_or(rules.default_threshold) {
            let menace = if self.visits().any(|v| v.guardian_target() == Some(attacker)) {
                self.guardian_form().menace
            } else {
                self.citizens.index_of(attacker).map_or(0.0, |i| self.citizen_menace(&self.citizens[i]))
            };
            if menace <= m.effective_courage(&self.resources) * self.mod_state.battle.vigor(m.id, &self.resources, false) { return; }
        }
        if let Some(at) = self.enemy_threat_position(attacker) {
            self.begin_enemy_panic(j, attacker, at, actions, rules);
        }
    }

    //打断尚未生效的攻击和治疗。已发射的弹药与窃贼身上携带的物品保持原有归属。
    fn begin_enemy_panic(&mut self, j: usize, threat: u32, at: Vec3, actions: JobPanic, rules: PanicRules) {
        let m = &self.hostiles[j];
        if self.hostile_at_truce(m) || m.raid_order(&self.towns).is_some_and(|(_, leaving, _)| leaving) {
            return;
        }
        let Some(path) = self.panic_path(standing_cell(m.pos.into()), at, actions, rules) else { return };
        let m = &mut self.hostiles[j];
        m.cancel_aim();
        m.melee_sound = None;
        m.healing_target = None;
        m.anim_time = 0.0;
        m.moving = false;
        m.repath_timer = 0.0;
        m.panic = Some(EnemyPanic { threat, destination: path.back().copied() });
        m.path = path;
    }

    //读档后路径队列为空，按原终点重新检查直线，不重抽动作和逃跑方向。
    fn continue_enemy_panic(&mut self, j: usize, state: EnemyPanic, rules: PanicRules) {
        let m = &self.hostiles[j];
        if !self.hostile_at_truce(m) && self.enemy_threat_position(state.threat).is_some()
            && !m.raid_order(&self.towns).is_some_and(|(_, leaving, _)| leaving)
        {
            if let Some(end) = state.destination {
                if !m.path.is_empty() { return; }
                let start = standing_cell(m.pos.into());
                if start != end && let Some(path) = direct_route(&self.terrain, start, (end - start).as_vec3(), 0.0)
                    && path.back() == Some(&end)
                {
                    self.hostiles[j].path = path;
                    return;
                }
            } else if m.anim_time < rules.cower_seconds { return; }
        }
        let m = &mut self.hostiles[j];
        m.panic = None;
        m.path.clear();
        m.anim_time = 0.0;
        m.repath_timer = 0.0;
    }

    //索敌前更新避险。仅有胆怯观察器的非战斗职业需要主动查询视野。
    pub(super) fn step_enemy_panic(&mut self, menace: &[f32], nearby: &mut Vec<usize>) {
        if self.hostiles.is_empty() { return; }
        let rules = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.enemy_needs_rules_engagement_avoid").constants.battle.panic;
        for j in 0..self.hostiles.len() {
            let m = &self.hostiles[j];
            if m.hp <= 0.0 || m.hit_stunned() { continue; }
            if let Some(state) = m.panic {
                self.continue_enemy_panic(j, state, rules);
                continue;
            }
            if (self.tick_count + u64::from(m.id)) % 15 != 0 { continue; }
            let data = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.enemy_needs_professional_template_avoid");
            let Some(def) = m.tuning(data) else { continue };
            let Some(actions) = def.moves.panic.filter(|p| p.avoid && !def.moves.is_combat) else { continue };
            if self.hostile_at_truce(m) { continue; }
            let pos = Vec3::from_array(m.pos);
            let sight = self.spatial.battle_sight[j];
            self.spatial.citizens.query_radius(pos, sight.min(rules.default_max_distance), nearby);
            let mut best = None;
            let mut score = 0.0;
            let courage = m.effective_courage(&self.resources) * self.mod_state.battle.vigor(m.id, &self.resources, false);
            for &i in nearby.iter() {
                let c = &self.citizens[i];
                let rating = threat_score(menace[i], courage, pos.distance_squared(c.pos),
                    rules.default_min_distance, rules.default_max_distance);
                if rating > score && pos.floor().distance_squared(c.pos.floor()) <= sight * sight
                    && !self.on_expedition(c) && combat_sight(&self.terrain, pos, c.pos)
                {
                    best = Some((c.id, c.pos));
                    score = rating;
                }
            }
            if let Some((id, at)) = best { self.begin_enemy_panic(j, id, at, actions, rules); }
        }
    }
}

use sh_assets::i18n as lang;
use glam::IVec3;
use serde::{Deserialize, Serialize};
use sh_assets::activities::Research;
use crate::{AnimState, Citizen, CitizenTask, GameWorld, PartyOrder, PlacedFurniture, calendar::TICKS_PER_HOUR,
    nav::FailureCooldowns, scheduler::interrupt_citizen_task, work_supplies};

mod fishing;
mod piles;
mod refits;
mod service;
mod research;
pub use fishing::{Trap, TrapPreview};

//进度由设施持有，居民中断后不丢失上一次完成的阶段。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Activity {
    Training { health: u16 },
    Research { mode: usize, stage: usize, completed: u8, ready: u64 },
    Fishing(Trap),
    Refit(Option<usize>),
    Recover { ready: u64, target: String },
    Variant(usize),
    Servings(crate::storage::FoodState),
    Opening { all: bool },
}

//玩家仅提交操作，收益及冷却由房主结算。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Order { Study(usize), Capture(bool), Remove, Refit(Option<usize>), Unpack { all: bool }, CancelUnpack, ReleaseAquatic, Lure(u8) }

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
enum Action { Practice, Repair, Study(usize, usize), Fish, Refit(usize), Unpack }

//设施预约在整个寻路和操作期间保持唯一。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Work {
    pub(crate) id: u32,
    action: Action,
    pub(crate) pickup: Option<(work_supplies::Source, crate::ResourceId)>,
    remaining: f32,
}

impl PlacedFurniture {
    //未使用过的花园从第一个研究方向开始。
    pub fn study_state(&self) -> (usize, usize, u8, u64) {
        if let Some(Activity::Research { mode, stage, completed, ready }) = self.activity.as_deref() {
            (*mode, *stage, *completed, *ready)
        } else { (0, 0, 0, 0) }
    }

    //同步前确认记录属于对应种类的设施。
    pub(crate) fn valid_activity(&self, w: &GameWorld) -> bool {
        let d = &w.resources.activities;
        match self.activity.as_deref() {
            None => d.fishing.get(&self.uri).is_none_or(|f| f.bank_radius > 0),
            Some(Activity::Opening { .. }) => d.piles.contains_key(&self.uri) && self.built && !self.should_restock,
            Some(Activity::Servings(food)) => d.service.get(&self.uri).is_some_and(|s| food.portions <= s.count),
            Some(Activity::Refit(choice)) => d.refits.get(&self.uri).is_some_and(|v| choice.is_none_or(|n| n < v.len())),
            Some(Activity::Variant(n)) => d.refits.get(&self.uri).and_then(|v| v.get(*n)).is_some_and(|o| o.variant.is_some()),
            Some(Activity::Recover { target, .. }) => d.refits.values().flatten()
                .any(|o| o.to == self.uri && o.after.as_ref().is_some_and(|r| &r.target == target)),
            Some(Activity::Training { health }) => d.training.get(&self.uri).is_some_and(|t| *health <= t.health),
            Some(Activity::Research { mode, stage, completed, .. }) => d.research.get(&self.uri)
                .is_some_and(|g| *completed < g.uses && g.modes.get(*mode).is_some_and(|m| *stage < m.stages.len())),
            Some(Activity::Fishing(t)) => self.built && !self.should_restock
                && w.terrain.in_bounds(t.water.x, t.water.y, t.water.z)
                && d.fishing.get(&self.uri).is_some_and(|def| {
                    let distance = (self.cell.x - t.water.x).abs() + (self.cell.z - t.water.z).abs();
                    t.installed == (def.bank_radius != 0) && (1..=i32::from(def.bank_radius.max(1))).contains(&distance)
                        && usize::from(t.lure) < def.lures.len().max(1) && (!t.capture || def.lures.is_empty())
                }),
        }
    }

    //拆堆按采集权限派发，其他设施要求居民职业，魔像不能凭工人身份接单。
    fn available(&self, w: &GameWorld, c: &Citizen, job: &str) -> Option<Action> {
        let d = &w.resources.activities;
        if self.opening_pile() { return Some(Action::Unpack); }
        if c.race == crate::CitizenRace::Construct { return None; }
        if let Some(n) = self.refit() {
            let opt = &d.refits[&self.uri][n];
            return (self.occupant_citizen.is_none() && !w.traveler_has_bed(self.id)
                && (opt.jobs.iter().any(|k| k == job) || opt.jobs.is_empty() && c.job == crate::JobId::Worker))
                .then_some(Action::Refit(n));
        }
        //训练木偶残损时可由工程师修理，严重破损后必须修好才能再训练。
        if let Some(t) = d.training.get(&self.uri) {
            let hp = self.training_health(t.health);
            if job == t.repair_job && hp < t.health { return Some(Action::Repair); }
            return (!c.avoid_training && t.jobs.get(job).is_some_and(|&cap| c.job_level <= cap)
                && u32::from(hp) * 100 >= u32::from(t.health) * u32::from(t.disable)
                && matches!(w.current_order(c).0, PartyOrder::None)).then_some(Action::Practice);
        }
        if let Some(g) = d.research.get(&self.uri) {
            let (mode, stage, _, ready) = self.study_state();
            let m = &g.modes[mode];
            return (job == m.job && c.job_level >= m.level && w.tick_count >= ready).then_some(Action::Study(mode, stage));
        }
        let trap = self.fishery()?;
        (d.fishing[&self.uri].job == job && trap.due.is_some_and(|n| n <= w.tick_count)).then_some(Action::Fish)
    }

    //新安装的假人拥有完整耐久。
    pub fn training_health(&self, max: u16) -> u16 {
        if let Some(Activity::Training { health }) = self.activity.as_deref() { *health } else { max }
    }
}

impl GameWorld {
    //改换研究方向只允许在两个周期之间进行，不能借此重置冷却。
    pub(crate) fn configure_activity(&mut self, owner: u8, id: u32, order: Order) {
        let Some(idx) = self.furniture.iter().position(|f| f.id == id && f.owner == owner && f.built && !f.should_restock
            && !self.fixture_relocating(id) && !self.dismantling_fixture(f)) else { return };
        let f = &mut self.furniture[idx];
        match order {
            Order::Unpack { all } => return self.order_pile(idx, Some(all)),
            Order::CancelUnpack => return self.order_pile(idx, None),
            Order::ReleaseAquatic => return self.release_aquatic(idx),
            Order::Refit(choice) => return self.request_refit(idx, choice),
            Order::Study(mode) => {
                let Some(g) = self.resources.activities.research.get(&f.uri) else { return };
                let (_, stage, completed, ready) = f.study_state();
                if stage != 0 || mode >= g.modes.len() || f.reserved_by.is_some() { return; }
                f.activity = Some(Box::new(Activity::Research { mode, stage, completed, ready }));
            }
            Order::Lure(lure) => {
                let Some(Activity::Fishing(trap)) = f.activity.as_deref_mut() else { return };
                if f.reserved_by.is_some() || usize::from(lure) >= self.resources.activities.fishing[&f.uri].lures.len() { return; }
                trap.lure = lure;
            }
            Order::Capture(capture) => {
                let Some(Activity::Fishing(trap)) = f.activity.as_deref_mut() else { return };
                if !self.resources.activities.fishing[&f.uri].lures.is_empty()
                    || trap.due.is_some_and(|n| n <= self.tick_count) { return; }
                trap.capture = capture;
            }
            Order::Remove if f.fish_trap().is_some() => {
                self.remove_furniture_raw(idx);
                self.update_fish_traps();
            }
            _ => return,
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //弓箭手在射程内寻找无遮挡站位，其余职业走到设施边。
    fn activity_stands(&self, c: &Citizen, f: &PlacedFurniture, op: Action) -> Vec<IVec3> {
        if op != Action::Practice || self.attack_reach(c).launch.is_none() { return self.installation_stands(f); }
        let range = self.attack_range(c).floor() as i32;
        let mut out = Vec::new();
        //避开靶座周围的近战站位，四条正向射线被遮住时仍能从斜侧练习。
        for dist in 3..=range {
            for dx in [-dist, 0, dist] {
                for dz in [-dist, 0, dist] {
                    if dx == 0 && dz == 0 || dx * dx + dz * dz > range * range { continue; }
                    crate::scheduler::try_push_stand_cell(&self.terrain, f.cell.x + dx,
                        f.cell.z + dz, f.cell.y, &mut out);
                }
            }
        }
        out.retain(|p| self.terrain.has_line_of_sight(p.as_vec3() + glam::Vec3::new(0.5, 1.5, 0.5),
            f.pos + glam::Vec3::Y));
        out
    }

    //每轮派工只扫描一次设施，未到收笼和研究时间的设施不进入候选。
    pub(crate) fn available_stations(&self) -> Vec<usize> {
        let d = &self.resources.activities;
        self.furniture.iter().enumerate().filter_map(|(idx, f)| {
            if !f.built || f.should_restock || f.reserved_by.is_some() { return None; }
            let open = match f.activity.as_deref() {
                None => d.training.contains_key(&f.uri) || d.research.contains_key(&f.uri),
                Some(Activity::Training { .. } | Activity::Refit(Some(_)) | Activity::Opening { .. }) => true,
                Some(Activity::Research { ready, .. }) => *ready <= self.tick_count,
                Some(Activity::Fishing(t)) => t.due.is_some_and(|n| n <= self.tick_count),
                _ => false,
            };
            (open && !self.dismantling_fixture(f) && !self.fixture_relocating(f.id)).then_some(idx)
        }).collect()
    }

    //先完成职业正事，剩余派工预算只用于可达且无人占用的设施。
    pub(crate) fn dispatch_activity(&mut self, i: usize, budget: &mut usize, stations: &[usize], unpack: bool) -> bool {
        let c = &self.citizens[i];
        if *budget == 0 || c.carrying.is_some() || c.carrying_reserve.is_some() || c.working_for.is_some() { return false; }
        let job = c.job.alias(&self.resources);
        let res = self.resources.clone();
        let d = &res.activities;
        let start = c.cell_pos();
        let mut choices = Vec::new();
        for &idx in stations {
            let f = &self.furniture[idx];
            if f.owner != c.owner || f.reserved_by.is_some() || f.opening_pile() != unpack { continue; }
            let Some(op) = f.available(self, c, job) else { continue };
            if self.cooldowns.is_cooling(FailureCooldowns::pack_id(23, f.id), self.tick_count) { continue; }
            choices.push(((start - f.cell).length_squared(), f.id, idx, op));
        }
        choices.sort_unstable_by_key(|r| (r.0, r.1));
        let who = c.id;
        for (_, id, idx, action) in choices {
            if *budget == 0 { break; }
            *budget -= 1;
            let c = &self.citizens[i];
            let f = &self.furniture[idx];
            let goals = self.activity_stands(c, f, action);
            let remaining = match action {
                Action::Refit(n) => c.fiddle_seconds(&res) * f32::from(d.refits[&f.uri][n].actions),
                Action::Practice => f32::from(d.training[&f.uri].seconds),
                Action::Repair | Action::Unpack => c.fiddle_seconds(&self.resources),
                Action::Study(m, s) => c.fiddle_seconds(&self.resources) * f32::from(d.research[&f.uri].modes[m].stages[s].actions),
                Action::Fish => d.fishing[&f.uri].duration_ms() as f32 * 0.001,
            };
            let plan = if let Action::Refit(n) = action && !d.refits[&f.uri][n].materials.is_empty() {
                let allowed = &d.refits[&f.uri][n].materials;
                if self.topology.any_connected(start, &goals) {
                    work_supplies::route_to_source(self, i, |v| allowed.contains(&v))
                        .map(|(source, kind, path)| (Some((source, kind)), path))
                } else { None }
            } else {
                work_supplies::site_route(self, start, goals).map(|path| (None, path))
            };
            let Some((pickup, path)) = plan else {
                self.cooldowns.mark_failed(FailureCooldowns::pack_id(23, id), self.tick_count);
                continue;
            };
            self.furniture[idx].reserved_by = Some(who);
            let c = &mut self.citizens[i];
            c.path = path.into();
            c.task = CitizenTask::Activity(Work { id, action, remaining, pickup });
            return true;
        }
        false
    }
}

impl Work {
    //供居民状态栏显示。
    pub(crate) fn label(self) -> &'static str {
        if self.pickup.is_some() { return lang::tr("sim.activities.retrieving_materials"); }
        match self.action {
            Action::Unpack => lang::tr("sim.activities.dismantling_resource_stacks"),
            Action::Refit(_) => lang::tr("sim.activities.situ_processing"),
            Action::Practice => lang::tr("sim.activities.practice_fighting"), Action::Repair => lang::tr("sim.activities.repair_training_facilities"),
            Action::Study(..) => lang::tr("sim.activities.studying_new_seeds"), Action::Fish => lang::tr("sim.activities.take_fish_cage"),
        }
    }

    //每次抵达后核对归属、职业和任务，取消后不产生经验或掉落。
    pub(crate) fn step(mut self, w: &mut GameWorld, i: usize, dt: f32, budget: &mut usize) {
        let c = &w.citizens[i];
        let Some(idx) = w.furniture.iter().position(|f| f.id == self.id && f.owner == c.owner
            && f.built && !f.should_restock && f.reserved_by == Some(c.id)
            && !w.fixture_relocating(f.id) && !w.dismantling_fixture(f)
            && f.available(w, c, c.job.alias(&w.resources)) == Some(self.action))
            else { return interrupt_citizen_task(w, i, false) };
        if let Some(pickup) = self.pickup.take() {
            return work_supplies::collect_for_site(w, i, budget, pickup, CitizenTask::Activity(self),
                |w| w.installation_stands(&w.furniture[idx]));
        }
        let anim = match self.action {
            Action::Refit(_) | Action::Repair => AnimState::Work,
            Action::Practice if w.attack_reach(c).launch.is_some() => AnimState::BowShot,
            Action::Practice => AnimState::MeleeSwing,
            Action::Study(..) => AnimState::Hoe,
            Action::Fish if w.resources.activities.fishing[&w.furniture[idx].uri].rod => {
                let d = &w.resources.activities;
                let end = d.fishing[&w.furniture[idx].uri].duration_ms() as f32;
                let [cast, reel] = d.angling.as_ref().unwrap().phases_ms.map(f32::from);
                if self.remaining * 1000. > end - cast { AnimState::FishCast }
                else if self.remaining * 1000. > reel { AnimState::FishWait }
                else { AnimState::FishReel }
            }
            Action::Fish | Action::Unpack => AnimState::Fiddle,
        };
        self.remaining -= dt;
        if (c.anim_state != anim || self.remaining <= 0.0)
            && !w.activity_stands(c, &w.furniture[idx], self.action).contains(&c.cell_pos()) {
            return interrupt_citizen_task(w, i, false);
        }
        if let Action::Refit(n) = self.action && self.remaining <= 0.0 {
            let f = &w.furniture[idx];
            let opt = &w.resources.activities.refits[&f.uri][n];
            let target = w.resources.find(&opt.to).unwrap();
            if !c.carrying.map_or(opt.materials.is_empty(), |v| opt.materials.contains(&v))
                || opt.to != f.uri && !w.installation_cell_allowed(target, f.cell, f.yaw, Some(f.id), None) {
                w.cooldowns.mark_failed(FailureCooldowns::pack_id(23, self.id), w.tick_count);
                return interrupt_citizen_task(w, i, false);
            }
        }
        let c = &mut w.citizens[i];
        let f = &w.furniture[idx];
        let target = f.fishery().filter(|t| t.installed).map_or(f.pos, |t| t.water.as_vec3() + glam::Vec3::splat(0.5));
        work_supplies::face(c, target);
        c.set_anim(anim, c.anim_state != anim);
        if anim == AnimState::BowShot { w.practice_shot(i, w.furniture[idx].pos, dt); }
        if self.remaining > 0.0 { w.citizens[i].task = CitizenTask::Activity(self); return; }
        let res = w.resources.clone();
        w.furniture[idx].reserved_by = None;
        let f = &w.furniture[idx];
        match self.action {
            Action::Unpack => {
                if !crate::ai::JobCapabilities::for_citizen(w, &w.citizens[i]).regular_harvest {
                    return interrupt_citizen_task(w, i, false);
                }
                if w.unpack_pile(i, idx) {
                    let c = &mut w.citizens[i];
                    self.remaining = c.fiddle_seconds(&res);
                    c.set_anim(anim, true);
                    c.task = CitizenTask::Activity(self);
                    return;
                }
            }
            Action::Refit(n) => w.finish_refit(i, idx, n, &res.activities.refits[&f.uri][n]),
            Action::Study(m, s) => w.complete_research(i, idx, &res.activities.research[&f.uri], m, s),
            Action::Fish => w.collect_fish(i, idx, &res.activities.fishing[&f.uri]),
            Action::Repair | Action::Practice => {
                let t = &res.activities.training[&f.uri];
                let health = if self.action == Action::Repair { t.health }
                    else { f.training_health(t.health).saturating_sub(w.attack_power(&w.citizens[i]).ceil().max(1.0) as u16) };
                w.furniture[idx].activity = Some(Box::new(Activity::Training { health }));
                w.award_job_action(i, if self.action == Action::Repair { "repair" } else { "training" });
            }
        }
        let c = &mut w.citizens[i];
        c.task = CitizenTask::Idle;
        c.set_anim(AnimState::Idle, true);
        w.rev_world_state = w.rev_world_state.wrapping_add(1);
    }
}

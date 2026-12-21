use sh_assets::i18n as lang;
use sh_sim::{
    CitizenTask, CombatEffect, ConstructionPhase, FarmPlotState, GameWorld, JobId, SimEvent,
    StressColonyInit, StressScenario,
};

use crate::renderer::RenderStats;

//工地拆除后仍保留原关卡，方便按相同条件重新测试。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConstructionTest {
    Inn,
    Tower,
}

// 压力测试运行阶段状态机
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StressBenchPhase {
    #[default]
    Inactive,
    Construction(u32, ConstructionTest),
    Running,
    ReportOpen,
    FreeRoam,
}

//实时面板和结算报告共用同一份战况快照。
#[derive(Debug, Clone, Copy, Default)]
pub struct ColonyLiveSnapshot {
    pub total_citizens: usize,
    pub active_harvest: usize,
    pub active_farm: usize,
    pub active_build: usize,
    pub active_mod_work: usize,
    pub active_haul: usize,
    pub active_care: usize,
    pub active_fight: usize,
    pub fleeing: usize,
    pub cowering: usize,
    pub incapacitated_citizens: usize,
    pub idle_citizens: usize,
    pub alive_hostiles: usize,
    pub enemy_fleeing: usize,
    pub enemy_cowering: usize,
    pub active_projectiles: usize,
    pub knights_alive: usize,
    pub footmen_alive: usize,
    pub archers_alive: usize,
    pub clerics_alive: usize,
    pub farm_tilled_or_more: usize,
    pub farm_planted_or_mature: usize,
    pub farm_total: usize,
    pub build_voxels_placed: usize,
    pub build_voxels_total: usize,
    pub buildings_completed: usize,
    pub buildings_total: usize,
    pub harvest_remaining_marked: usize,
}

impl ColonyLiveSnapshot {
    //按当前动作统计双方仍在场的单位。
    pub fn capture(world: &GameWorld) -> Self {
        let mut s = Self {
            total_citizens: world.citizens.len(),
            active_projectiles: world.projectiles.len(),
            farm_total: world.farm_plots.len(),
            buildings_total: world.buildings.len(),
            ..Self::default()
        };
        for m in world.hostiles.iter().filter(|m| m.hp > 0.0) {
            s.alive_hostiles += 1;
            if let Some(state) = m.panic {
                if state.destination.is_some() { s.enemy_fleeing += 1; } else { s.enemy_cowering += 1; }
            }
        }
        for c in &world.citizens {
            if c.is_incapacitated() {
                s.incapacitated_citizens += 1;
            } else {
                match c.job {
                    JobId::Knight => s.knights_alive += 1,
                    JobId::Footman => s.footmen_alive += 1,
                    JobId::Archer => s.archers_alive += 1,
                    JobId::Cleric => s.clerics_alive += 1,
                    _ => {}
                }
            }
            match c.task {
                CitizenTask::Harvest { .. } | CitizenTask::ClearItem { .. }
                | CitizenTask::MineWork { .. } | CitizenTask::TrapPatrol { .. } => {
                    s.active_harvest += 1
                }
                CitizenTask::AnimalWork(_) | CitizenTask::TendPasture { .. } | CitizenTask::Planter(_) | CitizenTask::Activity(_) | CitizenTask::Alter(_) | CitizenTask::Fertilize(_)
                | CitizenTask::FarmWork { .. } | CitizenTask::DropHarvest { .. } => s.active_farm += 1,
                CitizenTask::ModWork { .. } => s.active_mod_work += 1,
                CitizenTask::BuildWork { .. }
                | CitizenTask::CraftWork { .. } | CitizenTask::CraftHandling(_)
                | CitizenTask::RepairSiege { .. } => s.active_build += 1,
                CitizenTask::Promoting { .. } | CitizenTask::CollectTool(_) | CitizenTask::CollectGear(_) | CitizenTask::WorkSupply(_) | CitizenTask::HaulPickup { .. }
                | CitizenTask::PickingUp { .. } | CitizenTask::CraftDelivery(_)
                | CitizenTask::HaulDeliver { .. }
                | CitizenTask::HaulLoose { .. }
                | CitizenTask::LightFire(_)
                | CitizenTask::PuttingDown { .. } => s.active_haul += 1,
                CitizenTask::Fight { .. } | CitizenTask::PatrolDuty { .. } => s.active_fight += 1,
                CitizenTask::Panic { cower: false, .. } => s.fleeing += 1,
                CitizenTask::Panic { cower: true, .. } => s.cowering += 1,
                CitizenTask::Rescue { .. } | CitizenTask::HealPatient { .. }
                | CitizenTask::ClericCare { .. } => s.active_care += 1,
                CitizenTask::Idle
                | CitizenTask::MoveTo
                | CitizenTask::Teleport { .. } | CitizenTask::Dance { .. }
                | CitizenTask::Celebrate { .. }
                | CitizenTask::VictoryParty { .. } | CitizenTask::Farewell { .. } | CitizenTask::DepartTown { .. }
                | CitizenTask::PetChat { .. }
                | CitizenTask::Pray { .. }
                | CitizenTask::AdmireFire { .. }
                | CitizenTask::Eat { .. } | CitizenTask::ConsumeNeed(_)
                | CitizenTask::SeekFood { .. }
                | CitizenTask::SeekBed { .. }
                | CitizenTask::Sleep { .. }
                | CitizenTask::AwaitExit { .. } => s.idle_citizens += 1,
            }
        }
        for p in &world.farm_plots {
            if p.state != FarmPlotState::Untilled {
                s.farm_tilled_or_more += 1;
            }
            if matches!(p.state, FarmPlotState::Growing { .. } | FarmPlotState::Mature { .. }) {
                s.farm_planted_or_mature += 1;
            }
        }
        for b in &world.buildings {
            s.build_voxels_total += b.voxels.len();
            s.build_voxels_placed += b.placed_voxel_count();
            if b.phase == ConstructionPhase::Completed {
                s.buildings_completed += 1;
            }
        }
        s.harvest_remaining_marked = world.marked_harvest_count();
        s
    }

    //救援、送药和前往治疗中的居民也在执行城镇工作。
    pub fn working_total(&self) -> usize {
        self.active_harvest + self.active_farm + self.active_build + self.active_haul + self.active_care + self.active_mod_work
    }

    //避险者仍存活，但不计入交战或闲置人数。
    pub fn standing_citizens(&self) -> usize {
        self.total_citizens.saturating_sub(self.incapacitated_citizens)
    }

    //斜线两侧始终按守军、敌军排列。
    pub fn panic_summary(&self) -> String {
        lang::trf("client.stress_bench.run_away_stifling", &[format_args!("{}", self.fleeing),
                    format_args!("{}", self.enemy_fleeing),
                    format_args!("{}", self.cowering),
                    format_args!("{}", self.enemy_cowering)])
    }
}

//记录压力场景的帧率、模拟速度、绘制批次和居民产出。
pub struct StressBenchState {
    pub phase: StressBenchPhase,
    pub init: StressColonyInit,
    pub target_duration_secs: f32,
    pub world_gen_ms: f32,
    pub mesh_upload_ms: f32,
    pub elapsed_secs: f32,
    pub frame_count: u64,
    pub total_sim_ticks: u64,
    times: crate::frame_time::FrameTimes,
    pub fps_chart: Vec<f32>,
    pub tps_chart: Vec<f32>,
    pub sim_ms_sum: f64,
    pub sim_ms_max: f32,
    pub frame_ms_sum: f64,
    pub frame_ms_max: f32,
    pub draw_calls_sum: u64,
    pub visible_citizens_sum: u64,
    pub visible_hostiles_sum: u64,
    pub visible_chunks_sum: u64,
    pub live_fps: f32,
    pub live_tps: f32,
    pub live_sim_ms: f32,
    pub harvest_completed_events: u32,
    pub farm_tilled_events: u32,
    pub farm_planted_events: u32,
    pub farm_harvested_events: u32,
    pub items_delivered_events: u32,
    pub combat_attacks: u32,
    pub combat_hits: u32,
    fire_starts: u32,
    slow_starts: u32,
    infection_starts: u32,
    flight_blocks: u32,
    flight_parries: u32,
    flight_dodges: u32,
    pub combat_heals: u32,
    cleric_casts: u32,
    cleric_pulses: u32,
    pulse_recipients: u32,
    life_restored: f64,
    enemy_casts: u32,
    enemy_restored: f64,
    medicines_used: u32,
    medicine_health: f64,
    medicine_guts: f64,
    pub combat_defenses: u32,
    pub hostiles_defeated_events: u32,
    pub snapshot: ColonyLiveSnapshot,
    pub copied_feedback_timer: f32,
    win_time: f32,
    win_frames: u32,
    win_ticks: u64,
    win_sim_ms: f32,
}

impl Default for StressBenchState {
    fn default() -> Self {
        Self {
            phase: StressBenchPhase::Inactive,
            init: StressColonyInit::default(),
            target_duration_secs: 60.0,
            world_gen_ms: 0.0,
            mesh_upload_ms: 0.0,
            elapsed_secs: 0.0,
            frame_count: 0,
            total_sim_ticks: 0,
            times: Default::default(),
            fps_chart: Vec::new(),
            tps_chart: Vec::new(),
            sim_ms_sum: 0.0,
            sim_ms_max: 0.0,
            frame_ms_sum: 0.0,
            frame_ms_max: 0.0,
            draw_calls_sum: 0,
            visible_citizens_sum: 0,
            visible_hostiles_sum: 0,
            visible_chunks_sum: 0,
            live_fps: 0.0,
            live_tps: 0.0,
            live_sim_ms: 0.0,
            harvest_completed_events: 0,
            farm_tilled_events: 0,
            farm_planted_events: 0,
            farm_harvested_events: 0,
            items_delivered_events: 0,
            combat_attacks: 0,
            combat_hits: 0,
            fire_starts: 0,
            slow_starts: 0,
            infection_starts: 0,
            flight_blocks: 0,
            flight_parries: 0,
            flight_dodges: 0,
            combat_heals: 0,
            cleric_casts: 0,
            cleric_pulses: 0,
            pulse_recipients: 0,
            life_restored: 0.0,
            enemy_casts: 0,
            enemy_restored: 0.0,
            medicines_used: 0,
            medicine_health: 0.0,
            medicine_guts: 0.0,
            combat_defenses: 0,
            hostiles_defeated_events: 0,
            snapshot: ColonyLiveSnapshot::default(),
            copied_feedback_timer: 0.0,
            win_time: 0.0,
            win_frames: 0,
            win_ticks: 0,
            win_sim_ms: 0.0,
        }
    }
}

impl StressBenchState {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    // 压测地图就绪并上传 Vulkan 网格后启动 60 秒正式采样
    pub fn begin(&mut self, init: StressColonyInit, world_gen_ms: f32, mesh_upload_ms: f32, world: &GameWorld) {
        *self = Self {
            phase: StressBenchPhase::Running,
            snapshot: ColonyLiveSnapshot::capture(world),
            init,
            target_duration_secs: 60.0,
            world_gen_ms,
            mesh_upload_ms,
            times: Default::default(),
            fps_chart: Vec::with_capacity(140),
            tps_chart: Vec::with_capacity(140),
            ..Self::default()
        };
    }

    // 每帧采样真实帧间隔、模拟步数、CPU 模拟耗时、渲染统计与世界产出事件
    pub fn record_frame(
        &mut self,
        raw_dt: f32,
        sim_ticks: usize,
        sim_ms: f32,
        stats: RenderStats,
        events: &[SimEvent],
        world: &GameWorld,
    ) -> bool {
        if self.copied_feedback_timer > 0.0 {
            self.copied_feedback_timer = (self.copied_feedback_timer - raw_dt).max(0.0);
        }
        if self.phase != StressBenchPhase::Running {
            return false;
        }

        let dt = raw_dt.max(1e-5);
        self.elapsed_secs += dt;
        self.frame_count += 1;
        self.total_sim_ticks += sim_ticks as u64;

        let frame_ms = dt * 1000.0;
        self.times.add((f64::from(dt) * 1e9).round() as u64);
        self.sim_ms_sum += sim_ms as f64;
        self.sim_ms_max = self.sim_ms_max.max(sim_ms);
        self.frame_ms_sum += frame_ms as f64;
        self.frame_ms_max = self.frame_ms_max.max(frame_ms);
        self.draw_calls_sum += stats.draw_calls as u64;
        self.visible_citizens_sum += stats.visible_citizens as u64;
        self.visible_hostiles_sum += stats.visible_hostiles as u64;
        self.visible_chunks_sum += stats.visible_chunks as u64;

        for ev in events {
            match ev {
                SimEvent::HarvestComplete { .. } => self.harvest_completed_events += 1,
                SimEvent::FarmSoilTilled { .. } => self.farm_tilled_events += 1,
                SimEvent::FarmCropPlanted { .. } => self.farm_planted_events += 1,
                SimEvent::FarmCropHarvested { .. } => self.farm_harvested_events += 1,
                SimEvent::ItemDelivered { .. } => self.items_delivered_events += 1,
                SimEvent::MedicineUsed { downed, amount, .. } => {
                    self.medicines_used += 1;
                    if *downed { self.medicine_guts += f64::from(*amount); }
                    else { self.medicine_health += f64::from(*amount); }
                }
                SimEvent::UndeadInfection { .. } => self.infection_starts += 1,
                SimEvent::ClericHealed { aura, amount, .. } => {
                    self.life_restored += f64::from(*amount);
                    if *aura {
                        self.pulse_recipients += 1;
                    } else {
                        self.cleric_casts += 1;
                        self.combat_heals += 1;
                    }
                }
                SimEvent::EnemyHealed { amount, .. } => {
                    self.enemy_casts += 1;
                    self.enemy_restored += f64::from(*amount);
                    self.combat_heals += 1;
                }
                SimEvent::ClericPulse { .. } => {
                    self.cleric_pulses += 1;
                    self.combat_heals += 1;
                }
                SimEvent::GizmoAction { .. } => self.combat_attacks += 1,
                SimEvent::Combat(eff) | SimEvent::FlightImpact { effect: eff, .. } => match eff {
                    CombatEffect::Attack { .. }
                    | CombatEffect::MonsterAttack { .. }
                    | CombatEffect::Cast { .. }
                    | CombatEffect::TurretFire { .. } => self.combat_attacks += 1,
                    CombatEffect::FireHit { .. } => {
                        self.combat_hits += 1;
                        self.fire_starts += 1;
                    }
                    CombatEffect::SlowHit { .. } => {
                        self.combat_hits += 1;
                        self.slow_starts += 1;
                    }
                    CombatEffect::Impact { .. }
                    | CombatEffect::Cleave { .. }
                    | CombatEffect::TrapTrigger { .. } => self.combat_hits += 1,
                    //地形和建筑上的火花不计入角色命中数。
                    CombatEffect::SurfaceImpact { .. } => {}
                    CombatEffect::Heal { .. } => {
                        self.combat_heals += 1
                    }
                    CombatEffect::Block { .. }
                    | CombatEffect::Parry { .. }
                    | CombatEffect::Dodge { .. } => {
                        self.combat_defenses += 1;
                        if matches!(ev, SimEvent::FlightImpact { .. }) {
                            match eff {
                                CombatEffect::Block { .. } => self.flight_blocks += 1,
                                CombatEffect::Parry { .. } => self.flight_parries += 1,
                                _ => self.flight_dodges += 1,
                            }
                        }
                    }
                    CombatEffect::TauntShout { .. } => self.combat_defenses += 1,
                    CombatEffect::Defeat { .. } => self.hostiles_defeated_events += 1,
                },
                _ => {}
            }
        }

        self.win_time += dt;
        self.win_frames += 1;
        self.win_ticks += sim_ticks as u64;
        self.win_sim_ms += sim_ms;
        if self.win_time >= 0.5 {
            //界面与曲线同频更新，逐帧计时和产出事件仍全量记录。
            self.snapshot = ColonyLiveSnapshot::capture(world);
            self.live_fps = self.win_frames as f32 / self.win_time;
            self.live_tps = self.win_ticks as f32 / self.win_time;
            //用实际执行的模拟步数计算平均耗时，排除没有推进模拟的帧。
            self.live_sim_ms = self.win_sim_ms / self.win_ticks.max(1) as f32;
            self.fps_chart.push(self.live_fps);
            self.tps_chart.push(self.live_tps);
            self.win_time = 0.0;
            self.win_frames = 0;
            self.win_ticks = 0;
            self.win_sim_ms = 0.0;
        }

        if self.elapsed_secs >= self.target_duration_secs {
            self.finish(world);
            return true;
        }
        false
    }

    //结束采样、定格全部统计快照并弹出性能报告
    pub fn finish(&mut self, world: &GameWorld) {
        if self.win_time > 0.05 && self.win_frames > 0 {
            self.fps_chart.push(self.win_frames as f32 / self.win_time);
            self.tps_chart.push(self.win_ticks as f32 / self.win_time);
            self.win_time = 0.0;
            self.win_frames = 0;
            self.win_ticks = 0;
            self.win_sim_ms = 0.0;
        }
        self.snapshot = ColonyLiveSnapshot::capture(world);
        self.phase = StressBenchPhase::ReportOpen;
    }

    pub fn avg_fps(&self) -> f32 {
        if self.elapsed_secs > 1e-3 {
            self.frame_count as f32 / self.elapsed_secs
        } else {
            0.0
        }
    }

    pub fn avg_tps(&self) -> f32 {
        if self.elapsed_secs > 1e-3 {
            self.total_sim_ticks as f32 / self.elapsed_secs
        } else {
            0.0
        }
    }

    //压测和持续采集使用相同的低帧统计。
    pub fn fps_range_and_lows(&self) -> (f64, f64, f64, f64) {
        let (min, max) = self.times.range();
        (min, max, self.times.low(100), self.times.low(1000))
    }

    pub fn tps_min_max(&self) -> (f32, f32) {
        if self.tps_chart.is_empty() {
            let a = self.avg_tps();
            return (a, a);
        }
        let mut mn = f32::INFINITY;
        let mut mx = 0.0_f32;
        for &v in &self.tps_chart {
            mn = mn.min(v);
            mx = mx.max(v);
        }
        (mn, mx)
    }

    // 真实单模拟步平均耗时（毫秒/Tick，不再被高渲染帧率稀释）
    pub fn avg_sim_ms(&self) -> f32 {
        if self.total_sim_ticks > 0 {
            (self.sim_ms_sum / self.total_sim_ticks as f64) as f32
        } else {
            0.0
        }
    }

    pub fn avg_frame_ms(&self) -> f32 {
        if self.frame_count > 0 {
            (self.frame_ms_sum / self.frame_count as f64) as f32
        } else {
            0.0
        }
    }

    pub fn avg_draw_calls(&self) -> f32 {
        if self.frame_count > 0 {
            self.draw_calls_sum as f32 / self.frame_count as f32
        } else {
            0.0
        }
    }

    pub fn avg_visible_citizens(&self) -> f32 {
        if self.frame_count > 0 {
            self.visible_citizens_sum as f32 / self.frame_count as f32
        } else {
            0.0
        }
    }

    // 计算采样期间平均同屏渲染的敌军数量
    pub fn avg_visible_hostiles(&self) -> f32 {
        if self.frame_count > 0 {
            self.visible_hostiles_sum as f32 / self.frame_count as f32
        } else {
            0.0
        }
    }

    //状态只计首次生效，远程防御按实际挡下的飞行物分类统计。
    pub(crate) fn status_summary(&self) -> String {
        lang::trf("client.stress_bench.bows_set_fire_slow_down", &[format_args!("{}", self.fire_starts),
                    format_args!("{}", self.slow_starts),
                    format_args!("{}", self.infection_starts),
                    format_args!("{}", self.flight_blocks),
                    format_args!("{}", self.flight_parries),
                    format_args!("{}", self.flight_dodges)])
    }

    //光环每次生效只计一次，受益人数和实际生命增量按目标分别累计。
    pub(crate) fn cleric_summary(&self) -> String {
        lang::trf("client.stress_bench.our_own_priest_second_halo", &[format_args!("{}", self.cleric_casts),
                    format_args!("{}", self.cleric_pulses),
                    format_args!("{}", self.pulse_recipients),
                    format_args!("{:.0}", self.life_restored),
                    format_args!("{}", self.enemy_casts),
                    format_args!("{:.0}", self.enemy_restored)])
    }

    //仅统计已经生效的用药，重伤患者恢复的意志和普通伤员恢复的生命分开记录。
    pub(crate) fn medicine_summary(&self) -> Option<String> {
        (self.medicines_used > 0).then(|| lang::trf("client.stress_bench.herbal_pharmacist_grandpa_resume_little", &[format_args!("{}", self.medicines_used),
            format_args!("{:.1}", self.medicine_health),
            format_args!("{:.1}", self.medicine_guts)]))
    }

    //导出与结算面板相同的统计结果。
    pub fn format_report_text(&self, gpu_name: &str) -> String {
        let snap = self.snapshot;
        let (fps_min, fps_max, fps_1p, fps_01p) = self.fps_range_and_lows();
        let (tps_min, tps_max) = self.tps_min_max();
        let medicine = self.medicine_summary().map_or_else(String::new, |line| format!("{line}\n"));
        if self.init.scenario == StressScenario::Battle500v500 {
            return lang::trf("client.stress_bench.rusty_vulkan_v500_army_battle", &[format_args!("{gpu_name}"),
                    format_args!("{}", self.init.map_size_xz),
                    format_args!("{}", self.init.map_size_xz),
                    format_args!("{}", self.init.citizens_spawned),
                    format_args!("{}", self.init.hostiles_spawned),
                    format_args!("{}", self.init.knights_spawned),
                    format_args!("{}", self.init.footmen_spawned),
                    format_args!("{}", self.init.archers_spawned),
                    format_args!("{}", self.init.clerics_spawned),
                    format_args!("{:.1}", self.world_gen_ms),
                    format_args!("{:.1}", self.mesh_upload_ms),
                    format_args!("{:.2}", self.elapsed_secs),
                    format_args!("{}", self.frame_count),
                    format_args!("{}", self.total_sim_ticks),
                    format_args!("{:.1}", self.avg_fps()),
                    format_args!("{:.1}", fps_1p),
                    format_args!("{fps_01p:.1}"),
                    format_args!("{:.1}", fps_min),
                    format_args!("{:.1}", fps_max),
                    format_args!("{:.2}", self.avg_frame_ms()),
                    format_args!("{:.1}", self.avg_tps()),
                    format_args!("{:.1}", tps_min),
                    format_args!("{:.1}", tps_max),
                    format_args!("{:.2}", self.avg_sim_ms()),
                    format_args!("{:.2}", self.sim_ms_max),
                    format_args!("{:.0}", self.avg_draw_calls()),
                    format_args!("{:.0}", self.avg_visible_citizens()),
                    format_args!("{:.0}", self.avg_visible_hostiles()),
                    format_args!("{}", snap.standing_citizens()),
                    format_args!("{}", snap.incapacitated_citizens),
                    format_args!("{}", snap.alive_hostiles),
                    format_args!("{}", self.init.hostiles_spawned),
                    format_args!("{}", self.hostiles_defeated_events),
                    format_args!("{}", self.combat_attacks),
                    format_args!("{}", self.combat_hits),
                    format_args!("{}", self.combat_heals),
                    format_args!("{}", self.combat_defenses),
                    format_args!("{}", snap.panic_summary()),
                    format_args!("{}", self.cleric_summary()),
                    format_args!("{}", self.status_summary()),
                    format_args!("{medicine}")]);
        }
        lang::trf("client.stress_bench.stonehearth_rust_vulkan_super_flat", &[format_args!("{gpu_name}"),
                format_args!("{}", self.init.map_size_xz),
                format_args!("{}", self.init.map_size_xz),
                format_args!("{}", snap.total_citizens),
                format_args!("{:.1}", self.world_gen_ms),
                format_args!("{:.1}", self.mesh_upload_ms),
                format_args!("{:.2}", self.elapsed_secs),
                format_args!("{}", self.frame_count),
                format_args!("{}", self.total_sim_ticks),
                format_args!("{:.1}", self.avg_fps()),
                format_args!("{:.1}", fps_1p),
                format_args!("{fps_01p:.1}"),
                format_args!("{:.1}", fps_min),
                format_args!("{:.1}", fps_max),
                format_args!("{:.2}", self.avg_frame_ms()),
                format_args!("{:.1}", self.avg_tps()),
                format_args!("{:.1}", tps_min),
                format_args!("{:.1}", tps_max),
                format_args!("{:.2}", self.avg_sim_ms()),
                format_args!("{:.2}", self.sim_ms_max),
                format_args!("{:.0}", self.avg_draw_calls()),
                format_args!("{:.0}", self.avg_visible_citizens()),
                format_args!("{}", self.harvest_completed_events),
                format_args!("{}", snap.farm_tilled_or_more),
                format_args!("{}", snap.farm_planted_or_mature),
                format_args!("{}", self.farm_harvested_events),
                format_args!("{}", snap.build_voxels_placed),
                format_args!("{}", snap.build_voxels_total),
                format_args!("{}", snap.buildings_completed),
                format_args!("{}", snap.buildings_total),
                format_args!("{}", self.items_delivered_events),
                format_args!("{medicine}")])
    }
}

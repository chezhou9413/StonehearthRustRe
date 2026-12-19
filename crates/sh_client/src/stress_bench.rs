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
                CitizenTask::Harvest { .. } | CitizenTask::MineWork { .. } | CitizenTask::TrapPatrol { .. } => {
                    s.active_harvest += 1
                }
                CitizenTask::AnimalWork(_) | CitizenTask::TendPasture { .. }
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
                | CitizenTask::Teleport { .. }
                | CitizenTask::Celebrate { .. }
                | CitizenTask::VictoryParty { .. } | CitizenTask::Farewell { .. } | CitizenTask::DepartTown { .. }
                | CitizenTask::PetChat { .. }
                | CitizenTask::Pray { .. }
                | CitizenTask::AdmireFire { .. }
                | CitizenTask::Eat { .. }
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
        format!("逃跑 {}/{} · 蜷缩 {}/{}", self.fleeing, self.enemy_fleeing, self.cowering, self.enemy_cowering)
    }
}

// 500 人压力测试核心性能采集器（精准统计耗时、FPS/1%Low、TPS、单帧模拟耗时、渲染批次与三线产出）
pub struct StressBenchState {
    pub phase: StressBenchPhase,
    pub init: StressColonyInit,
    pub target_duration_secs: f32,
    pub world_gen_ms: f32,
    pub mesh_upload_ms: f32,
    pub elapsed_secs: f32,
    pub frame_count: u64,
    pub total_sim_ticks: u64,
    fps_samples: Vec<f32>,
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
            fps_samples: Vec::new(),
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
            fps_samples: Vec::with_capacity(4096),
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

        let inst_fps = (1.0 / dt).clamp(1.0, 999.0);
        let frame_ms = dt * 1000.0;
        self.fps_samples.push(inst_fps);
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
            // 按实际执行的模拟步数计算单 Tick 耗时，杜绝高帧率零模拟帧稀释统计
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

    // 结束采样、定格全部统计快照并弹出原版性能报告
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
        self.fps_samples.sort_unstable_by(f32::total_cmp);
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

    //结算时已排序，反复查看报告不再复制采样历史。
    pub fn fps_min_max_low1(&self) -> (f32, f32, f32) {
        if self.fps_samples.is_empty() {
            return (0.0, 0.0, 0.0);
        }
        let sorted = &self.fps_samples;
        let min_v = sorted[0];
        let max_v = sorted[sorted.len() - 1];
        let idx = ((sorted.len() as f32 * 0.01).floor() as usize).min(sorted.len() - 1);
        (min_v, max_v, sorted[idx])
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
        format!("弓手点燃 {} 次、减速 {} 次，亡灵感染 {} 次　·　远程防御　格挡 {} 次、招架 {} 次、闪避 {} 次",
            self.fire_starts, self.slow_starts, self.infection_starts, self.flight_blocks, self.flight_parries, self.flight_dodges)
    }

    //光环每次生效只计一次，受益人数和实际生命增量按目标分别累计。
    pub(crate) fn cleric_summary(&self) -> String {
        format!("己方牧师单体 {} 次，光环 {} 次惠及 {} 人次，共恢复 {:.0} 点　·　敌方牧师单体 {} 次，恢复 {:.0} 点",
            self.cleric_casts, self.cleric_pulses, self.pulse_recipients, self.life_restored,
            self.enemy_casts, self.enemy_restored)
    }

    //仅统计已经生效的用药，重伤患者恢复的意志和普通伤员恢复的生命分开记录。
    pub(crate) fn medicine_summary(&self) -> Option<String> {
        (self.medicines_used > 0).then(|| format!("草药师用药 {} 份　·　恢复 {:.1} 点生命、{:.1} 点意志",
            self.medicines_used, self.medicine_health, self.medicine_guts))
    }

    //导出与结算面板相同的统计结果。
    pub fn format_report_text(&self, gpu_name: &str) -> String {
        let snap = self.snapshot;
        let (fps_min, fps_max, fps_1p) = self.fps_min_max_low1();
        let (tps_min, tps_max) = self.tps_min_max();
        let medicine = self.medicine_summary().map_or_else(String::new, |line| format!("{line}\n"));
        if self.init.scenario == StressScenario::Battle500v500 {
            return format!(
                "=== 石炉 Rust Vulkan 500v500 军团大战压力测试报告 ===\n\
                 显卡设备: {gpu_name}\n\
                 地图规模: {0}x{0} 超平坦战场 | 初始兵力: {1} 守军 vs {2} 敌军\n\
                 守军编制: 骑士 {3} / 步兵 {4} / 弓箭手 {5} / 牧师 {6}\n\
                 建图耗时: {7:.1} ms | 首次网格上传: {8:.1} ms\n\
                 压测耗时: {9:.2} 秒 (共 {10} 帧 / {11} 模拟步)\n\
                 平均 FPS: {12:.1} (1% Low: {13:.1} | 最低: {14:.1} | 最高: {15:.1} | 平均帧时: {16:.2} ms)\n\
                 平均 TPS: {17:.1} (最低: {18:.1} | 最高: {19:.1} | 平均模拟耗时: {20:.2} ms / 峰值: {21:.2} ms)\n\
                 渲染负载: 平均 Draw Call {22:.0} | 平均同屏守军 {23:.0} / 敌军 {24:.0}\n\
                 守军未倒地 {25} | 倒地 {26} | 敌军剩余 {27}/{2} (歼灭 {28}) | 出招 {29} / 命中 {30} / 治疗 {31} / 防御、战吼和光环 {32}\n\
                 守军/敌军  {35}\n\
                 {33}\n{34}\n{medicine}",
                self.init.map_size_xz,
                self.init.citizens_spawned,
                self.init.hostiles_spawned,
                self.init.knights_spawned,
                self.init.footmen_spawned,
                self.init.archers_spawned,
                self.init.clerics_spawned,
                self.world_gen_ms,
                self.mesh_upload_ms,
                self.elapsed_secs,
                self.frame_count,
                self.total_sim_ticks,
                self.avg_fps(),
                fps_1p,
                fps_min,
                fps_max,
                self.avg_frame_ms(),
                self.avg_tps(),
                tps_min,
                tps_max,
                self.avg_sim_ms(),
                self.sim_ms_max,
                self.avg_draw_calls(),
                self.avg_visible_citizens(),
                self.avg_visible_hostiles(),
                snap.standing_citizens(),
                snap.incapacitated_citizens,
                snap.alive_hostiles,
                self.hostiles_defeated_events,
                self.combat_attacks,
                self.combat_hits,
                self.combat_heals,
                self.combat_defenses,
                self.cleric_summary(),
                self.status_summary(),
                snap.panic_summary(),
            );
        }
        format!(
            "=== 石炉 Rust Vulkan 500 人超平坦压力测试报告 ===\n\
             显卡设备: {gpu_name}\n\
             地图规模: {0}x{0} 超平坦草原 | 居民总数: {1} 人\n\
             建图耗时: {2:.1} ms | 首次网格上传: {3:.1} ms\n\
             压测耗时: {4:.2} 秒 (共 {5} 帧 / {6} 模拟步)\n\
             平均 FPS: {7:.1} (1% Low: {8:.1} | 最低: {9:.1} | 最高: {10:.1} | 平均帧时: {11:.2} ms)\n\
             平均 TPS: {12:.1} (最低: {13:.1} | 最高: {14:.1} | 平均模拟耗时: {15:.2} ms / 峰值: {16:.2} ms)\n\
             渲染负载: 平均 Draw Call {17:.0} | 平均同屏居民 {18:.0}\n\
             三线产出: 采集完成 {19} 处 | 翻耕 {20} 格 / 播种 {21} 格 / 收获 {22} 株 | 建筑砌筑 {23}/{24} 块 (竣工 {25}/{26} 座) | 入库搬运 {27} 件\n{medicine}",
            self.init.map_size_xz,
            snap.total_citizens,
            self.world_gen_ms,
            self.mesh_upload_ms,
            self.elapsed_secs,
            self.frame_count,
            self.total_sim_ticks,
            self.avg_fps(),
            fps_1p,
            fps_min,
            fps_max,
            self.avg_frame_ms(),
            self.avg_tps(),
            tps_min,
            tps_max,
            self.avg_sim_ms(),
            self.sim_ms_max,
            self.avg_draw_calls(),
            self.avg_visible_citizens(),
            self.harvest_completed_events,
            snap.farm_tilled_or_more,
            snap.farm_planted_or_mature,
            self.farm_harvested_events,
            snap.build_voxels_placed,
            snap.build_voxels_total,
            snap.buildings_completed,
            snap.buildings_total,
            self.items_delivered_events,
        )
    }
}

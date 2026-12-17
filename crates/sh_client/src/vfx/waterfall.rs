use std::collections::{HashMap, VecDeque};

use glam::{IVec3, Vec3};
use sh_sim::{GameWorld, hydrology::{WATERFALL_MIN_FLOW, WATER_TICK}};

use super::ParticleSystem;
mod landing;
mod particles;
use landing::probe_landing;

//原版 waterfall_renderer 按重力二十五计算水流从源头落到下方水面的时间。
const GRAVITY: f32 = 25.0;
//水文步长与固定步/帧插值抖动之和，用于跨连续水文步衔接喷流而不留缝隙。
const STEP: f64 = WATER_TICK as f64;
const HOLD: f64 = STEP + sh_sim::calendar::FIXED_TICK_DT as f64 + 0.02;
const VIEW_RADIUS_SQ: f32 = 170.0 * 170.0;

//已在空中下落的水段，按顶部流出窗口与水量排队，落地时刻随当前落差动态求值。
struct InFlightSpan {
    emit_start: f64,
    emit_end: f64,
    volume: f32,
    speed: f32,
}

//单次水文步的落水样本，低帧率同帧多步时保留先后顺序与水量变化。
#[derive(Clone, Copy)]
struct FlowSample {
    bottom: Vec3,
    drop: f32,
    volume: f32,
}

//源头下方实时探查到的落点水面或河床。
#[derive(Clone, Copy)]
struct Landing {
    bottom: Vec3,
    drop: f32,
    can_emit: bool,
}

//同一落水口的持续喷流，连续水文步只刷新落差、流量与续期，不重复创建。
struct WaterfallJet {
    bottom: Vec3,
    drop: f32,
    volume: f32,
    top_start: f64,
    top_until: f64,
    step_end: f64,
    last_event_sim_time: f32,
    fresh: bool,
    landing: Option<Landing>,
    emit_acc: [f32; 4],
    in_flight: VecDeque<InFlightSpan>,
}

impl WaterfallJet {
    //同一出水口只建立一次喷流，四层粒子各自保留本轮未发出的余量。
    fn new(first: FlowSample, start: f64, sim_time: f32, emit_acc: [f32; 4]) -> Self {
        Self {
            bottom: first.bottom,
            drop: first.drop,
            volume: first.volume,
            top_start: start,
            top_until: start,
            step_end: start,
            last_event_sim_time: sim_time,
            fresh: true,
            landing: None,
            emit_acc,
            in_flight: VecDeque::new(),
        }
    }

    //仅在连续且流量基本一致时合并在途水段，避免新流量覆盖尚未落地的旧水流。
    fn push_in_flight(&mut self, emit_start: f64, emit_end: f64, volume: f32, speed: f32) {
        if emit_end <= emit_start {
            return;
        }
        if let Some(last) = self.in_flight.back_mut()
            && emit_start <= last.emit_end + 1e-4
            && (last.volume - volume).abs() <= 1e-3
        {
            last.emit_end = last.emit_end.max(emit_end);
            return;
        }
        self.in_flight.push_back(InFlightSpan { emit_start, emit_end, volume, speed });
    }
}

//按模拟时钟驱动的全部瀑布喷流状态，暂停时不推进也不累计补发。
#[derive(Default)]
pub(super) struct Waterfalls {
    clock: f64,
    last_sim_time: Option<f32>,
    pending: HashMap<IVec3, Vec<FlowSample>>,
    jets: HashMap<IVec3, WaterfallJet>,
}

impl Waterfalls {
    //切换世界或时间回退时清空全部喷流与时钟状态。
    pub(super) fn clear(&mut self) {
        self.clock = 0.0;
        self.last_sim_time = None;
        self.pending.clear();
        self.jets.clear();
    }
}

//以源头体素格作为喷流键，下方水位缓慢涨落时仍复用同一喷流。
fn jet_key(bottom: Vec3, drop: f32) -> IVec3 {
    IVec3::new(
        (bottom.x + 1e-3).floor() as i32,
        (bottom.y + drop + 1e-3).floor() as i32,
        (bottom.z + 1e-3).floor() as i32,
    )
}

//按起点到水面的高度差计算自由落体时间。
fn flight_time(drop: f32) -> f32 { (2.0 * drop / GRAVITY).sqrt() }

//水量影响溅射速度。
fn flow_speed(volume: f32) -> f32 { (4.0 * volume).clamp(0.5, 4.0) }

//检查源头格已蓄水待落，或上方与侧向邻格仍有可溢入的水量。
fn source_has_supply(world: &GameWorld, key: IVec3) -> bool {
    if sh_sim::hydrology::get_mass(world, key) >= WATERFALL_MIN_FLOW
        || sh_sim::hydrology::get_mass(world, key + IVec3::Y) >= WATERFALL_MIN_FLOW
    {
        return true;
    }
    [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z]
        .into_iter()
        .any(|d| sh_sim::hydrology::get_mass(world, key + d) >= WATERFALL_MIN_FLOW * 2)
}

//源头或落点任意一端在视距内即生成该柱粒子。
fn visible_column(bottom: Vec3, drop: f32, camera_eye: Vec3) -> bool {
    let top = bottom + Vec3::Y * drop;
    bottom.distance_squared(camera_eye) <= VIEW_RADIUS_SQ
        || top.distance_squared(camera_eye) <= VIEW_RADIUS_SQ
}

impl ParticleSystem {
    //当前帧全部水文步按出水口和发生顺序入队，显示时钟尚未前进时留到下帧。
    pub(crate) fn emit_waterfall(&mut self, bottom: Vec3, drop: f32, mass: u8, camera_eye: Vec3) {
        if drop <= 0.01 || mass == 0 || !visible_column(bottom, drop, camera_eye) { return; }
        let key = jet_key(bottom, drop);
        let volume = f32::from(mass) / f32::from(sh_sim::hydrology::MAX_WATER_MASS);
        self.waterfalls.pending.entry(key).or_default().push(FlowSample { bottom, drop, volume });
    }

    //按当前落差飞行时间结算 [win0, win1] 内落地的水段并修剪已落地记录。
    #[allow(clippy::too_many_arguments)]
    fn emit_waterfall_bottom(
        &mut self,
        acc: &mut [f32; 4],
        in_flight: &mut VecDeque<InFlightSpan>,
        bottom: Vec3,
        drop: f32,
        win0: f64,
        win1: f64,
        t0: f64,
        dt: f32,
        visible: bool,
    ) {
        if win1 <= win0 {
            return;
        }
        let flight = flight_time(drop) as f64;
        if flight <= 0.0 {
            return;
        }
        let land_from = win0 - flight;
        let land_to = win1 - flight;
        for span in in_flight.iter_mut() {
            if span.emit_start >= land_to {
                break;
            }
            let e0 = span.emit_start.max(land_from);
            let e1 = span.emit_end.min(land_to);
            if e1 > e0 && visible {
                let bot0 = ((e0 + flight) - t0).clamp(0.0, dt as f64) as f32;
                let bot1 = ((e1 + flight) - t0).clamp(0.0, dt as f64) as f32;
                self.emit_waterfall_layer(&mut acc[2], 2, bottom, drop, bot0, bot1, dt, flight as f32, span.volume, span.speed);
                self.emit_waterfall_layer(&mut acc[3], 3, bottom, drop, bot0, bot1, dt, flight as f32, span.volume, span.speed);
            }
            if span.emit_start < land_to {
                span.emit_start = span.emit_start.max(land_to);
            }
        }
        while in_flight.front().is_some_and(|span| span.emit_end <= span.emit_start + 1e-6) {
            in_flight.pop_front();
        }
    }

    //保留每个水文步的流量和时序，用当前落差换算飞行时间。
    pub(super) fn advance_waterfalls(&mut self, dt: f32, world: &GameWorld, camera_eye: Vec3) {
        if self.waterfalls.last_sim_time.is_some_and(|prev| world.sim_time < prev) {
            self.waterfalls.clear();
            let wf = self.waterfall;
            self.particles.retain(|p| !wf.contains(&p.def_idx));
        }
        let changed = self.waterfalls.last_sim_time != Some(world.sim_time);
        self.waterfalls.last_sim_time = Some(world.sim_time);

        let t0 = self.waterfalls.clock;
        let t1 = t0 + f64::from(dt);
        self.waterfalls.clock = t1;

        let mut batches = std::mem::take(&mut self.waterfalls.pending);
        for (&key, samples) in &batches {
            if samples.is_empty() || self.waterfalls.jets.contains_key(&key) {
                continue;
            }
            let acc = std::array::from_fn(|_| self.rand_f32());
            self.waterfalls.jets.insert(key, WaterfallJet::new(samples[0], t0, world.sim_time, acc));
        }

        let mut jets = std::mem::take(&mut self.waterfalls.jets);
        if batches.is_empty() && jets.is_empty() {
            self.waterfalls.pending = batches;
            self.waterfalls.clock = 0.0;
            return;
        }
        jets.retain(|&key, jet| {
            let probed = if changed || jet.fresh {
                probe_landing(world, key)
            } else {
                jet.landing
            };
            jet.landing = probed;
            let samples = batches.get(&key).map_or(&[][..], Vec::as_slice);
            let mut acc = jet.emit_acc;

            if !samples.is_empty() {
                let n = samples.len();
                let step_span = n as f64 * STEP;
                let was_active = !jet.fresh && t0 < jet.top_until;
                jet.fresh = false;
                let (win_start, win_end) = if !was_active {
                    let start = (t1 - step_span.min(f64::from(dt))).max(t0);
                    jet.top_start = start;
                    jet.step_end = (start + step_span).max(t1);
                    jet.top_until = t1 + HOLD;
                    (start, t1)
                } else if f64::from(dt) > step_span + HOLD && (probed.is_none() || !source_has_supply(world, key)) {
                    let end = (t0 + step_span).min(t1);
                    jet.step_end = end;
                    jet.top_until = end;
                    (t0, end)
                } else {
                    jet.step_end = (t0 + step_span).max(t1);
                    jet.top_until = t1 + HOLD;
                    (t0, t1)
                };
                if probed.is_none() {
                    jet.top_until = jet.top_until.min(win_end);
                }
                jet.last_event_sim_time = world.sim_time;

                if win_start > t0 && !jet.in_flight.is_empty() {
                    let (b, d) = probed.map_or((jet.bottom, jet.drop), |land| (land.bottom, land.drop));
                    let visible = visible_column(b, d, camera_eye);
                    self.emit_waterfall_bottom(&mut acc, &mut jet.in_flight, b, d, t0, win_start, t0, dt, visible);
                }

                for (i, sample) in samples.iter().enumerate() {
                    let sub0 = win_start + (win_end - win_start) * (i as f64 / n as f64);
                    let sub1 = win_start + (win_end - win_start) * ((i + 1) as f64 / n as f64);
                    let (bottom, drop) = if i + 1 == n
                        && let Some(land) = probed
                    {
                        (land.bottom, land.drop)
                    } else {
                        (sample.bottom, sample.drop)
                    };
                    jet.bottom = bottom;
                    jet.drop = drop;
                    jet.volume = sample.volume;

                    let speed = flow_speed(sample.volume);
                    let flight = flight_time(drop);
                    let visible = visible_column(bottom, drop, camera_eye);
                    if sub1 > sub0 {
                        if visible {
                            let s0 = (sub0 - t0).clamp(0.0, f64::from(dt)) as f32;
                            let s1 = (sub1 - t0).clamp(0.0, f64::from(dt)) as f32;
                            self.emit_waterfall_layer(&mut acc[0], 0, bottom, drop, s0, s1, dt, flight, sample.volume, speed);
                            self.emit_waterfall_layer(&mut acc[1], 1, bottom, drop, s0, s1, dt, flight, sample.volume, speed);
                        }
                        jet.push_in_flight(sub0, sub1, sample.volume, speed);
                        self.emit_waterfall_bottom(&mut acc, &mut jet.in_flight, bottom, drop, sub0, sub1, t0, dt, visible);
                    }
                }

                if win_end < t1 && !jet.in_flight.is_empty() {
                    let visible = visible_column(jet.bottom, jet.drop, camera_eye);
                    self.emit_waterfall_bottom(&mut acc, &mut jet.in_flight, jet.bottom, jet.drop, win_end, t1, t0, dt, visible);
                }
            } else {
                jet.fresh = false;
                if let Some(land) = probed {
                    jet.bottom = land.bottom;
                    jet.drop = land.drop;
                    let sim_gap = world.sim_time - jet.last_event_sim_time;
                    if !land.can_emit {
                        jet.top_until = jet.top_until.min(jet.step_end);
                    } else if sim_gap >= 2.0 * sh_sim::calendar::FIXED_TICK_DT - 1e-4 {
                        //水平补水的水流每两水文步才落一次，蓄足水量时平滑续接，干涸则按实步收尾。
                        let refill_window = 2.0 * STEP as f32 + sh_sim::calendar::FIXED_TICK_DT + 0.02;
                        if sim_gap <= refill_window && sh_sim::hydrology::get_mass(world, key) >= WATERFALL_MIN_FLOW {
                            jet.top_until = jet.top_until.max(t1 + HOLD);
                        } else {
                            jet.top_until = jet.top_until.min(jet.step_end);
                        }
                    }
                } else {
                    jet.top_until = jet.top_until.min(t0);
                }

                let bottom = jet.bottom;
                let drop = jet.drop;
                let visible = visible_column(bottom, drop, camera_eye);
                let emit_start = t0.max(jet.top_start);
                let emit_end = t1.min(jet.top_until);
                if emit_end > emit_start {
                    let volume = jet.volume;
                    let speed = flow_speed(volume);
                    let flight = flight_time(drop);
                    if visible {
                        let s0 = (emit_start - t0).clamp(0.0, f64::from(dt)) as f32;
                        let s1 = (emit_end - t0).clamp(0.0, f64::from(dt)) as f32;
                        self.emit_waterfall_layer(&mut acc[0], 0, bottom, drop, s0, s1, dt, flight, volume, speed);
                        self.emit_waterfall_layer(&mut acc[1], 1, bottom, drop, s0, s1, dt, flight, volume, speed);
                    }
                    jet.push_in_flight(emit_start, emit_end, volume, speed);
                }
                self.emit_waterfall_bottom(&mut acc, &mut jet.in_flight, bottom, drop, t0, t1, t0, dt, visible);
            }

            jet.emit_acc = acc;
            t1 < jet.top_until || !jet.in_flight.is_empty()
        });

        batches.clear();
        self.waterfalls.pending = batches;
        self.waterfalls.jets = jets;
        if self.waterfalls.jets.is_empty() && self.waterfalls.pending.is_empty() {
            self.waterfalls.clock = 0.0;
        }
    }
}

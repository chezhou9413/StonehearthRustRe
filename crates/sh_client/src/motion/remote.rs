use std::collections::VecDeque;

use super::{AnimState, FastIdMap, GameWorld, Pose, RenderMotion, Vec3};
use sh_net::protocol::SNAPSHOT_SECS;

//只缓存显示采样，控制、地图和经营数据收到时就应用并确认。
#[derive(Default)]
struct Frame {
    at: f32,
    poses: FastIdMap<Pose>,
    flights: FastIdMap<Vec3>,
}

//播放钟独立于收包时刻。用双精度累加帧间隔，避免长局时每帧舍入累积。
#[derive(Default)]
pub(super) struct Playback {
    frames: VecDeque<Frame>,
    spare: Frame,
    clock: f64,
    age: f32,
    jitter: f32,
    overrun: f32,
    lead: f32,
}

impl Playback {
    //只对可连续行进的动作补步，坐卧、上下梯和攻击保持实际落点。
    fn striding(pose: &Pose) -> bool {
        matches!(pose.anim_state, AnimState::Walk | AnimState::CarryWalk | AnimState::Run
            | AnimState::PatrolWalk | AnimState::Swim | AnimState::Panic)
    }

    //显示时间落在左侧已取出的采样和队首之间。
    pub(super) fn end_time(&self) -> Option<f32> {
        self.frames.front().map(|f| f.at)
    }

    //在途弹药和射手使用同一对快照，避免用更晚的位置跨帧插值。
    pub(super) fn flight(&self, id: u32) -> Option<(Vec3, f32)> {
        let frame = self.frames.front()?;
        Some((*frame.flights.get(&id)?, frame.at))
    }

    //解困等立即换位的操作不能被队列中的旧位置拉回去。
    pub(super) fn snap(&mut self, id: u32) {
        for f in &mut self.frames { f.poses.remove(&id); }
    }

    //只沿已经观测到的水平步幅短暂续走，转身、高度、施法和命中不外推。
    fn predict(old: &Pose, mut pose: Pose, lead: f32) -> Pose {
        if old.anim_state == pose.anim_state && Self::striding(&pose) {
            let step = pose.pos - old.pos;
            if step.length_squared() < 4.0 && step.y.abs() < 0.25 {
                pose.pos += (step.with_y(0.0) * lead).clamp_length_max(1.0);
                pose.anim_time += (pose.anim_time - old.anim_time).clamp(0.0, 0.4) * lead;
            }
        }
        pose
    }

    //模型、声音和选中标记取同一个时间段。
    pub(super) fn sample(&self, id: u32, previous: &FastIdMap<Pose>, start: Option<f32>, fraction: f32) -> Option<Pose> {
        let frame = self.frames.front()?;
        let pose = *frame.poses.get(&id)?;
        let old = previous.get(&id)?;
        if self.lead > 0.0 { return Some(Self::predict(old, pose, self.lead)); }
        //一次快照可能跨过追击和出手。到起手时人已经站定，余下时间只播放攻击动作。
        let state = pose.anim_state;
        if Self::striding(old) && (state.is_melee_action() || state.is_bow_action()
            || matches!(state, AnimState::MonsterCast | AnimState::ClericCast)) {
            let span = frame.at - start?;
            let moving = span - pose.anim_time;
            let elapsed = span * fraction;
            if elapsed < moving {
                let mut step = *old;
                step.pos = pose.pos;
                step.yaw = pose.yaw;
                step.anim_time += moving;
                return Some(RenderMotion::blend(old, step, elapsed / moving, true));
            }
            let mut attack = pose;
            attack.anim_time = elapsed - moving;
            return Some(attack);
        }
        //长间隔的行走帧仍沿实际位移追赶，楼层突变和真正的传送单独处理。
        let catching_up = Self::striding(old) && Self::striding(&pose) && (old.pos.y - pose.pos.y).abs() <= 1.0
            && pose.anim_state == old.anim_state && pose.anim_time - old.anim_time >= 0.5;
        Some(RenderMotion::blend(old, pose, fraction, catching_up))
    }
}

impl RenderMotion {
    //取出播完的帧，复用其容器。补包时从画面实际走到的位置接续。
    fn shift_remote(&mut self) {
        let mut frame = self.remote.frames.pop_front().unwrap();
        if self.remote.lead > 0.0 {
            for (id, pose) in &mut frame.poses {
                if let Some(old) = self.previous.get(id) {
                    *pose = Playback::predict(old, *pose, self.remote.lead);
                }
            }
            self.remote.lead = 0.0;
            self.remote.overrun = 0.0;
        }
        self.previous_time = Some(frame.at);
        std::mem::swap(&mut self.previous, &mut frame.poses);
        std::mem::swap(&mut self.previous_flights, &mut frame.flights);
        self.remote.spare = frame;
    }

    //按模拟时间播放相邻快照，抖动时多留一点余量，成批到包时逐帧追赶。
    pub(crate) fn advance_remote(&mut self, world: &GameWorld, dt: f32) {
        let now = world.sim_time;
        let latest = self.remote.frames.back().map(|f| f.at).or(self.previous_time);
        if world.paused || latest.is_none_or(|at| now < at) {
            if self.previous_time != Some(now) || !self.remote.frames.is_empty() {
                self.remote = Playback::default();
                self.capture(world);
                self.remote.clock = f64::from(now);
            }
            self.fraction = 1.0;
            return;
        }
        let rate = world.time_scale;
        self.remote.age += dt;
        //连续到达的补包不能立即抹掉刚经历的断流，稳定后再逐渐缩短缓冲。
        self.remote.jitter = (self.remote.jitter - dt * 0.04).max(0.0);
        if latest != Some(now) {
            self.remote.jitter = self.remote.jitter.max((self.remote.age - SNAPSHOT_SECS).min(0.32));
            self.remote.age = 0.0;
            let mut frame = std::mem::take(&mut self.remote.spare);
            frame.at = now;
            Self::poses(world, &mut frame.poses, &mut frame.flights);
            self.remote.frames.push_back(frame);
            if let Some(time) = self.last_effect_time {
                self.launch_points.retain(|_, (_, at)| *at >= time);
            }
        }
        if self.remote.frames.is_empty() { return; }
        //正常时按房主倍速播放。余量偏小时放缓，长时间断流只补最近一段。
        let delay = 1.5 * SNAPSHOT_SECS + self.remote.jitter;
        let buffered = (now - self.remote.clock as f32) / rate;
        //缺帧时只按真正剩余的画面放慢，不能把等包时间当成积压而加速。
        let lag = buffered + self.remote.age.min(SNAPSHOT_SECS);
        let mut speed = 1.0 + ((lag - delay) * 2.5).clamp(-0.4, 0.45);
        if self.remote.age > SNAPSHOT_SECS {
            speed = speed.min((buffered / SNAPSHOT_SECS).clamp(0.4, 1.0));
        }
        let step = dt.min(0.05) * speed;
        self.remote.clock += f64::from(step * rate);
        if self.remote.clock >= f64::from(now) {
            self.remote.overrun += ((self.remote.clock - f64::from(now)) as f32 / rate).min(step);
            self.remote.clock = f64::from(now);
        }
        let time = self.remote.clock as f32;
        while self.remote.frames.len() > 1 && (self.remote.end_time().unwrap() <= time || self.remote.frames.len() > 8) {
            self.shift_remote();
        }
        let end = self.remote.end_time().unwrap();
        let mut start = self.previous_time.unwrap();
        if time < start.max(end - 0.65 * rate) {
            start = start.max(end - 0.65 * rate);
            self.previous_time = Some(start);
            self.remote.clock = f64::from(start);
        }
        let span = end - start;
        self.fraction = ((self.remote.clock as f32 - start) / span).clamp(0.0, 1.0);
        if self.remote.overrun > 0.0 && self.fraction >= 1.0 {
            //短时断流沿最近步幅减速续走，最多外推一格。
            let t = self.remote.overrun.min(0.35);
            self.remote.lead = (rate * t * (1.0 - t / 0.7) / span).min(2.0);
        }
    }
}

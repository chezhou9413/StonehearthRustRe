use sh_assets::i18n::{self as lang, ExpectText as _};
use super::{Pose, RenderMotion};
use crate::model_cache::flight::rotation;
use glam::{Quat, Vec3};
use sh_sim::calendar::FIXED_TICK_DT;
use sh_sim::{CombatEffect, GameWorld, ProjectileKind, SimEvent};

//同一显示帧的模型、光球与拖尾都读取这份姿态。末段结束后只发射剩余粒子。
pub(crate) struct FlightPose {
    pub id: u32,
    pub kind: ProjectileKind,
    pub contact: bool,
    pub start: Option<Vec3>,
    pub pos: Vec3,
    pub rotation: Quat,
    pub age: f32,
    pub ended_ago: Option<f32>,
    //快照和接触事件自带末段起点，补齐本帧最后一段。
    pub turn: Option<(Vec3, f32)>,
}

//模拟已经移除实体时，保留最后一个可见采样点到接触点的短线段。
pub(super) struct Ending {
    id: u32,
    kind: ProjectileKind,
    contact: bool,
    start: Vec3,
    from: Vec3,
    last: Vec3,
    pos: Vec3,
    launched_at: f32,
    last_at: f32,
    begin: f32,
    end: f32,
}

impl FlightPose {
    //按显示时间选中实际飞行段，模型和挂点都使用这一段的朝向。
    fn sample(&mut self, first: (Vec3, f32), turns: &[(Vec3, f32)], last: (Vec3, f32), end: f32, time: f32, elapsed: f32) {
        let (mut from, mut begin) = first;
        let mut until = end;
        for &(via, turn_at) in turns.iter().chain(std::iter::once(&last)) {
            if turn_at <= begin || turn_at >= end { continue; }
            if time <= turn_at {
                self.pos = via;
                until = turn_at;
                break;
            }
            from = via;
            begin = turn_at;
        }
        //低帧率时上一显示帧可能还在更早的模拟步，挂点从本段起点改变方向。
        if time - elapsed < begin && time.min(end) > begin {
            self.turn = Some((from, time.min(end) - begin));
        }
        if self.pos != from { self.rotation = rotation(self.pos - from); }
        if time < until && begin < until {
            self.pos = from.lerp(self.pos, ((time - begin) / (until - begin)).max(0.0));
        }
    }
}

impl RenderMotion {
    //同一批快照可能覆盖出手、转弯和命中，按各自的模拟时间配对。
    pub(crate) fn record_flight(&mut self, event: SimEvent) {
        match event {
            SimEvent::FlightStart { id, pos, at } => {
                self.launch_points.insert(id, (pos, at));
            }
            SimEvent::FlightTurn { id, pos, at } => {
                self.flight_turns.entry(id).or_default().push((pos, at));
            }
            SimEvent::FlightEnd { id, kind, contact, launched_at, from, from_at, pos, at } => {
                let (start, old, begin) = self.flight_origin(id, from, from_at);
                self.endings.push(Ending {
                    id, kind, contact, start, from: old, last: from, pos, launched_at, last_at: from_at, begin, end: at,
                });
            }
            SimEvent::FlightImpact { at, effect } => self.impacts.push((at, effect)),
            _ => unreachable!("{}", lang::tr("client.motion.only_flight_reception")),
        }
    }

    //发射器仅取本帧经过的折点，时间换算成距本帧飞行终点的秒数。
    pub(crate) fn trail_turns(&self, pose: &FlightPose, span: f32) -> impl Iterator<Item = (Vec3, f32)> + '_ {
        let end = self.last_effect_time.expect_text("client.motion.sampled_show_time") - pose.ended_ago.unwrap_or(0.0);
        let last = pose.turn;
        self.flight_turns.get(&pose.id).into_iter().flatten()
            .map(move |&(pos, at)| (pos, end - at))
            .filter(move |&(_, left)| left < span && left > last.map_or(0.0, |(_, t)| t))
            .chain(last)
    }

    //多步推进时模型从最近一次模拟采样插值，拖尾仍可从本帧的出手点补齐。
    fn flight_origin(&self, id: u32, fallback: Vec3, now: f32) -> (Vec3, Vec3, f32) {
        let old = self.previous_flights.get(&id).copied();
        let previous = self.previous_time.unwrap_or(now);
        if let Some(&(start, at)) = self.launch_points.get(&id) {
            if let Some(pos) = old && previous > at { return (start, pos, previous); }
            return (start, start, at);
        }
        if let Some(from) = old { return (from, from, previous); }
        (fallback, fallback, now)
    }

    //出手前不显示模型。到达帧只把实际飞过的时间交给发射器，暂停不消耗末段。
    pub(crate) fn sample_flights(&mut self, world: &GameWorld, time: f32, elapsed: f32) {
        self.sample_burning(world, time);
        self.flights.clear();
        //同一次快照可能渲染多帧，跨过旧快照和上次显示时间后才丢弃折点。
        let cutoff = self.previous_time.unwrap_or(time).min(time - elapsed);
        self.flight_turns.retain(|id, points| {
            points.retain(|&(_, at)| at > cutoff);
            !points.is_empty() || self.previous_flights.contains_key(id)
        });
        for item in &world.projectiles {
            let (pos, end) = self.remote.flight(item.id).unwrap_or((Vec3::from_array(item.pos), world.sim_time));
            let vel = Vec3::from_array(item.vel);
            let (start, from, begin) = self.flight_origin(item.id, pos, end);
            if time < item.launched_at || time < begin { continue; }
            let mut pose = FlightPose {
                id: item.id, kind: item.kind, contact: false, start: world.terrain_visible(start).then_some(start),
                pos, rotation: Quat::IDENTITY,
                age: time - item.launched_at, ended_ago: None, turn: None,
            };
            //在途实体的速度取自最近一次定步推进，可以还原这一步的起点。
            let last = if end == world.sim_time && end - begin > FIXED_TICK_DT * 1.5 {
                (pos - vel * FIXED_TICK_DT, end - FIXED_TICK_DT)
            } else { (from, begin) };
            let turns = self.flight_turns.get(&item.id).map_or(&[][..], Vec::as_slice);
            pose.sample((from, begin), turns, last, end, time, elapsed);
            if pos == from && begin == end { pose.rotation = rotation(vel); }
            if world.terrain_visible(pose.pos) { self.flights.push(pose); }
        }
        self.endings.retain(|e| {
            if time < e.begin && time < e.end { return true; }
            let arrived = time >= e.end;
            let mut pose = FlightPose {
                id: e.id, kind: e.kind, contact: arrived && e.contact,
                start: world.terrain_visible(e.start).then_some(e.start), pos: e.pos,
                rotation: Quat::IDENTITY, age: time.min(e.end) - e.launched_at,
                ended_ago: arrived.then_some(time - e.end), turn: None,
            };
            let turns = self.flight_turns.get(&e.id).map_or(&[][..], Vec::as_slice);
            //收到命中时画面可能还在播放前几段飞行，依次经过这些采样点。
            let first = self.previous_flights.get(&e.id).copied().zip(self.previous_time)
                .filter(|&(_, at)| at > e.begin && at < e.end).unwrap_or((e.from, e.begin));
            if let Some((pos, at)) = self.remote.flight(e.id) && at < e.end {
                pose.pos = pos;
                pose.sample(first, turns, first, at, time, elapsed);
            } else {
                pose.sample(first, turns, (e.last, e.last_at), e.end, time, elapsed);
            }
            if world.terrain_visible(pose.pos) { self.flights.push(pose); }
            !arrived || elapsed <= 0.0
        });
    }

    //火光和声音共用插值姿态，飞行末段仍在场的目标保留原有燃烧轨道。
    fn sample_burning(&mut self, world: &GameWorld, time: f32) {
        self.burning_hostiles.clear();
        self.burning_wildlife.clear();
        self.hostiles.clear();
        for (index, m) in world.hostiles.iter().enumerate() {
            if m.hp <= 0.0 || !world.hostile_in_view(m) { continue; }
            self.hostiles.insert(m.id, index);
            if let Some(age) = m.buffs.burn_age(time) {
                let pose = self.sample(m.id, Pose::hostile(m));
                self.burning_hostiles.push((m.id, pose.pos, age));
            }
        }
        for (m, at) in &world.flight_removals.hostiles {
            if world.hostile_in_view(m) && let Some(age) = m.buffs.burn_age(time)
                && let Some(pose) = self.sample_before_impact(m.id, Pose::hostile(m), *at, time)
            {
                self.burning_hostiles.push((m.id, pose.pos, age));
            }
        }
        for w in &world.wild_critters {
            if let Some(age) = w.burn_age(time) && world.wildlife_in_view(w) {
                let pose = self.sample(w.id, Pose::moving(w.pos, w.yaw, w.anim_time, w.moving));
                self.burning_wildlife.push((w.id, pose.pos, age));
            }
        }
        for (w, at) in &world.flight_removals.wildlife {
            if let Some(age) = w.burn_age(time) && world.wildlife_in_view(w)
                && let Some(pose) = self.sample_before_impact(w.id, Pose::moving(w.pos, w.yaw, w.anim_time, w.moving), *at, time)
            {
                self.burning_wildlife.push((w.id, pose.pos, age));
            }
        }
    }

    //联机批次内的各次接触可处于不同的显示帧，抵达后只播一次。
    pub(crate) fn present_impacts(&mut self, time: f32, mut play: impl FnMut(f32, CombatEffect)) {
        self.impacts.retain(|&(at, effect)| {
            if time < at { return true; }
            play(at, effect);
            false
        });
    }
}

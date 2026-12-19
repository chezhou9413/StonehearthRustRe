use crate::model_cache::flight::rotation as flight_rotation;
use crate::motion::{FlightPose, RenderMotion};
use crate::vfx::ParticleSystem;
use glam::{Quat, Vec3};
use std::collections::hash_map::Entry;
use std::ops::Range;

//同帧的所有飞行轨道共用一块连续缓冲，按粒子出生时刻取所在直线段。
pub(in crate::vfx) struct Segment {
    from: Vec3,
    to: Vec3,
    rotation: Quat,
    begin: f32,
    end: f32,
}

//同一个飞行实体的烟雾、火光和闪电只采样一次姿态。
pub(in crate::vfx) struct Anchor {
    pos: Vec3,
    rotation: Quat,
    span: f32,
    segments: Range<usize>,
    delay: f32,
    seen: bool,
}

//轨道保留自身的相对挂点与朝向，飞行物在折点两侧分别换算挂点。
pub(in crate::vfx) struct Link {
    id: u32,
    offset: Vec3,
    rotation: Quat,
    pub(in crate::vfx) delay: f32,
    pub(in crate::vfx) span: f32,
    segments: Range<usize>,
}

impl Link {
    //低帧率和倍速下同一帧的多颗粒子沿实际经过的线段发射。
    pub(in crate::vfx) fn sample(&self, segments: &[Segment], time: f32) -> (Vec3, Quat) {
        let path = &segments[self.segments.clone()];
        let age = (time - self.delay).clamp(0.0, self.span);
        let index = path.partition_point(|s| s.end <= age).min(path.len() - 1);
        let s = &path[index];
        let pos = s.from.lerp(s.to, (age - s.begin) / (s.end - s.begin));
        (pos + s.rotation * self.offset, s.rotation * self.rotation)
    }
}

impl ParticleSystem {
    //保持每条轨道的发射时钟，已有粒子不随模型平移。
    fn sync_flight(&mut self, motion: &RenderMotion, pose: &FlightPose, dt: f32) {
        let FlightPose { id, kind, start: from, pos, rotation, age, ended_ago, .. } = *pose;
        let entry = self.flights.entry(id);
        //从迷雾飞入时从第一处可见位置开始拖尾，不补画出手点和雾内轨迹。
        let (start, known) = match &entry {
            Entry::Occupied(slot) => (slot.get().pos, true),
            Entry::Vacant(_) => (from.unwrap_or(pos), from.is_some()),
        };
        //只取显示帧与实际飞行时段的交集，转弯后的直线距离不能反推发射时间。
        let end = (dt - ended_ago.unwrap_or(0.0)).max(0.0);
        let span = if known { end.min(age) } else { 0.0 };
        let first = self.flight_segments.len();
        let (mut point, mut begin) = (start, 0.0);
        for (via, left) in motion.trail_turns(pose, span) {
            let at = span - left;
            if at <= begin || at >= span || via == point { continue; }
            self.flight_segments.push(Segment {
                from: point, to: via, rotation: flight_rotation(via - point), begin, end: at,
            });
            (point, begin) = (via, at);
        }
        //目标消失时最后一次模拟可能没有位移，用这一帧实际经过的末段定向，避免拖尾突然转回世界正轴。
        let rotation = if ended_ago.is_some() && pos != point { flight_rotation(pos - point) } else { rotation };
        if span > begin {
            self.flight_segments.push(Segment { from: point, to: pos, rotation, begin, end: span });
        }
        let segments = first..self.flight_segments.len();
        let anchor = Anchor { pos, rotation, span, segments, delay: end - span, seen: true };
        match entry {
            Entry::Occupied(mut slot) => { slot.insert(anchor); }
            Entry::Vacant(slot) => {
                slot.insert(anchor);
                let rotation = self.flight_segments.get(first).map_or(rotation, |s| s.rotation);
                //枪口焰只在离膛时产生一次，即使弹丸在一个显示帧内已经抵达。
                if known && age <= span + 1e-4 && let Some((muzzle, _)) = self.effects.weapon_effects.get(&kind) {
                    muzzle.attach(&mut self.active_emitters, start, 0.0, false);
                }
                for track in &self.effects.flights[&kind].emitters {
                    let origin = start + rotation * track.offset;
                    if let Some(mut em) = track.resume(origin, rotation, age - span, &self.defs) {
                        em.flight = Some(Link {
                            id, offset: track.offset, rotation: track.rotation,
                            delay: 0.0, span: 0.0, segments: 0..0,
                        });
                        self.active_emitters.push(em);
                    }
                }
            }
        }
    }

    //末帧与飞行中的实体一起推进一次，下一帧再移除发射器。
    pub(in crate::vfx) fn follow_flights(&mut self, motion: &RenderMotion, dt: f32) {
        self.flight_segments.clear();
        for p in &motion.flights {
            if let Some((_, impact)) = self.effects.weapon_effects.get(&p.kind) {
                if dt > 0.0 && p.contact {
                    impact.attach(&mut self.active_emitters, p.pos, 0.0, false);
                }
            } else if self.effects.flights[&p.kind].emitters.is_empty() { continue; }
            self.sync_flight(motion, p, dt);
        }
        if self.flights.is_empty() { return; }
        //离开画面的飞行实体不再发射，已生成的粒子继续独立衰减。
        self.flights.retain(|_, entry| std::mem::take(&mut entry.seen));
        self.active_emitters.retain_mut(|em| {
            let Some(link) = &mut em.flight else { return true };
            let Some(anchor) = self.flights.get(&link.id) else { return false };
            link.span = anchor.span;
            link.delay = anchor.delay;
            link.segments = anchor.segments.clone();
            em.origin = anchor.pos + anchor.rotation * link.offset;
            em.rotation = anchor.rotation * link.rotation;
            true
        });
    }
}

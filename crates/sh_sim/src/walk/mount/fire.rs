use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use sh_assets::{biomes::FireballSpec, native::abi};
use crate::{CombatEffect, GameWorld, MonsterKind, SimEvent, VoxelRayHit, VoxelWorld, buffs::BuffKind};
use super::MountPose;

//喷口、扇面和中心线同时供战斗、瞄准和渲染使用。
#[derive(Clone, Copy)]
pub struct Flame {
    pub origin: Vec3,
    pub dir: Vec3,
    pub length: f32,
    pub range: f32,
    pub radius: f32,
    pub right: Vec3,
}

//火球由房主逐步推进，骑手离鞍后仍会飞到命中点。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Fireball {
    pub pos: Vec3,
    pub dir: Vec3,
    owner: u8,
    remaining: f32,
}

impl Flame {
    //从嘴尖张开，扇面随龙身倾斜。
    pub fn width(self, distance: f32) -> f32 {
        0.25 + (self.radius - 0.25) * distance / self.range
    }

    //各束独立截断，墙角可以挡住半边火焰。
    pub fn streams(self, terrain: &VoxelWorld) -> impl Iterator<Item = (Vec3, f32, Option<VoxelRayHit>)> {
        (-6..=6).map(move |i| {
            let end = self.dir * self.range + self.right * (self.radius * i as f32 / 6.0);
            let reach = end.length();
            let dir = end / reach;
            let hit = obstruction(terrain, self.origin, dir, reach);
            (dir, hit.map_or(reach, |h| h.distance), hit)
        })
    }

    //扇面横向宽、纵向窄，每个目标还要单独检查墙体和水面。
    fn reaches(self, terrain: &VoxelWorld, target: Vec3) -> bool {
        let offset = target - self.origin;
        let depth = offset.dot(self.dir);
        if !(0.0..=self.range).contains(&depth) { return false; }
        let width = self.width(depth);
        let x = offset.dot(self.right) / (width + 0.5);
        let y = offset.dot(self.dir.cross(self.right)) / (width * 0.34 + 0.6);
        x*x + y*y <= 1.0 && obstruction(terrain, self.origin, offset, offset.length()).is_none()
    }
}

//从龙胸到嘴尖也要检测，防止贴墙伸头穿过建筑。
fn obstruction(t: &VoxelWorld, from: Vec3, dir: Vec3, distance: f32) -> Option<VoxelRayHit> {
    VoxelWorld::trace_cells(from, dir, distance, |p| {
        t.is_blocked(p.x, p.y, p.z) || t.get(p.x, p.y, p.z).is_water()
            || t.window_at(p).is_some() || t.door_cells.contains_key(&p)
    })
}

impl MountPose {
    //颈部可在飞行俯仰的基础上独立抬头或压低。
    pub const AIM_LIMIT: f32 = 0.52;

    //俯冲时只补偿头部相对龙身的转角。
    pub fn aim_pitch(self, pitch: f32) -> f32 {
        (pitch - self.pitch).clamp(-Self::AIM_LIMIT, Self::AIM_LIMIT)
    }

    //只有持续喷火才绘制火线和播放循环声。
    pub fn flame(self, world: &GameWorld) -> Option<Flame> {
        if self.fireball { return None; }
        self.aim_ray(world)
    }

    //头部绕骨架枢轴转动，准星和两种攻击都从实际嘴尖出发。
    pub fn aim_ray(self, world: &GameWorld) -> Option<Flame> {
        let pitch = self.breath_pitch?;
        if !self.fire_drake || !self.ridden { return None; }
        let spec = world.mount_spec()?;
        let drake = spec.fire_drake.as_ref()?;
        let head = Vec3::from_array(drake.head);
        let aim = Quat::from_rotation_x(-pitch);
        let muzzle = head + aim * (Vec3::from_array(drake.mouth) - head);
        let rotation = self.rotation();
        let reach = rotation * (muzzle * spec.scale - Vec3::Y * 1.8);
        let origin = self.center() + reach;
        let dir = rotation * (aim * Vec3::NEG_Z);
        if obstruction(&world.terrain, self.center(), reach, reach.length()).is_some() { return None; }
        let range = if self.fireball { drake.fireball.range } else { drake.range };
        let length = obstruction(&world.terrain, origin, dir, range).map_or(range, |hit| hit.distance);
        Some(Flame { origin, dir, length, range, radius: drake.radius, right: rotation * Vec3::X })
    }
}

impl GameWorld {
    //两种攻击共用敌我、停战和剧情保护规则。
    fn drake_target(&self, j: usize) -> Option<Vec3> {
        let m = &self.hostiles[j];
        (m.hp > 0.0 && m.kind != MonsterKind::TitanGary && !self.hostile_at_truce(m) && self.hostile_in_view(m))
            .then(|| Vec3::from_array(m.pos) + Vec3::Y)
    }

    //火焰沿用燃烧状态的持续伤害、模型附焰和熄灭时间。重复命中只续期。
    fn scorch(&mut self, j: usize, power: f32) {
        let damage = self.damage_after_armor(power, self.hostiles[j].armor, Some(0.0));
        if self.monster_hit(j, 0, abi::HIT_SKILL, damage) <= 0.0 { return; }
        let m = &mut self.hostiles[j];
        if !m.buffs.has(BuffKind::FireArrowDot) {
            self.events.push(SimEvent::Combat(CombatEffect::FireHit { pos: Vec3::from_array(m.pos) }));
        }
        if m.hp > 0.0 {
            let rules = &self.resources.vanilla.as_ref().unwrap().constants.archery.arrows;
            m.buffs.apply_arrow(BuffKind::FireArrowDot, 0, self.sim_time, rules);
        }
    }

    //先计算整片扇面的遮挡，再统一破坏命中格，避免同一轮火焰连续穿墙。
    fn breathe(&mut self, owner: u8, flame: Flame, power: f32) {
        for j in 0..self.hostiles.len() {
            if let Some(p) = self.drake_target(j) && flame.reaches(&self.terrain, p) {
                self.scorch(j, power);
            }
        }
        let mut hits = Vec::new();
        for (dir, distance, hit) in flame.streams(&self.terrain) {
            let Some(h) = hit else { continue };
            let p = h.cell;
            if !self.terrain.fixture_support_at(p) || hits.iter().any(|&(c, _, _)| c == p) { continue; }
            hits.push((p, flame.origin + dir * distance, h.normal.as_vec3()));
        }
        if hits.is_empty() { return; }
        let broken = self.break_drake_blocks(owner, hits.iter().map(|&(p, _, _)| p));
        for (p, pos, normal) in hits {
            self.events.push(SimEvent::DrakeImpact { pos, normal, radius: 0.0, shattered: broken.contains(&p) });
        }
    }

    //扫过本步完整线段，选择墙面之前最先接触的敌人，水面会熄灭火球。
    fn advance_fireball(&mut self, ball: &mut Fireball, spec: FireballSpec) -> bool {
        let step = (spec.speed * crate::calendar::FIXED_TICK_DT).min(ball.remaining);
        let mut hit = obstruction(&self.terrain, ball.pos, ball.dir, step);
        let mut distance = hit.map_or(step, |h| h.distance);
        let mut contact = false;
        for j in 0..self.hostiles.len() {
            let Some(target) = self.drake_target(j) else { continue };
            let delta = target - ball.pos;
            let along = delta.dot(ball.dir);
            let d2 = (delta - ball.dir * along).length_squared();
            if d2 > 1.0 { continue; }
            let half = (1.0 - d2).sqrt();
            if along + half < 0.0 || along - half >= distance { continue; }
            distance = (along - half).max(0.0);
            contact = true;
            hit = None;
        }
        ball.pos += ball.dir * distance;
        ball.remaining -= distance;
        if hit.is_none() && !contact && ball.remaining > 0.0 { return true; }
        if let Some(h) = hit {
            let p = h.cell;
            if !self.terrain.in_bounds(p.x, p.y, p.z) || self.terrain.get(p.x, p.y, p.z).is_water() { return false; }
        }
        let normal = hit.map_or(-ball.dir, |h| h.normal.as_vec3());
        let pos = ball.pos + normal * 0.02;
        for j in 0..self.hostiles.len() {
            let Some(p) = self.drake_target(j) else { continue };
            let delta = p - pos;
            if delta.length_squared() <= spec.radius.powi(2)
                && obstruction(&self.terrain, pos, delta, delta.length()).is_none() {
                self.scorch(j, spec.power);
            }
        }
        let shattered = self.blast_drake_blocks(ball.owner, pos, spec.crater);
        self.events.push(SimEvent::DrakeImpact { pos, normal, radius: spec.radius, shattered });
        false
    }

    //模拟时钟决定发射间隔和推进距离，输入包数量与画面帧率不改变伤害。
    pub(crate) fn step_mount_fire(&mut self) {
        if self.walkers.is_empty() && self.fireballs.is_empty() { return; }
        let Some(drake) = self.mount_spec().and_then(|s| s.fire_drake.as_ref()) else { return };
        let (power, interval, spec) = (drake.power, drake.interval_ticks, drake.fireball);
        let mut shots = std::mem::take(&mut self.fireballs);
        shots.retain_mut(|b| self.advance_fireball(b, spec));
        self.fireballs = shots;
        for i in 0..self.players.len() {
            let player = &self.players[i];
            if !player.online || !player.is_camp_placed { continue; }
            let owner = player.player_id;
            let Some(m) = self.walkers.get(&owner).and_then(|w| w.mount) else { continue };
            if m.fireball {
                if self.drake_ready.get(&owner).is_some_and(|&t| t > self.tick_count) { continue; }
                if let Some(f) = m.aim_ray(self) {
                    self.fireballs.push(Fireball { pos: f.origin, dir: f.dir, owner, remaining: spec.range });
                    self.drake_ready.insert(owner, self.tick_count + u64::from(spec.cooldown_ticks));
                }
            } else if self.tick_count.is_multiple_of(u64::from(interval)) && let Some(f) = m.flame(self) {
                self.breathe(owner, f, power);
            }
        }
    }
}

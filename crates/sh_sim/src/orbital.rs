use crate::{GameWorld, VoxelWorld, calendar::FIXED_TICK_DT as DT};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use sh_assets::orbital::{Kind, Rules, Strike};

mod damage;

//空爆高度同时决定散片的飞行终点和地面伤害截面。
pub const BURST_HEIGHT: f32 = 8.0;

//世界时钟统一驱动投球、舰炮、区域效果和冷却。
pub fn ticks(seconds: f32) -> u64 {
    (seconds / DT).round() as u64
}

//舰底中心朝向战区，按连接编号错开方位，不跟随观察者移动。
pub fn ship(world: &GameWorld, rules: &Rules, owner: u8) -> (Vec3, Quat) {
    let angle = owner as f32 * 2.399963 + 0.68;
    let camp = world.player_camp(owner);
    let origin = Vec3::new(camp.x, rules.height, camp.z);
    let rot = Quat::from_rotation_y(angle);
    (origin + rot * Vec3::X * (rules.height * 0.34), rot)
}

//每名玩家各自记录已经投出的战备，下线不会清空冷却。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Cooldown {
    owner: u8,
    kind: Kind,
    until: u64,
}

//落地前同步物理姿态，落地后保留原始方向以推进徐进弹幕。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Call {
    pub owner: u8,
    pub kind: Kind,
    pub start: u64,
    pub origin: Vec3,
    pub pos: Vec3,
    pub vel: Vec3,
    pub bounce: u64,
    pub land: u64,
    pub first: u64,
    pub fired: u16,
    forward: Vec3,
}

//保留短暂的命中历史，慢帧和客机可按实际命中时刻重建烟尘。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Shot {
    pub owner: u8,
    pub kind: Kind,
    pub muzzle: Vec3,
    pub target: Vec3,
    aim: Vec3,
    pub pos: Vec3,
    pub fire: u64,
    pub hit: u64,
    pub end: u64,
    pub number: u16,
}

impl Shot {
    //保留的命中记录与尾烟寿命一致，连射炮不会积压长尾粒子。
    pub fn aftermath(&self) -> f32 {
        match self.kind {
            Kind::Gatling => 1.5,
            Kind::Heavy | Kind::Precision | Kind::Walking => 9.0,
            Kind::Light | Kind::Rail | Kind::Airburst => 6.5,
            _ => 5.5,
        }
    }
}

//权威模拟、存档及联网快照共享同一份状态。
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct State {
    pub calls: Vec<Call>,
    pub shots: Vec<Shot>,
    cooldowns: Vec<Cooldown>,
}

impl State {
    //无战备活动时省去存档和网络字段。
    pub fn is_empty(&self) -> bool {
        self.calls.is_empty() && self.shots.is_empty() && self.cooldowns.is_empty()
    }

    //只有彻底移除城镇才释放编号对应的冷却。
    pub(crate) fn remove_player(&mut self, owner: u8) {
        self.cooldowns.retain(|c| c.owner != owner);
        self.calls.retain(|c| c.owner != owner);
    }

    //返回尚需等待的模拟刻。
    pub fn remaining(&self, owner: u8, kind: Kind, tick: u64) -> u64 {
        self.cooldowns.iter().find(|c| c.owner == owner && c.kind == kind)
            .map_or(0, |c| c.until.saturating_sub(tick))
    }
}

//战备球和炮弹都能撞上建筑、树冠和水面，允许舰炮从地图上方射入。
fn solid(t: &VoxelWorld, p: glam::IVec3) -> bool {
    t.in_bounds(p.x, p.y, p.z) && (t.is_blocked(p.x, p.y, p.z) || t.get(p.x, p.y, p.z).is_water()
        || t.window_at(p).is_some() || t.door_cells.contains_key(&p))
}

//按当前地形从舰腹向目标延长射线，屋顶可以截住原本瞄准室内的炮火。
fn contact(t: &VoxelWorld, muzzle: Vec3, aim: Vec3) -> Vec3 {
    let dir = (aim - muzzle).normalize();
    let start = muzzle + dir * ((t.size_y() as f32 - muzzle.y) / dir.y).max(0.0);
    VoxelWorld::trace_cells(start, dir, (start.y + 1.0) / -dir.y, |p| solid(t, p))
        .map_or(aim, |h| start + dir * (h.distance - 0.09))
}

impl Call {
    //按连续射线碰撞后衰减切向速度，只有低速接触地面才展开。
    fn fly(&mut self, t: &VoxelWorld, now: u64) -> bool {
        self.vel.y -= 22.0 * DT;
        let dir = self.vel.normalize_or_zero();
        if let Some(h) = VoxelWorld::trace_cells(self.pos, dir, self.vel.length() * DT + 0.13, |p| solid(t, p)) {
            let n = h.normal.as_vec3();
            self.pos += dir * (h.distance - 0.13).max(0.0) + n * 0.016;
            self.vel = self.vel * 0.54 - n * self.vel.dot(n) * 0.79;
            self.bounce = now;
            if n.y > 0.0 && self.vel.length() < 3.2 { return true; }
        } else {
            self.pos += self.vel * DT;
        }
        false
    }

    //相同时间和编号产生同一组散布，不消耗世界的随机序列。
    fn fire(&self, world: &GameWorld, rules: &Rules, d: &Strike, now: u64, hit: u64) -> Shot {
        let (base, rot) = ship(world, rules, self.owner);
        let muzzle = base + rot * Vec3::new(0.0, 0.004, -0.015) * rules.length;
        let n = self.fired as f32;
        //首发直击信标。方位按黄金角旋转，半径用独立序列均匀覆盖圆盘。
        let angle = n * 2.399963 + (self.start % 193) as f32 + self.owner as f32 * 1.87;
        let distance = d.spread * (n * (std::f32::consts::SQRT_2 - 1.0)).fract().sqrt();
        let offset = Vec3::new(angle.cos(), 0.0, angle.sin()) * distance;
        let mut target = self.pos;
        match self.kind {
            Kind::Laser | Kind::Rail => (),
            Kind::Walking => target += self.forward * (n / 3.0).floor() * 6.5 + offset,
            _ => target += offset,
        }
        target.x = target.x.clamp(0.5, world.terrain.size_x() as f32 - 0.5);
        target.z = target.z.clamp(0.5, world.terrain.size_z() as f32 - 0.5);
        let mut pos = contact(&world.terrain, muzzle, target);
        if matches!(self.kind, Kind::Airburst | Kind::Confetti) { pos.y += BURST_HEIGHT; }
        Shot { owner: self.owner, kind: self.kind, number: self.fired, muzzle, pos, target, aim: target, fire: now,
            hit, end: hit + ticks(d.duration) }
    }
}

impl GameWorld {
    //只接受本人漫步视点附近的投球，不接受客机提交落点、威力或冷却。
    pub(crate) fn throw_orbital(&mut self, owner: u8, kind: Kind, origin: Vec3, dir: Vec3) {
        let Some(rules) = &self.resources.orbit else { return };
        let Some(d) = rules.strikes.get(&kind) else { return };
        let Some(walk) = self.walkers.get(&owner) else { return };
        let eye = Vec3::from_array(walk.feet) + Vec3::Y * crate::walk::EYE;
        let start = self.tick_count;
        if self.paused || !origin.is_finite() || origin.distance_squared(eye) > 25.0
            || !(0.98..=1.02).contains(&dir.length_squared()) || self.orbit.remaining(owner, kind, start) > 0
            || solid(&self.terrain, origin.floor().as_ivec3()) { return; }
        self.orbit.cooldowns.push(Cooldown { owner, kind, until: start + ticks(d.cooldown) });
        self.orbit.calls.push(Call { owner, kind, start, origin, pos: origin,
            vel: dir * rules.speed + Vec3::Y * 3.0, forward: (dir * Vec3::new(1.0, 0.0, 1.0)).normalize_or_zero(),
            land: 0, bounce: 0, first: 0, fired: 0 });
    }

    //重炮和徐进按三发一组齐射，组间保留同样的总间隔。
    pub(crate) fn step_orbit(&mut self) {
        if self.orbit.is_empty() { return; }
        let resources = self.resources.clone();
        let Some(rules) = &resources.orbit else { return };
        let now = self.tick_count;
        let mut state = std::mem::take(&mut self.orbit);
        state.cooldowns.retain(|c| c.until > now);
        state.calls.retain_mut(|call| {
            let d = &rules.strikes[&call.kind];
            if call.land == 0 {
                if !call.fly(&self.terrain, now) {
                    return call.pos.y > 0.0 && now - call.start < ticks(15.0)
                        && (0.0..self.terrain.size_x() as f32).contains(&call.pos.x)
                        && (0.0..self.terrain.size_z() as f32).contains(&call.pos.z);
                }
                call.land = now;
                call.first = now + ticks(d.delay);
            }
            let n = call.fired;
            let gap = match call.kind {
                Kind::Heavy | Kind::Walking | Kind::Light | Kind::Napalm =>
                    (n / 3 * 3) as f32 * d.interval + (n % 3) as f32 * 0.38,
                _ => n as f32 * d.interval,
            };
            let hit = call.first + ticks(gap);
            let travel = match call.kind { Kind::Laser => 0.25, Kind::Rail => 0.95, _ => 1.45 };
            if n < d.rounds && now + ticks(travel) >= hit {
                state.shots.push(call.fire(self, rules, d, now, hit));
                call.fired += 1;
            }
            call.fired < d.rounds || now < call.land + ticks(4.0)
        });
        self.terrain.smoke.clear();
        state.shots.retain_mut(|s| {
            let d = &rules.strikes[&s.kind];
            //轨道炮蓄能时持续修正瞄点，贯击的最后两刻保持直线弹道。
            if s.kind == Kind::Rail && now + 2 < s.hit {
                s.aim = self.orbital_lock(s.target, d.spread, true).unwrap_or(s.target);
                s.pos = contact(&self.terrain, s.muzzle, s.aim);
            }
            if now >= s.hit && now <= s.end { self.resolve_orbital(s, d, now); }
            now < s.end + ticks(s.aftermath())
        });
        self.orbit = state;
    }
}

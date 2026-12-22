mod ladder;
pub(super) use ladder::Ladder;

use glam::{IVec3, Vec3};
use ironvoxel::physics::{Character, Collision};
use sh_sim::VoxelWorld;
use sh_sim::walk::{EYE, FACE, REACH, TOUCH, eye_ceiling};
use sh_sim::voxel_world::{NAV_BUILT_SOLID, NAV_ENTITY_BLOCKED, NAV_PORTAL, NAV_SCAFFOLD, NAV_TERRAIN_SOLID};
use crate::renderer::doors::Doors;

const BODY: Character = Character {
    radius: 0.27, height: 1.875, jump_speed: 7.0, gravity: 21.0, terminal_speed: 24.0,
};

//只读本帧的地形和门扇状态，不向居民寻路图添加玩家碰撞。
pub(super) struct Space<'a> {
    pub terrain: &'a VoxelWorld,
    pub doors: &'a Doors,
    pub plants: &'a std::collections::HashSet<IVec3>,
}

//脚底保持真实落点，跨台阶时只平滑视线高度。
pub(super) struct Walker {
    pub feet: Vec3,
    pub ladder: Option<Ladder>,
    velocity: f32,
    eye_y: f32,
}

//门洞判定和梯架移动沿用同一个身体范围。
fn overlaps(feet: Vec3, test: impl FnMut(IVec3) -> bool) -> bool {
    BODY.overlaps(feet, test)
}

impl Collision for Space<'_> {
    //地图与门扇共同决定能否通过。
    fn blocked(&self, cell: IVec3) -> bool { self.blocked(cell) }

    //地面与梯段共同决定落脚处。
    fn supported(&self, feet: Vec3) -> bool { self.supported(feet) }
}

impl Space<'_> {
    //站立高度和眼睛上限分别计算，跨台阶时视线仍能平滑升降。
    fn eye_limit(&self, feet: Vec3) -> f32 {
        eye_ceiling(feet, |p| self.blocked(p))
    }

    //窗洞和关着的门不能穿过。已落锁的门也由地形碰撞阻挡。
    pub fn blocked(&self, p: IVec3) -> bool {
        let t = self.terrain;
        if self.plants.contains(&p) { return true; }
        if t.layer_at(p.x, p.z) { return t.landscape_support(p.x, p.y, p.z); }
        let flags = t.nav_flags(p.x, p.y, p.z);
        flags & (NAV_TERRAIN_SOLID | NAV_BUILT_SOLID | NAV_ENTITY_BLOCKED | NAV_SCAFFOLD) != 0
            || t.window_at(p).is_some()
            || (flags & NAV_PORTAL != 0 && t.door_cells.get(&p).is_some_and(|&(id, _, _)| !self.doors.open(id)))
    }

    //树冠和灌木顶面与地面共用四角落脚判定。
    fn supported(&self, feet: Vec3) -> bool {
        BODY.supported(feet, |x, y, z| self.terrain.landscape_support(x, y, z) || self.plants.contains(&IVec3::new(x, y, z)))
    }

    //在镜头焦点附近选最近的可站立楼层，避开门洞、悬空梯段和深水。
    pub fn spawn(&self, center: Vec3, facing: Option<Vec3>) -> Option<Walker> {
        let base = center.floor().as_ivec3();
        let mut best = f32::INFINITY;
        let mut found = None;
        let t = self.terrain;
        for dy in -6..=6 {
            for dz in -6..=6 {
                for dx in -6..=6 {
                    let p = base + IVec3::new(dx, dy, dz);
                    let feet = p.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
                    let mut score = feet.distance_squared(center) + (dy * dy) as f32;
                    let on_plant = self.plants.contains(&(p - IVec3::Y));
                    if score >= best || (!on_plant && !t.layer_at(p.x, p.z) && !t.is_walkable(p.x, p.y, p.z))
                        || (!on_plant && !t.landscape_support(p.x, p.y - 1, p.z)) || t.is_portal(p.x, p.y, p.z)
                        || overlaps(feet, |q| self.blocked(q)) { continue; }
                    if let Some(person) = facing {
                        let eye = feet.with_y((feet.y + EYE).min(self.eye_limit(feet)));
                        let delta = person + Vec3::Y * FACE - eye;
                        let distance = delta.length();
                        //选中居民进入漫步时优先落在能自然伸手够到的位置。
                        if distance > TOUCH { score += 2.0; }
                        if score >= best || distance < 1.15 || distance > REACH || VoxelWorld::trace_cells(
                            eye, delta, distance, |q| self.blocked(q),
                        ).is_some() { continue; }
                    }
                    found = Some(feet);
                    best = score;
                }
            }
        }
        found.map(|feet| Walker {
            feet, velocity: 0.0, ladder: None, eye_y: (feet.y + EYE).min(self.eye_limit(feet)),
        })
    }
}

impl Walker {
    //从空中接管伙伴时直接从鞍位观察，着陆下鞍时再寻找脚下的平地。
    pub fn in_saddle(feet: Vec3) -> Self {
        Self { feet, velocity: 0.0, ladder: None, eye_y: feet.y + EYE }
    }

    //刚进入模式时无需等待第一次移动就能得到准确的视点。
    pub fn eye(&self) -> Vec3 {
        self.feet.with_y(self.eye_y)
    }

    //站在自动门内时沿用手动开门状态，避免居民走开后门扇穿过镜头。
    pub fn hold_passage(&self, terrain: &VoxelWorld, doors: &mut Doors) {
        overlaps(self.feet, |p| {
            if let Some(&(id, _, _)) = terrain.door_cells.get(&p) { doors.hold_open(id); }
            false
        });
    }

    //身体完全离开多格门洞后才允许关门。
    pub fn inside(&self, terrain: &VoxelWorld, id: u32) -> bool {
        overlaps(self.feet, |p| terrain.door_cells.get(&p).is_some_and(|d| d.0 == id))
    }


    //按现实时间分小步结算，低帧率下也不会穿过单格墙或漏掉踏步。
    pub fn advance(&mut self, space: &Space, speed: Vec3, climb: f32, jump: bool, dt: f32) -> Option<Vec3> {
        if overlaps(self.feet, |p| space.blocked(p)) { return None; }
        if jump && self.ladder.take().is_some() { self.velocity = BODY.jump_speed; }
        let steps = (dt * 90.0).ceil().max(1.0) as i32;
        let step = dt / steps as f32;
        for i in 0..steps {
            if let Some(ladder) = self.ladder {
                self.ladder = ladder.step(space, &mut self.feet, climb, step);
            } else {
                BODY.ground_step(space, &mut self.feet, &mut self.velocity, speed, jump && i == 0, step);
            }
            self.eye_y += (self.feet.y + EYE - self.eye_y) * (1.0 - (-16.0 * step).exp());
        }
        self.eye_y = self.eye_y.clamp(self.feet.y + 0.3, space.eye_limit(self.feet));
        Some(self.eye())
    }
}

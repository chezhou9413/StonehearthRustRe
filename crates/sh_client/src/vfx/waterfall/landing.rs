use glam::{IVec3, Vec3};
use sh_sim::{GameWorld, hydrology::{MAX_WATER_MASS, get_mass, waterfall_landing}};

use super::{Landing, Waterfalls, flight_time, particles};
use crate::vfx::CubParticle;

//每个水源只探查一次下方的水面，水文步之间复用这个高度。
pub(super) fn probe_landing(world: &GameWorld, source: IVec3) -> Option<Landing> {
    if world.terrain.fixture_support_at(source) { return None; }
    let below = waterfall_landing(world, source)?;
    let surface_y = below.y as f32 + f32::from(get_mass(world, below)) / f32::from(MAX_WATER_MASS);
    Some(Landing {
        bottom: Vec3::new(source.x as f32 + 0.5, surface_y, source.z as f32 + 0.5),
        drop: source.y as f32 + 0.5 - surface_y,
        can_emit: source.y - below.y > 1,
    })
}

//探查水花或涟漪所在列附近的当前水面或实心支撑高度。
fn probe_local_surface(world: &GameWorld, x: i32, z: i32, ref_y: f32) -> Option<f32> {
    if world.terrain.fixture_support_at(IVec3::new(x, ref_y.floor() as i32, z)) {
        return None;
    }
    let max_mass = f32::from(MAX_WATER_MASS);
    let y_cell = (ref_y - 1e-3).floor() as i32;
    let above = IVec3::new(x, y_cell + 1, z);
    let above_mass = get_mass(world, above);
    if above_mass > 0 {
        return Some(above.y as f32 + f32::from(above_mass) / max_mass);
    }
    for dy in [0, -1] {
        let cell = IVec3::new(x, y_cell + dy, z);
        let mass = get_mass(world, cell);
        if mass > 0 {
            return Some(cell.y as f32 + f32::from(mass) / max_mass);
        }
        if world.terrain.fixture_support_at(cell) {
            return Some((cell.y + 1) as f32);
        }
    }
    None
}

impl Waterfalls {
    //在已有的粒子推进循环里同步落点，不再单独遍历全部场景粒子。
    pub(in crate::vfx) fn advance_particle(&self, p: &mut CubParticle, layer: usize, dt: f32, world: &GameWorld) {
        match layer {
            0 | 1 => {
                let source = p.dir.floor().as_ivec3();
                if let Some(jet) = self.jets.get(&source) {
                    let floor = jet.bottom.y;
                    if (floor - p.base_speed).abs() > 1e-3 {
                        let old_flight = flight_time((p.dir.y - p.base_speed).max(0.01));
                        let flight = flight_time((p.dir.y - floor).max(0.0));
                        p.max_age = if layer == 0 { flight } else { p.max_age * flight / old_flight };
                        p.base_speed = floor;
                    }
                }
            }
            2 => {
                if let Some(y) = probe_local_surface(world, p.pos.x.floor() as i32, p.pos.z.floor() as i32, p.base_speed) {
                    p.base_speed = y;
                }
            }
            _ => {
                let surface = probe_local_surface(world, p.pos.x.floor() as i32, p.pos.z.floor() as i32, p.base_speed);
                if let Some(y) = surface.filter(|y| (*y - p.base_speed).abs() <= 0.55) {
                    p.base_speed = y;
                    p.dir.y = y + 0.02;
                } else {
                    p.age = p.max_age;
                    return;
                }
            }
        }
        particles::advance(p, layer, dt, &world.terrain);
    }
}

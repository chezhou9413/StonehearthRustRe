use sh_assets::i18n::ExpectText as _;
use bytemuck::{Pod, Zeroable};
use glam::{IVec3, Vec3};
use sh_sim::{GameWorld, ResourceId};

//法线和灯芯到墙面的距离，以及以灯芯投影为原点的墙段中心和半尺寸。
#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
pub(super) struct WallShadow {
    plane: [f32; 4],
    bounds: [f32; 4],
}

impl WallShadow {
    //沿实际挂点的横纵轴寻找墙沿。只检查入选光源半径内的实体墙和地形，忽略蓝图与脚手架。
    pub(super) fn measure(world: &GameWorld, index: usize, id: ResourceId, [x, y, z, radius]: [f32; 4]) -> Self {
        let f = &world.furniture[index];
        let spec = world.resources.get(id).meta.furniture.as_ref().expect_text("client.renderer.need_definition_furniture_waller");
        let angle = (f.yaw / std::f32::consts::FRAC_PI_2).round() as i32 * 90;
        let normal = sh_assets::vanilla::fixtures::wall_normal(angle);
        let side = IVec3::new(-normal.z, 0, normal.x);
        let source = Vec3::new(x, y, z);
        let cell = source.floor().as_ivec3();
        let support = spec.fixture_support(angle, normal).map(|d| f.cell + d)
            .min_by_key(|p| (*p - cell).length_squared()).expect_text("client.renderer.wall_mounted_lamp_needs_noodle");
        if !world.terrain.fixture_support_at(support) { return Self::default(); }

        let limit = radius.ceil() as i32;
        let extent = |dir: IVec3| {
            let mut len = 0;
            while len < limit && world.terrain.fixture_support_at(support + dir * (len + 1)) {
                len += 1;
            }
            len as f32 + 0.5
        };
        let offset = support.as_vec3() + Vec3::splat(0.5) - source;
        let axis = |dir: IVec3| {
            let (lo, hi) = (extent(-dir), extent(dir));
            (offset.dot(dir.as_vec3()) + (hi - lo) * 0.5, (lo + hi) * 0.5)
        };
        let (cx, half_width) = axis(side);
        let (cy, half_height) = axis(IVec3::Y);
        let n = normal.as_vec3();
        let gap = -offset.dot(n) - 0.5;
        Self {
            plane: n.extend(gap).to_array(),
            bounds: [cx, cy, half_width, half_height],
        }
    }
}

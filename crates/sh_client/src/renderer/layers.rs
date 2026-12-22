use glam::{IVec3, Mat4, Vec3};
use ironvoxel::{WorldId, stream::{REGION_SIZE, RegionKey, Stream}};
use ironvoxel_render::terrain::PagedTerrain;
use sh_assets::{color_map::srgb_to_linear, palette::BiomePalette};
use sh_sim::{VoxelMaterial, VoxelWorld};

//每次切图重新绑定区域生成器，旧地图的后台结果不进入新视图。
pub(super) struct LayerView {
    pub world: WorldId,
    pub mesh: PagedTerrain,
    stream: Stream<VoxelMaterial>,
    center: Option<RegionKey>,
    failed: bool,
}

impl LayerView {
    //无模组图层的城镇不创建分区队列。
    pub fn new(terrain: &VoxelWorld) -> Option<Self> {
        Some(Self { world: terrain.map().id(), mesh: PagedTerrain::default(),
            stream: terrain.layer_stream()?, center: None, failed: false })
    }

    //焦点跨区后才改变订阅。城镇覆盖的区域不向模组请求。
    pub fn update(&mut self, terrain: &VoxelWorld, target: Vec3, eye: Vec3, device: &wgpu::Device, queue: &wgpu::Queue,
        vp: Mat4, light: Option<Mat4>, palette: &BiomePalette) {
        if self.failed { return; }
        let center = RegionKey::at(target.floor().as_ivec3().with_y(0));
        if self.center != Some(center) {
            let levels = (terrain.size_y() + REGION_SIZE - 1) / REGION_SIZE;
            let wanted = center.around(5, 0).into_iter().filter(|k| {
                let p = k.origin();
                terrain.layer_at(p.x, p.z) || terrain.layer_at(p.x + REGION_SIZE - 1, p.z + REGION_SIZE - 1)
            }).flat_map(|k| (0..levels).map(move |y| RegionKey([k.0[0], y, k.0[2]])));
            if let Err(e) = self.stream.request_bounded(wanted, 121 * levels as usize) {
                log::error!("地图图层请求失败 {e}");
                self.failed = true;
                return;
            }
            self.center = Some(center);
        }
        if let Err(e) = self.stream.poll(4) {
            log::error!("地图图层加载失败 {e}");
            self.failed = true;
            return;
        }
        self.mesh.sync(device, queue, &mut self.stream, IVec3::ZERO, eye, vp, light, VoxelMaterial::Air,
            |m| srgb_to_linear(m.color_srgb(palette)));
    }
}

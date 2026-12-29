use super::{GpuMesh, InstanceRaw, InstancedDraw, ModelCache, VulkanRenderer};
use crate::mesh::{MeshData, push_box, push_heightmap};
use glam::{Mat4, Vec3};
use sh_assets::{AssetDatabase, modifiers::decorations::{Bed, Decoration, Motion}};
use sh_sim::GameWorld;
use std::collections::BTreeMap;

//只消费装饰自身的随机序列，避免视野和渲染帧率改变世界状态。
struct Sequence(u32);

impl Sequence {
    fn unit(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.0 >> 8) as f32 / 16777216.0
    }

    fn range(&mut self, [lo, hi]: [f32; 2]) -> f32 { lo + self.unit() * (hi - lo) }
}

//底床网格的采样与摆件落脚高度使用同一个高度场。
struct Ground {
    extent: Vec3,
    heights: Vec<f32>,
    nx: usize,
    nz: usize,
}

impl Ground {
    fn new(extent: Vec3, bed: Option<&Bed>, rng: &mut Sequence) -> Self {
        let mut ground = Self { extent, heights: Vec::new(), nx: 36, nz: 28 };
        let Some(b) = bed else { return ground };
        let rows = b.profile.len();
        let cols = b.profile[0].len();
        for j in 0..ground.nz {
            for i in 0..ground.nx {
                let x = (cols - 1) as f32 * i as f32 / (ground.nx - 1) as f32;
                let z = (rows - 1) as f32 * j as f32 / (ground.nz - 1) as f32;
                let sample = |row: usize| {
                    let v = &b.profile[row.min(rows - 1)];
                    let a = f32::from(v[x as usize]);
                    a + x.fract() * (f32::from(v[(x as usize + 1).min(cols - 1)]) - a)
                };
                let h = sample(z as usize);
                let relief = (h + z.fract() * (sample(z as usize + 1) - h)) / 255.0;
                ground.heights.push(-extent.y + b.height + b.relief * (relief + rng.range([-0.06, 0.06])).clamp(0., 1.));
            }
        }
        ground
    }

    fn height(&self, x: f32, z: f32) -> f32 {
        if self.heights.is_empty() { return -self.extent.y; }
        let index = |v: f32, r: f32, n: usize| (((v / r + 1.0) * 0.5 * n as f32) as usize).min(n - 1);
        self.heights[index(x, self.extent.x, self.nx) + self.nx * index(z, self.extent.z, self.nz)]
    }

    fn bake(&self, device: &wgpu::Device, bed: &Bed, rng: &mut Sequence) -> GpuMesh {
        let mut data = MeshData::default();
        let h = self.extent;
        if bed.relief == 0.0 {
            push_box(&mut data, -h, Vec3::new(h.x, -h.y + bed.height, h.z), bed.colors[0], 1.0);
        } else {
            let noise: Vec<_> = self.heights.iter().map(|_| rng.range([0.89, 1.10])).collect();
            push_heightmap(&mut data, self.nx, self.nz, -h.x, -h.z, 2. * h.x / self.nx as f32,
                2. * h.z / self.nz as f32, &self.heights, -h.y, bed.colors[0], bed.colors[1], &noise, 1.);
        }
        GpuMesh::upload(device, &data, "fixture_bed")
    }
}

//位置、路径半径和朝向在实例首次可见时确定。
struct Piece {
    center: Vec3,
    scale: f32,
    phase: f32,
    speed: f32,
    travel: Vec3,
    motion: Motion,
    glow: f32,
}

impl Piece {
    //游动物沿椭圆切向转头，贴地巡逻物跟随底床，水草绕根部摆动。
    fn transform(&self, ground: &Ground, time: f32) -> Mat4 {
        let mut pos = self.center;
        let (mut yaw, mut pitch, mut sway) = (self.phase, 0., 0.);
        let a = time * self.speed + self.phase;
        match self.motion {
            Motion::Swim | Motion::Patrol => {
                let (s, c) = a.sin_cos();
                let r = self.travel;
                pos.x += r.x * c;
                pos.z += r.z * s;
                yaw = (-r.x * s).atan2(r.z * c);
                let bed = ground.height(pos.x, pos.z);
                if matches!(self.motion, Motion::Patrol) { pos.y = bed; }
                else {
                    pos.y = (pos.y + (a * 2.).sin() * r.y).max(bed);
                    pitch = -0.15 * (a * 2.).cos();
                }
            }
            Motion::Sway => sway = 0.12 * a.sin(),
            Motion::Fixed => {}
        }
        Mat4::from_translation(pos) * Mat4::from_rotation_y(yaw) * Mat4::from_rotation_x(pitch)
            * Mat4::from_rotation_z(sway) * Mat4::from_scale(Vec3::splat(self.scale))
    }
}

pub(super) struct Plan {
    uri: String,
    anchor: Vec3,
    bed: Option<GpuMesh>,
    ground: Ground,
    groups: BTreeMap<String, Vec<Piece>>,
}

impl Plan {
    //选中的主题只预载实际用到的模型，没有独立模拟实体。
    fn build(id: u32, uri: &str, def: &Decoration, device: &wgpu::Device, assets: &AssetDatabase, models: &mut ModelCache) -> Self {
        let theme = def.theme(id);
        let mut rng = Sequence(id.wrapping_mul(0x9e3779b9));
        let h = Vec3::from_array(def.half_extent);
        let ground = Ground::new(h, theme.bed.as_ref(), &mut rng);
        let bed = theme.bed.as_ref().map(|b| ground.bake(device, b, &mut rng));
        let mut groups = BTreeMap::<String, Vec<Piece>>::new();
        for layer in &theme.layers {
            for i in 0..layer.count {
                let file = &layer.models[(rng.unit() * layer.models.len() as f32) as usize];
                if !models.ensure_qb_mesh(device, assets, file) { continue; }
                let mesh = models.entity_mesh(file).unwrap();
                let size = rng.range(layer.size);
                let scale = size / (mesh.model_max - mesh.model_min).max_element().max(1.);
                let bound = (h - Vec3::splat(size * 0.55)).max(Vec3::ZERO);
                let mut travel = Vec3::ZERO;
                if matches!(layer.motion, Motion::Swim | Motion::Patrol) {
                    travel = bound * Vec3::new(rng.range([0.35, 0.76]), 0.13, rng.range([0.24, 0.65]));
                }
                let x = ((i as f32 + rng.unit()) * 2. / f32::from(layer.count) - 1.) * (bound.x - travel.x);
                let z = rng.range([-1.,1.]) * (bound.z - travel.z);
                let y = ground.height(x,z);
                let center = Vec3::new(x, y + (h.y - size - y - travel.y).max(0.) * rng.range(layer.altitude), z);
                groups.entry(file.clone()).or_default().push(Piece {
                    center, scale, phase: rng.unit() * std::f32::consts::TAU, speed: layer.speed * rng.range([0.75,1.25]),
                    travel, motion: layer.motion, glow: layer.glow,
                });
            }
        }
        Self { uri: uri.to_owned(), anchor: def.anchor.into(), bed, ground, groups }
    }

    //同模型共用一次实例提交，内部装饰不额外投射整件家具的阴影。
    pub(super) fn draw<'a>(&'a self, mat: Mat4, models: &'a ModelCache, tint: [f32;4], time: f32,
        staging: &mut Vec<InstanceRaw>, draws: &mut Vec<InstancedDraw<'a>>) {
        let Some(mesh) = models.entity_mesh(&self.uri) else { return };
        let center = mesh.model_min + (mesh.model_max - mesh.model_min) * self.anchor;
        let root = Mat4::from_rotation_translation(mat.to_scale_rotation_translation().1, mat.transform_point3(center));
        if let Some(bed) = &self.bed {
            let first = staging.len() as u32;
            staging.push(InstanceRaw { model: root.to_cols_array_2d(), tint });
            draws.push(InstancedDraw::new(bed, first..first+1));
        }
        for (path, objects) in &self.groups {
            let Some(model) = models.entity_mesh(path) else { continue };
            let start = staging.len() as u32;
            for item in objects {
                let mut color = tint;
                if item.glow > 0. { color[3] = 1.0 + item.glow; }
                staging.push(InstanceRaw { model: (root * item.transform(&self.ground, time)).to_cols_array_2d(), tint: color });
            }
            draws.push(InstancedDraw::new(model, start..staging.len() as u32));
        }
    }
}

impl VulkanRenderer {
    //沿用家具可见表和切层结果，拆除时释放底床网格。
    pub(super) fn prepare_decorations(&mut self, world: &GameWorld, assets: &AssetDatabase, models: &mut ModelCache) {
        let defs = &world.resources.modifiers.decorations;
        if defs.is_empty() { return; }
        self.decorations.retain(|id, plan| self.scene.furniture_by_id.get(id)
            .is_some_and(|&i| world.furniture[i].uri == plan.uri));
        for &i in &self.scene.furniture.visible {
            let f = &world.furniture[i];
            if !f.built || self.decorations.contains_key(&f.id) { continue; }
            let Some(def) = defs.get(&f.uri) else { continue };
            if self.building_cut.fixture_visible(f, assets.catalog.get(&f.uri)) {
                self.decorations.insert(f.id, Plan::build(f.component_id.map_or(f.id, |v| v.get()), &f.uri, def, &self.device, assets, models));
            }
        }
    }
}

mod blueprint;

use crate::citizen_models::outfit;

use std::collections::HashMap;
use std::sync::Arc;

use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use sh_assets::AssetDatabase;
use sh_assets::color_map::ColorRemap;
use sh_assets::qb::QbModel;
use sh_sim::{CitizenRace, HumanAppearanceSpec, OutfitStyle};

//肖像采用 128×128 画布和略微俯视的三分之四正面视角。
const PORTRAIT_W: usize = 128;
const PORTRAIT_H: usize = 128;
const CAMERA_YAW: f32 = 0.36;
const CAMERA_PITCH: f32 = 0.16;
//地标画刷多是贴地的 64×64 / 128×128 地图，用俯视角度看整片地形，沿用近乎平视的角度只会压成一条薄片。
const LANDMARK_YAW: f32 = 0.0;
const LANDMARK_PITCH: f32 = 0.92;

//单位/物品模型缩略图诊断：只记录前若干条失败与成功，其余保持静默。

//按部件用途过滤矩阵，使同一 .qb 的不同裁切视图互不串键。
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum MatrixFilter {
    All,
    Subject,
    HumanOutfit,
    HeadEarTorso,
    OrcBody,
    ConstructUpper,
}

impl MatrixFilter {
    fn keeps(self, name: &str) -> bool {
        let n = name.to_ascii_lowercase();
        match self {
            Self::All | Self::Subject => true,
            Self::HumanOutfit => {
                n.starts_with("torso")
                    || n.starts_with("leftshoulder")
                    || n.starts_with("rightshoulder")
                    || matches!(n.as_str(), "hat" | "helmet" | "hood")
            }
            Self::HeadEarTorso => n.contains("head") || n.contains("ear") || n == "torso",
            Self::OrcBody => n == "torso" || n == "leftshoulder" || n == "rightshoulder",
            Self::ConstructUpper => {
                n.contains("head")
                    || n.contains("chest")
                    || n == "torso"
                    || n.contains("shoulder")
            }
        }
    }
}

//仅保留朝向相机的表层体素与本地调色板索引，同一部件跨肤色/发色完全共享。
#[derive(Clone, Copy)]
struct PortraitVoxel {
    wx: f32,
    wy: f32,
    wz: f32,
    color_idx: u16,
    face_mask: u8,
    ao_level: u8,
}

//单个 .qb 部件的表面体素缓存，首次解码后常驻内存。
struct PortraitPart {
    palette: Box<[[u8; 3]]>,
    voxels: Box<[PortraitVoxel]>,
    min: [f32; 3],
    max: [f32; 3],
}

//正交相机下单面平行四边形光栅化基向量与光照系数。
#[derive(Clone, Copy)]
struct FaceBasis {
    off_x: f32,
    off_y: f32,
    off_z: f32,
    half_x: f32,
    half_y: f32,
    inv00: f32,
    inv01: f32,
    inv10: f32,
    inv11: f32,
    dz_u: f32,
    dz_v: f32,
    light: [f32; 3],
}

impl FaceBasis {
    fn new(
        off: (f32, f32, f32),
        e1: (f32, f32),
        e2: (f32, f32),
        dz_u: f32,
        dz_v: f32,
        light: [f32; 3],
    ) -> Self {
        let det = e1.0 * e2.1 - e1.1 * e2.0;
        let inv_det = 1.0 / det;
        Self {
            off_x: off.0,
            off_y: off.1,
            off_z: off.2,
            half_x: 0.505 * (e1.0.abs() + e2.0.abs()),
            half_y: 0.505 * (e1.1.abs() + e2.1.abs()),
            inv00: e2.1 * inv_det,
            inv01: -e2.0 * inv_det,
            inv10: -e1.1 * inv_det,
            inv11: e1.0 * inv_det,
            dz_u,
            dz_v,
            light,
        }
    }
}

//带 .qb 表面缓存、材质表缓存与可复用光栅缓冲的肖像离线渲染器。
pub struct PortraitRenderer {
    part_cache: HashMap<(String, MatrixFilter), Option<Arc<PortraitPart>>>,
    color_map_cache: HashMap<String, Option<Vec<([u8; 3], String)>>>,
    material_map_cache: HashMap<String, Option<Vec<(String, [u8; 3])>>>,
    rgba_buf: Vec<u8>,
    z_buf: Vec<f32>,
    palette_scratch: Vec<[u8; 3]>,
}

impl Default for PortraitRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl PortraitRenderer {
    pub fn new() -> Self {
        Self {
            part_cache: HashMap::new(),
            color_map_cache: HashMap::new(),
            material_map_cache: HashMap::new(),
            rgba_buf: vec![0u8; PORTRAIT_W * PORTRAIT_H * 4],
            z_buf: vec![f32::NEG_INFINITY; PORTRAIT_W * PORTRAIT_H],
            palette_scratch: Vec::with_capacity(64),
        }
    }

    //按种族、装束与精细外观生成 128×128 正交 3D 肖像贴图。
    pub fn render(
        &mut self,
        ctx: &Context,
        assets: &AssetDatabase,
        race: CitizenRace,
        outfit_style: OutfitStyle,
        appearance_id: usize,
        epic_beard: bool,
        trader_layers: Option<&[String]>,
        hat: Option<&str>,
    ) -> Option<TextureHandle> {
        let spec = HumanAppearanceSpec::decode(appearance_id);
        let gdir = if spec.is_female { "female" } else { "male" };
        let mut parts: Vec<Arc<PortraitPart>> = Vec::with_capacity(5);
        let mut remap: Option<ColorRemap> = None;

        match race {
            CitizenRace::Human => {
                remap = self.build_cached_remap(
                    assets,
                    "stonehearth:color_map:human",
                    &[
                        spec.hair_material_path(),
                        spec.skin_material_path(),
                        spec.eyes_material_path(),
                    ],
                );
                let layers = outfit::layers(assets, outfit_style, race, spec.is_female, trader_layers)
                    .inspect_err(|e| log::warn!("{e}")).ok()?;
                for (i, path) in layers.iter().enumerate() {
                    let filter = if trader_layers.is_some() && i > 0 { MatrixFilter::All } else { MatrixFilter::HumanOutfit };
                    if let Some(p) = self.get_or_load_part(assets, path, filter) { parts.push(p); }
                }
                if let Some(p) = self.get_or_load_part(
                    assets,
                    &format!("stonehearth/entities/humans/{gdir}/head.qb"),
                    MatrixFilter::All,
                ) {
                    parts.push(p);
                }
                if let Some(p) = self.get_or_load_part(
                    assets,
                    &format!("stonehearth/entities/humans/{gdir}/eyes.qb"),
                    MatrixFilter::All,
                ) {
                    parts.push(p);
                }
                if let Some(hp) = spec.hair_model_path()
                    && let Some(p) = self.get_or_load_part(assets, hp, MatrixFilter::All)
                {
                    parts.push(p);
                }
                if let Some(fhp) = spec.face_hair_model_path(epic_beard)
                    && let Some(p) = self.get_or_load_part(assets, fhp, MatrixFilter::All)
                {
                    parts.push(p);
                }
                if let Some(path) = hat && let Some(p) = self.get_or_load_part(assets, path, MatrixFilter::All) {
                    parts.push(p);
                }
            }
            CitizenRace::Rabbit => {
                let (path, fur) = outfit::rabbit(appearance_id, spec.is_female);
                remap = self.build_cached_remap(assets, "stonehearth:color_map:rabbit_biped:skin", &[fur]);
                if let Some(p) = self.get_or_load_part(assets, &path, MatrixFilter::HeadEarTorso) {
                    parts.push(p);
                }
            }
            CitizenRace::Orc => {
                let (body_p, head_p) = outfit::orc(spec.is_female);
                if let Some(p) = self.get_or_load_part(assets, body_p, MatrixFilter::OrcBody) {
                    parts.push(p);
                }
                if let Some(p) = self.get_or_load_part(assets, head_p, MatrixFilter::All) {
                    parts.push(p);
                }
            }
            CitizenRace::Custom(i) => {
                let race = &assets.vanilla.races.defs[i as usize];
                let body = &race.bodies[spec.hair_style as usize % race.bodies.len()];
                let outfit = &race.outfits["stonehearth:jobs:worker"];
                let coat = if spec.is_female { outfit.female.as_ref().unwrap_or(&outfit.body) } else { &outfit.body };
                //模组种族可能使用一体式身体，缺少独立肩甲或上衣时仍绘制本体。
                parts.push(self.get_or_load_part(assets, body, MatrixFilter::HeadEarTorso)
                    .or_else(|| self.get_or_load_part(assets, body, MatrixFilter::Subject))?);
                if let Some(p) = self.get_or_load_part(assets, coat, MatrixFilter::HumanOutfit) { parts.push(p); }
                if let Some(path) = &outfit.helmet && let Some(p) = self.get_or_load_part(assets, path, MatrixFilter::All) {
                    parts.push(p);
                }
            }
            CitizenRace::Goblin => {
                let body_p = outfit::goblin(appearance_id);
                if let Some(p) = self.get_or_load_part(assets, body_p, MatrixFilter::HeadEarTorso) {
                    parts.push(p);
                }
            }
            CitizenRace::Construct => {
                const GOLEM_QBS: [&str; 3] = [
                    "stonehearth/entities/monsters/golems/golem_harvesting/golem_harvesting.qb",
                    "stonehearth/entities/monsters/golems/golem_mining/golem_mining.qb",
                    "stonehearth/entities/monsters/golems/golem_restocking/golem_restocking.qb",
                ];
                let p = GOLEM_QBS[appearance_id % GOLEM_QBS.len()];
                if let Some(part) = self.get_or_load_part(assets, p, MatrixFilter::ConstructUpper) {
                    parts.push(part);
                }
            }
        }

        let name = format!("citizen_portrait_{race:?}_{outfit_style:?}_{appearance_id}_{epic_beard}");
        self.render_parts(ctx, parts, remap, name)
    }

    //用话题实体的完整体素模型生成前景，不做人物肖像的部件筛选。
    pub fn render_subject(&mut self, ctx: &Context, assets: &AssetDatabase, path: &str, outfit: Option<&str>) -> Option<TextureHandle> {
        let part = self.get_or_load_part(assets, path, MatrixFilter::Subject)?;
        let mut parts = vec![part];
        if let Some(layer) = outfit && let Some(p) = self.get_or_load_part(assets, layer, MatrixFilter::Subject) {
            parts.push(p);
        }
        self.render_parts(ctx, parts, None, path.to_owned())
    }

    //地标缩略图先还原地形标记颜色。
    pub fn render_landmark(&mut self, ctx: &Context, assets: &AssetDatabase, path: &str) -> Option<TextureHandle> {
        let landmarks = &assets.resources.vanilla.as_ref()?.landmarks;
        let model = landmarks.preview_brush(path).ok()?;
        let part = extract_surface_part(&model, MatrixFilter::Subject)?;
        self.render_parts_with(ctx, vec![part], None, format!("landmark:{path}"), LANDMARK_YAW, LANDMARK_PITCH)
    }

    //共用投影、深度缓冲与面光照，最后上传到界面纹理。
    fn render_parts(
        &mut self, ctx: &Context, parts: Vec<Arc<PortraitPart>>, remap: Option<ColorRemap>, name: String,
    ) -> Option<TextureHandle> {
        self.render_parts_with(ctx, parts, remap, name, CAMERA_YAW, CAMERA_PITCH)
    }

    //yaw/pitch 决定俯视角度：人物用写真式小俯角，贴地的地标画刷用大俯角。
    fn render_parts_with(
        &mut self, ctx: &Context, parts: Vec<Arc<PortraitPart>>, remap: Option<ColorRemap>, name: String,
        yaw: f32, pitch: f32,
    ) -> Option<TextureHandle> {
        if parts.is_empty() {
            return None;
        }

        //直接合并各部件预计算包围盒，避免逐体素重复扫界。
        let mut min_b = [f32::INFINITY; 3];
        let mut max_b = [f32::NEG_INFINITY; 3];
        for part in &parts {
            for axis in 0..3 {
                min_b[axis] = min_b[axis].min(part.min[axis]);
                max_b[axis] = max_b[axis].max(part.max[axis]);
            }
        }
        let cx = (min_b[0] + max_b[0]) * 0.5;
        let cy = (min_b[1] + max_b[1]) * 0.5;
        let cz = (min_b[2] + max_b[2]) * 0.5;
        let span = (max_b[0] - min_b[0])
            .max(max_b[1] - min_b[1])
            .max(max_b[2] - min_b[2])
            .max(12.0);

        self.rgba_buf.fill(0);
        self.z_buf.fill(f32::NEG_INFINITY);

        let (sy, cyw) = yaw.sin_cos();
        let (sp, cp) = pitch.sin_cos();
        let px_scale = (PORTRAIT_W as f32 * 0.78) / span;

        let ex = (px_scale * cyw, px_scale * sp * sy);
        let ey = (0.0, -px_scale * cp);
        let ez = (-px_scale * sy, px_scale * sp * cyw);
        let ezx = cp * sy;
        let ezy = sp;
        let ezz = cp * cyw;

        //顶面和正面使用暖光，背光侧偏冷。
        let faces = [
            FaceBasis::new((0.5 * ez.0, 0.5 * ez.1, 0.5 * ezz), ex, ey, ezx, ezy, [1.02, 1.01, 1.00]),
            FaceBasis::new((0.5 * ey.0, 0.5 * ey.1, 0.5 * ezy), ex, ez, ezx, ezz, [1.10, 1.08, 1.05]),
            FaceBasis::new((0.5 * ex.0, 0.5 * ex.1, 0.5 * ezx), ey, ez, ezy, ezz, [0.85, 0.85, 0.88]),
        ];

        for (part_idx, part) in parts.iter().enumerate() {
            //每部件仅重映射本地十余个调色板项，内层体素循环零哈希查找。
            self.palette_scratch.clear();
            if let Some(ref r) = remap {
                self.palette_scratch.extend(part.palette.iter().map(|&c| r.remap_rgb(c)));
            } else {
                self.palette_scratch.extend_from_slice(&part.palette);
            }
            let part_bias = part_idx as f32 * 0.002;

            for v in part.voxels.iter() {
                let x0 = v.wx - cx;
                let y0 = v.wy - cy;
                let z0 = v.wz - cz;
                let rx = x0 * cyw - z0 * sy;
                let rz1 = x0 * sy + z0 * cyw;
                let ry = y0 * cp - rz1 * sp;
                let fz = y0 * sp + rz1 * cp + part_bias;
                let fx = PORTRAIT_W as f32 * 0.5 + rx * px_scale;
                let fy = PORTRAIT_H as f32 * 0.52 - ry * px_scale;

                let rgb = self.palette_scratch[v.color_idx as usize];
                let ao = 1.0 - f32::from(v.ao_level) * 0.055;

                for (bit, fb) in faces.iter().enumerate() {
                    if (v.face_mask & (1 << bit)) == 0 {
                        continue;
                    }
                    rasterize_face(
                        &mut self.rgba_buf,
                        &mut self.z_buf,
                        fx,
                        fy,
                        fz,
                        rgb,
                        ao,
                        fb,
                    );
                }
            }
        }

        let cimg = ColorImage::from_rgba_unmultiplied([PORTRAIT_W, PORTRAIT_H], &self.rgba_buf);
        Some(ctx.load_texture(
            name,
            cimg,
            TextureOptions::LINEAR,
        ))
    }

    fn get_or_load_part(
        &mut self,
        assets: &AssetDatabase,
        path: &str,
        filter: MatrixFilter,
    ) -> Option<Arc<PortraitPart>> {
        let key = (path.to_owned(), filter);
        if let Some(cached) = self.part_cache.get(&key) {
            return cached.clone();
        }
        let (file, matrix) = path.rsplit_once('#').map_or((path, None), |(file, name)| (file, Some(name)));
        let extracted = assets.load_qb(file).inspect_err(|e| log::warn!("无法加载肖像模型 {path}，{e}"))
            .ok().and_then(|mut model| {
                if let Some(name) = matrix { model.matrices.retain(|m| m.name.eq_ignore_ascii_case(name)); }
                extract_surface_part(&model, filter)
            });
        self.part_cache.insert(key, extracted.clone());
        extracted
    }

    fn build_cached_remap(
        &mut self,
        assets: &AssetDatabase,
        color_map_uri: &str,
        mat_paths: &[&str],
    ) -> Option<ColorRemap> {
        if !self.color_map_cache.contains_key(color_map_uri) {
            let loaded = assets.load_color_map_entries(color_map_uri).ok();
            self.color_map_cache.insert(color_map_uri.to_owned(), loaded);
        }
        for &mp in mat_paths {
            if !self.material_map_cache.contains_key(mp) {
                let loaded = assets.load_material_map_entries(mp).ok();
                self.material_map_cache.insert(mp.to_owned(), loaded);
            }
        }
        let color_entries = self.color_map_cache.get(color_map_uri)?.as_ref()?;
        let mut groups: Vec<&[(String, [u8; 3])]> = Vec::with_capacity(mat_paths.len());
        for &mp in mat_paths {
            if let Some(Some(entries)) = self.material_map_cache.get(mp) {
                groups.push(entries.as_slice());
            }
        }
        Some(ColorRemap::from_cached_parts(color_entries, &groups))
    }
}

//从 .qb 模型提取相机可见的表层体素、3 向面掩码与轻微邻域遮蔽。
fn extract_surface_part(model: &QbModel, filter: MatrixFilter) -> Option<Arc<PortraitPart>> {
    let mut palette: Vec<[u8; 3]> = Vec::with_capacity(24);
    let mut palette_idx: HashMap<[u8; 3], u16> = HashMap::with_capacity(24);
    let mut voxels: Vec<PortraitVoxel> = Vec::with_capacity(512);
    let mut min_b = [f32::INFINITY; 3];
    let mut max_b = [f32::NEG_INFINITY; 3];

    for m in &model.matrices {
        if !filter.keeps(&m.name) {
            continue;
        }
        let [sx, sy, sz] = m.size;
        let is_solid = |x: u32, y: u32, z: u32| -> bool { m.get(x, y, z)[3] != 0 };

        for qz in 0..sz {
            for qy in 0..sy {
                let wy = (m.pos.y + qy as i32) as f32 + 0.5;
                if filter != MatrixFilter::Subject && wy < 7.0 {
                    continue;
                }
                for qx in 0..sx {
                    let rgba = m.get(qx, qy, qz);
                    if rgba[3] == 0 {
                        continue;
                    }
                    //仅当朝向相机的 +Z(-qz)、+Y(+qy)、+X(+qx) 至少一面暴露时保留该体素。
                    let mut face_mask = 0u8;
                    if qz == 0 || !is_solid(qx, qy, qz - 1) {
                        face_mask |= 1;
                    }
                    if qy + 1 >= sy || !is_solid(qx, qy + 1, qz) {
                        face_mask |= 2;
                    }
                    if qx + 1 >= sx || !is_solid(qx + 1, qy, qz) {
                        face_mask |= 4;
                    }
                    if face_mask == 0 {
                        continue;
                    }
                    let mut ao_level = 0u8;
                    if qz > 0 && qy + 1 < sy && is_solid(qx, qy + 1, qz - 1) {
                        ao_level += 1;
                    }
                    if qz > 0 && qx + 1 < sx && is_solid(qx + 1, qy, qz - 1) {
                        ao_level += 1;
                    }

                    let rgb = [rgba[0], rgba[1], rgba[2]];
                    let color_idx = *palette_idx.entry(rgb).or_insert_with(|| {
                        let idx = palette.len() as u16;
                        palette.push(rgb);
                        idx
                    });
                    let wx = (m.pos.x + qx as i32) as f32 + 0.5;
                    let wz = -(m.pos.z + qz as i32) as f32 - 0.5;
                    min_b[0] = min_b[0].min(wx);
                    max_b[0] = max_b[0].max(wx);
                    min_b[1] = min_b[1].min(wy);
                    max_b[1] = max_b[1].max(wy);
                    min_b[2] = min_b[2].min(wz);
                    max_b[2] = max_b[2].max(wz);
                    voxels.push(PortraitVoxel {
                        wx,
                        wy,
                        wz,
                        color_idx,
                        face_mask,
                        ao_level,
                    });
                }
            }
        }
    }

    if voxels.is_empty() {
        return None;
    }
    Some(Arc::new(PortraitPart {
        palette: palette.into_boxed_slice(),
        voxels: voxels.into_boxed_slice(),
        min: min_b,
        max: max_b,
    }))
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn rasterize_face(
    rgba_buf: &mut [u8],
    z_buf: &mut [f32],
    fx: f32,
    fy: f32,
    fz: f32,
    rgb: [u8; 3],
    ao: f32,
    fb: &FaceBasis,
) {
    let fcx = fx + fb.off_x;
    let fcy = fy + fb.off_y;
    let fcz = fz + fb.off_z;
    let px0 = ((fcx - fb.half_x - 0.5).ceil() as i32).max(0);
    let px1 = ((fcx + fb.half_x - 0.5).floor() as i32).min((PORTRAIT_W as i32) - 1);
    let py0 = ((fcy - fb.half_y - 0.5).ceil() as i32).max(0);
    let py1 = ((fcy + fb.half_y - 0.5).floor() as i32).min((PORTRAIT_H as i32) - 1);
    if px0 > px1 || py0 > py1 {
        return;
    }

    let r = (rgb[0] as f32 * fb.light[0] * ao).min(255.0) as u8;
    let g = (rgb[1] as f32 * fb.light[1] * ao).min(255.0) as u8;
    let b = (rgb[2] as f32 * fb.light[2] * ao).min(255.0) as u8;

    for py in py0..=py1 {
        let dy = (py as f32 + 0.5) - fcy;
        let row = py as usize * PORTRAIT_W;
        for px in px0..=px1 {
            let dx = (px as f32 + 0.5) - fcx;
            let u = dx * fb.inv00 + dy * fb.inv01;
            if u.abs() > 0.505 {
                continue;
            }
            let v = dx * fb.inv10 + dy * fb.inv11;
            if v.abs() > 0.505 {
                continue;
            }
            let z = fcz + u * fb.dz_u + v * fb.dz_v;
            let idx = row + px as usize;
            if z > z_buf[idx] {
                z_buf[idx] = z;
                let p4 = idx * 4;
                rgba_buf[p4] = r;
                rgba_buf[p4 + 1] = g;
                rgba_buf[p4 + 2] = b;
                rgba_buf[p4 + 3] = 255;
            }
        }
    }
}

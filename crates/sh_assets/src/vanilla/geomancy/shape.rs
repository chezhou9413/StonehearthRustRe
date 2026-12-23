use crate::i18n as lang;
use std::{collections::BTreeMap, sync::Arc};

use glam::{IVec3, Vec3};

use super::Geomancy;
use crate::defs::ResourceCatalog;
use crate::error::{AssetError, Result};
use crate::vanilla::{fixtures::rotate, landmarks::Landmarks};

//按材质分组的局部格用于施法和预览。实体单独记录，避免把出水石误画成普通岩石。
#[derive(Debug, serde::Serialize)]
pub struct TerrainShape {
    pub layers: Vec<TerrainLayer>,
    pub markers: Vec<(IVec3, [u8; 3])>,
}

//地形材质决定开挖和通行，画刷彩色体素在原生材质上保留独立外观。
#[derive(Debug, serde::Serialize)]
pub struct TerrainLayer {
    pub tag: String,
    pub color: Option<[u8; 3]>,
    pub cells: Vec<IVec3>,
}

//直接读取非透明体素的实际范围，空白边距不影响落点。
fn read_brush(data: &Landmarks, path: &str, scale: f32, translation: IVec3, rotation: i32)
    -> Result<BTreeMap<[i32; 3], [u8; 3]>> {
    let model = data.brush(path)?;
    let mut points = Vec::new();
    let (mut lo, mut hi) = (IVec3::MAX, IVec3::MIN);
    for m in &model.matrices {
        let [w, h, _] = m.size;
        for (i, &[r, g, b, a]) in m.voxels.iter().enumerate() {
            if a == 0 { continue; }
            let n = i as u32;
            let p = m.pos + IVec3::new((n % w) as i32, (n / w % h) as i32, (n / w / h) as i32);
            lo = lo.min(p);
            hi = hi.max(p + IVec3::ONE);
            points.push((p, [r, g, b]));
        }
    }
    if points.is_empty() || !scale.is_finite() || scale <= 0.0 || rotation % 90 != 0 {
        return Err(AssetError::Definition(lang::trf("assets.vanilla.landmark_vivo_zoom_rotation", &[format_args!("{path}")])));
    }
    let mid = ((lo + hi).as_vec3() * 0.5).floor().as_ivec3();
    let offset = ((translation + IVec3::Y * mid.y).as_vec3() * scale).floor().as_ivec3();
    let mut cells = BTreeMap::new();
    for (p, color) in points {
        let q = (((p - mid).as_vec3() + Vec3::splat(0.5)) * scale).floor();
        let pos = offset + rotate(q, rotation).as_ivec3();
        cells.insert(pos.to_array(), color);
    }
    Ok(cells)
}

impl TerrainShape {
    //放置原点在格心，与家具碰撞盒绕同一竖轴转向。
    pub fn turn(p: IVec3, degrees: i32) -> IVec3 {
        rotate(p.as_vec3(), degrees).as_ivec3()
    }

    //形状中的空洞、挖除格和地下部分都参与范围计算。
    pub fn cells(&self) -> impl Iterator<Item = IVec3> + '_ {
        self.layers.iter().flat_map(|layer| layer.cells.iter().copied())
    }

    //脚下不能被挖空或改为水体。地标的空洞和离头顶足够远的格子不要求让路。
    pub fn conflicts_with_stand(&self, feet: IVec3, clearance: i32) -> bool {
        self.layers.iter().any(|layer| {
            let contains = |p: IVec3| layer.cells.binary_search_by_key(&p.to_array(), |v| v.to_array()).is_ok();
            if matches!(layer.tag.as_str(), "null" | "color_water" | "color_water_lowered")
                && contains(feet - IVec3::Y) { return true; }
            layer.tag != "null" && (0..clearance).any(|dy| contains(feet + IVec3::Y * dy))
        }) || self.markers.iter().any(|&(p, _)| p.x == feet.x && p.z == feet.z
            && (feet.y..feet.y + clearance).contains(&p.y))
    }

    //颜色先查地形表，再用遮罩确定彩色体素的底材。
    pub fn compile(effect: &Geomancy, data: &Landmarks) -> Result<Self> {
        let mut groups = BTreeMap::<(&str, Option<[u8; 3]>), Vec<IVec3>>::new();
        let mut markers = Vec::new();
        match effect {
            Geomancy::Block { tag, size } => {
                if size.min_element() <= 0 {
                    return Err(AssetError::Definition(lang::trf("assets.vanilla.size_call_plot_invalid", &[format_args!("{size}")])));
                }
                let lo = IVec3::new(-size.x / 2, 0, -size.z / 2);
                let cells = groups.entry((tag.as_deref().unwrap_or("color_mimic_tag"), None)).or_default();
                //与地标画刷的有序坐标保持一致，施法时可直接二分查找。
                for x in 0..size.x {
                    for y in 0..size.y {
                        for z in 0..size.z { cells.push(lo + IVec3::new(x, y, z)); }
                    }
                }
            }
            Geomancy::Landmark { brush, mask, scale, translation, rotation } => {
                let read = |path: &str| read_brush(data, path, *scale, *translation, *rotation);
                let mask = mask.as_deref().map(read).transpose()?;
                let palette = data.palettes.get(brush);
                let lookup = |c: &[u8; 3]| palette.and_then(|p| p.get(c)).copied()
                    .or_else(|| (!data.local_colors.contains(c)).then_some(*c));
                for (pos, source) in read(brush)? {
                    let rgb = lookup(&source);
                    let p = IVec3::from_array(pos);
                    let layer = if let Some(rgb) = rgb && let Some(entity) = data.entities.get(&rgb) {
                        markers.push((p, rgb));
                        (entity.tag, None)
                    } else if let Some(tag) = rgb.and_then(|c| data.terrain_tags.get(&c)) {
                        (tag.as_str(), None)
                    } else {
                        let tag = mask.as_ref().and_then(|m| m.get(&pos))
                            .and_then(lookup).and_then(|color| data.terrain_tags.get(&color)).map_or("dirt", String::as_str);
                        (tag, Some(source))
                    };
                    groups.entry(layer).or_default().push(p);
                }
            }
            _ => unreachable!(),
        }
        let layers = groups.into_iter().map(|((tag, color), cells)| TerrainLayer { tag: tag.to_owned(), color, cells }).collect();
        Ok(Self { layers, markers })
    }
}

//目录构建前只解码一次。地面以下的格子会改造地形，预览选址时只检查地面以上的空间。
pub(crate) fn compile_shapes(resources: &mut ResourceCatalog, data: &Landmarks) -> Result<()> {
    for node in &mut resources.settlement_events {
        if let crate::settlement_events::EventAction::Outpost { landmark: Some(spec), .. } = &mut node.action {
            let effect = Geomancy::Landmark { brush: spec.brush.clone(), mask: spec.mask.clone(),
                translation: spec.translation.into(), scale: 1.0, rotation: 0 };
            spec.shape = Some(Arc::new(TerrainShape::compile(&effect, data)?));
        }
    }
    for item in &mut resources.items {
        let meta = &mut item.meta;
        let Some(effect @ (Geomancy::Block { .. } | Geomancy::Landmark { .. })) = &meta.geomancy else { continue };
        let Some(spec) = meta.furniture.as_mut() else { continue; };
        let shape = TerrainShape::compile(effect, data)?;
        let (mut lo, mut hi) = (IVec3::MAX, IVec3::MIN);
        for p in shape.cells() {
            lo = lo.min(p);
            hi = hi.max(p + IVec3::ONE);
        }
        lo.y = lo.y.max(0);
        hi.y = hi.y.max(lo.y + 1);
        spec.blocks_walk = false;
        spec.region_origin = Vec3::new(0.5, 0.0, 0.5);
        spec.regions = crate::vanilla::items::FixtureRegions::Boxes(vec![(lo.as_vec3(), hi.as_vec3())]);
        spec.collision_min = lo;
        spec.collision_max = hi;
        spec.footprint = hi - lo;
        meta.terrain_shape = Some(Arc::new(shape));
    }
    Ok(())
}

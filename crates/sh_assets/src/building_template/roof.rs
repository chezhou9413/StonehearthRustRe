use crate::i18n as lang;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glam::{IVec2, IVec3};

use super::{BrushCache, design::RoofConfig, parse_hex_color};
use crate::color_map::srgb_to_linear;
use crate::error::{AssetError, Result};
use crate::qb::{QbMatrix, QbModel};

//矩阵按名称分区。不同材质的矩阵顺序并不相同，最后四块专供凹角。
const NAMES: [&str; 13] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "1c", "3c", "7c", "9c"];
const DIRS: [IVec2; 4] = [IVec2::NEG_X, IVec2::X, IVec2::NEG_Y, IVec2::Y];

#[derive(Clone, Debug)]
pub(super) struct RoofGrid {
    model: Arc<QbModel>,
    slots: [Option<usize>; 13],
    border: [i32; 4],
}

impl RoofGrid {
    //只在读取画刷时解析编号与边带宽度，绘制一整片屋面时直接索引。
    pub(super) fn load(uri: &str, model: Arc<QbModel>) -> Result<Self> {
        let mut slots = [None; 13];
        for (i, m) in model.matrices.iter().enumerate() {
            let Some(slot) = NAMES.iter().position(|&n| n == m.name) else { continue };
            if slots[slot].replace(i).is_some() || m.size.contains(&0) {
                return Err(AssetError::Definition(lang::trf("assets.building_template.house_brush_other_organiser_repeat", &[format_args!("{uri}"), format_args!("{}", m.name)])));
            }
        }
        for (i, slot) in slots[..9].iter().enumerate() {
            if slot.is_none() { return Err(AssetError::Definition(lang::trf("assets.building_template.house_brush_missing_matrix", &[format_args!("{uri}"), format_args!("{}", NAMES[i])]))); }
        }
        let width = |i: usize, axis: usize| model.matrices[slots[i].unwrap()].size[axis] as i32;
        let border = [width(3, 0), width(5, 0), width(1, 2), width(7, 2)];
        Ok(Self { model, slots, border })
    }

    //按编号生成联机摘要，包含透明格及每个高度的颜色。
    pub(super) fn data(&self) -> impl serde::Serialize + '_ {
        self.slots.map(|slot| slot.map(|i| {
            let m = &self.model.matrices[i];
            (m.size, &m.voxels)
        }))
    }

    //单格涂色只取中心图案的顶面，镂空处保留原有涂料。
    pub(super) fn paint(&self, x: i32, z: i32) -> Option<[f32; 3]> {
        let m = &self.model.matrices[self.slots[4].unwrap()];
        let u = x.rem_euclid(m.size[0] as i32) as u32;
        let v = z.rem_euclid(m.size[2] as i32) as u32;
        (0..m.size[1]).rev().find_map(|y| {
            let [r, g, b, alpha] = m.get(u, y, v);
            (alpha != 0).then(|| srgb_to_linear([r, g, b]))
        })
    }

    //两侧边带相遇时由距离较短的一边接管，中央区域按画刷尺寸循环。
    fn sample(&self, uv: IVec2, dist: [i32; 4], inside: impl Fn(IVec2) -> bool)
        -> (&QbMatrix, u32, u32) {
        let side = |axis: usize| {
            let a = axis * 2;
            let b = a + 1;
            if dist[a] < self.border[a] && (dist[b] >= self.border[b] || dist[a] <= dist[b]) { 0 }
            else if dist[b] < self.border[b] { 2 } else { 1 }
        };
        let (x, z) = (side(0), side(1));
        let mut index = x + 3 * z;
        let mut corner = None;
        if dist.iter().all(|d| *d > 0) {
            for (i, d) in [IVec2::NEG_ONE, IVec2::new(1, -1), IVec2::new(-1, 1), IVec2::ONE].into_iter().enumerate() {
                if self.slots[9 + i].is_some() && !inside(d) {
                    index = 9 + i;
                    corner = Some(d);
                    break;
                }
            }
        }
        let m = &self.model.matrices[self.slots[index].unwrap()];
        let coordinate = |axis: usize, side, len: u32| {
            if let Some(d) = corner { return if d[axis] < 0 { 0 } else { len - 1 }; }
            let p = match side {
                0 => dist[axis * 2],
                2 => len as i32 - 1 - dist[axis * 2 + 1],
                _ => uv[axis],
            };
            p.rem_euclid(len as i32) as u32
        };
        (m, coordinate(0, x, m.size[0]), coordinate(1, z, m.size[2]))
    }
}

//平面坐标沿用调用者的空间，高度相对屋顶起点。瓦面高度同时用于裁切山墙。
#[derive(Default)]
pub struct RoofSurface {
    pub tiles: Vec<(IVec3, [f32; 3])>,
    pub rise: HashMap<IVec2, i32>,
}

impl RoofConfig {
    //从墙线沿四个方向分别伸出挑檐，保留内凹的轮廓。
    pub fn footprint<'a>(&self, cells: &'a HashSet<IVec2>) -> impl Iterator<Item = IVec2> + 'a {
        let [left, right, back, front] = self.overhang;
        cells.iter().flat_map(move |&p| (-left..=right).flat_map(move |x|
            (-back..=front).map(move |z| p + IVec2::new(x, z))))
    }
}

//把旋转后的建筑投回画刷坐标，使梁条、垛口和花纹始终随建筑转动。
fn axis(turns: u8) -> IVec2 {
    [IVec2::X, IVec2::NEG_Y, IVec2::NEG_X, IVec2::Y][usize::from(turns % 4)]
}

impl BrushCache {
    //预设模板和手绘草图共用九宫格。限高是屋脊相对檐口的高度，包含最后一级。
    pub fn roof_surface(&self, brush: &str, cfg: &RoofConfig, turns: u8, cells: &HashSet<IVec2>) -> RoofSurface {
        let mut surface = RoofSurface::default();
        let grid = self.roof_grids.get(brush);
        let solid = parse_hex_color(brush);
        if grid.is_none() && solid.is_none() {
            log::error!("{}", lang::trf("assets.building_template.house_brush_loaded_data_nine", &[format_args!("{brush}")]));
            return surface;
        }
        let cover: HashSet<_> = cfg.footprint(cells).collect();
        let flat = self.flat_roofs.contains(brush) || cfg.max_height == 0;
        let slopes = [cfg.slope_left, cfg.slope_right, cfg.slope_back, cfg.slope_front];
        let slope = cfg.slope.max(1);
        let max_run = if flat { 0 } else { cfg.max_height.saturating_mul(slope) };
        let border = grid.map_or(1, |g| *g.border.iter().max().unwrap());
        let u = axis(turns);
        let v = IVec2::new(-u.y, u.x);
        let projected = |p: IVec2| IVec2::new(p.dot(u), p.dot(v));
        let (lo, hi) = cover.iter().fold((IVec2::MAX, IVec2::MIN), |(a, b), &p| (a.min(projected(p)), b.max(projected(p))));
        for &p in &cover {
            //每个方向只扫描到当前画刷边带或坡高需要的最远一格。
            let mut dist = [0; 4];
            let mut run = [i32::MAX; 4];
            for (i, d) in DIRS.into_iter().enumerate() {
                let limit = if slopes[i] { border.max(max_run) } else { border };
                while dist[i] < limit && cover.contains(&(p + d * (dist[i] + 1))) { dist[i] += 1; }
                if slopes[i] { run[i] = dist[i]; }
            }
            let run_x = run[0].min(run[1]);
            let run_z = run[2].min(run[3]);
            let rise = if flat || run_x.min(run_z) == i32::MAX { 0 }
                else { (run_x.min(run_z) / slope).min(cfg.max_height) + cfg.y_offset };
            surface.rise.insert(p, rise);
            let pos = IVec3::new(p.x, rise, p.y);
            if let Some(color) = solid {
                surface.tiles.push((pos, color));
                continue;
            }
            let grid = grid.unwrap();
            //坡面朝左右时，瓦纹沿进深延伸。平顶的梁和垛口只随整栋旋转。
            let across = !flat && if u.x != 0 { run_x < run_z } else { run_z < run_x };
            let (a, b, uv) = if across {
                (-v, u, IVec2::new(hi.y - p.dot(v), p.dot(u) - lo.x))
            } else { (u, v, projected(p) - lo) };
            let along = |d: IVec2| dist[match (d.x, d.y) { (-1, _) => 0, (1, _) => 1, (_, -1) => 2, _ => 3 }];
            let (m, x, z) = grid.sample(uv, [along(-a), along(a), along(-b), along(b)],
                |d| cover.contains(&(p + a * d.x + b * d.y)));
            for y in 0..m.size[1] {
                let [r, g, b, alpha] = m.get(x, y, z);
                if alpha != 0 { surface.tiles.push((pos + IVec3::Y * y as i32, srgb_to_linear([r, g, b]))); }
            }
        }
        surface
    }
}

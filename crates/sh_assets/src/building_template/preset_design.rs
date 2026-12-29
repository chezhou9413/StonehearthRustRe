use crate::i18n as lang;
use std::collections::{BTreeSet, HashMap, HashSet};

use glam::{IVec2, IVec3};
use serde_json::{Map, Value};

use super::design::{Design, DraftVoxel, Part, Wall};
use super::{BuildVoxelKind as Kind, VoxelMap, parse_boxes, parse_ivec3, parse_point2_xz, point_in_polygon_xz,
    unpack_tag_bgr_linear};

//模板的 masks 指向遮住自身的构件。被遮挡者先写格子，施工编号仍用原索引。
pub(super) fn layers<'a>(data: &'a Map<String, Value>, name: &str) -> Option<Vec<(usize, &'a Value)>> {
    let indices: HashMap<_, _> = data.keys().enumerate().map(|(i, bid)| (bid.as_str(), i)).collect();
    let parts: Vec<_> = data.values().collect();
    let mut above = vec![Vec::new(); parts.len()];
    let mut pending = vec![0usize; parts.len()];
    let structural = |v: &Value| v["removed"] != true && v["__classname"] != "stonehearth:FixtureData";
    for (i, part) in parts.iter().enumerate() {
        if !structural(part) { continue; }
        let Some(masks) = part["masks"].as_object() else { continue };
        for bid in masks.keys() {
            let Some(&other) = indices.get(bid.as_str()) else { continue };
            if !structural(parts[other]) { continue; }
            above[i].push(other);
            pending[other] += 1;
        }
    }
    //同一层没有遮挡关系的构件维持原顺序，门窗切口统一在所有墙面完成后处理。
    let mut ready: BTreeSet<_> = (0..parts.len()).filter(|&i| pending[i] == 0).collect();
    let mut ordered = Vec::with_capacity(parts.len());
    while let Some(i) = ready.pop_first() {
        ordered.push((i, parts[i]));
        for &j in &above[i] {
            pending[j] -= 1;
            if pending[j] == 0 { ready.insert(j); }
        }
    }
    if ordered.len() != parts.len() {
        let blocked: Vec<_> = data.keys().enumerate().filter_map(|(i, bid)| (pending[i] > 0).then_some(bid)).collect();
        log::error!("{}", lang::trf("assets.building_template.templates_components_block_relationship_loop", &[format_args!("{name}"), format_args!("{blocked:?}")]));
        return None;
    }
    Some(ordered)
}

//门窗切口相对配件，配件则相对所属房间。保留被切去的墙格以便取下配件时回填。
pub(super) struct PresetDesign {
    pub plan: Design,
    pub cuts: HashSet<IVec3>,
    pub next_wall: u32,
    colors: HashMap<(u32, IVec3), u32>,
}

impl PresetDesign {
    //切口已经按配件的最终方向旋转过。
    pub fn new(data: &Map<String, Value>, origins: &HashMap<i64, IVec3>) -> Self {
        let mut cuts = HashSet::new();
        for f in data.values().filter(|f| f["__classname"] == "stonehearth:FixtureData" && f["removed"] != true) {
            if crate::vanilla::fixtures::wall_rotation(parse_ivec3(f.get("direction"))).is_none() { continue; }
            let Some(owner) = f["owner_bid"].as_i64().and_then(|bid| origins.get(&bid)) else { continue };
            let p = *owner + parse_ivec3(f.get("origin"));
            for (lo, hi) in parse_boxes(f.get("cutter")) {
                each_cell(lo, hi, |d| { cuts.insert(p + d); });
            }
        }
        Self { plan: Design::default(), cuts, next_wall: data.len() as u32, colors: HashMap::new() }
    }

    //按施工编号记录默认画刷，单独涂过的区域在所有遮挡处理完成后覆盖。
    pub fn part(&mut self, id: u32, owner: u32, val: &Value, origin: IVec3, brush: &str, column: &str) {
        self.plan.parts.insert(id, Part { owner, brush: brush.into(), column: column.into() });
        if let Some(regions) = val["color_region"].as_array() {
            for r in regions {
                let Some(tag) = r["tag"].as_u64() else { continue };
                each_cell(parse_ivec3(r.get("min")), parse_ivec3(r.get("max")), |p| {
                    self.colors.insert((id, origin + p), tag as u32);
                });
            }
        }
    }

    //楼板格心在多边形内才归入房间，凹口和共墙处不会向旁边多占一列。
    pub fn room(&mut self, owner: u32, val: &Value, origin: IVec3, floor: &str) {
        self.part(owner, owner, val, origin, floor, "");
        let Some(vertices) = val["perimeter"].as_array() else { return };
        let polygon: Vec<_> = vertices.iter().map(|p| parse_point2_xz(Some(p))).collect();
        let lo = polygon.iter().copied().fold(IVec3::MAX, IVec3::min);
        let hi = polygon.iter().copied().fold(IVec3::MIN, IVec3::max);
        for z in lo.z..hi.z {
            for x in lo.x..hi.x {
                if point_in_polygon_xz(x as f32 + 0.5, z as f32 + 0.5, &polygon) {
                    self.plan.tiles.push((origin + IVec3::new(x, 1, z), owner));
                }
            }
        }
    }

    //墙脚标高包含楼板上方的偏移。山墙由屋顶自己控制，不进入房间墙线。
    pub fn wall(&mut self, id: u32, owner: u32, val: &Value, origin: IVec3, base: i32, gable: bool) {
        let brush = val["brush"].as_str().unwrap_or("");
        let column = val["column_brush"].as_str().unwrap_or("#332B1F");
        self.part(id, owner, val, origin, brush, column);
        if gable { return; }
        let a = parse_point2_xz(val.get("p1")) + origin + IVec3::Y * base;
        let b = parse_point2_xz(val.get("p2")) + origin + IVec3::Y * base;
        self.plan.walls.push(Wall {
            a: a.min(b), b: a.max(b), normal: parse_ivec3(val.get("normal")),
            view_normal: None,
            owner, peer: None, peer_side: None, free: id == owner, height: val["height"].as_i64().unwrap_or(5) as i32,
            brush: brush.into(), column: column.into(),
        });
    }

    //只合并同一层上法线相反的重叠区间，两端伸出的部分仍是各自的外墙。
    fn shared_walls(&mut self) {
        let mut keys = HashMap::<(IVec3, IVec3), usize>::new();
        let mut walls: Vec<Wall> = Vec::new();
        for w in &self.plan.walls {
            if w.free || w.a == w.b {
                walls.push(w.clone());
                continue;
            }
            let mut points = vec![w.a, w.b];
            for other in &self.plan.walls {
                if other.free || other.a.y != w.a.y || other.owner == w.owner || other.normal != -w.normal { continue; }
                for p in [other.a, other.b] {
                    if p != w.a && p != w.b && w.contains(p) { points.push(p); }
                }
            }
            points.sort_unstable_by_key(|p| p.dot(w.step()));
            points.dedup();
            for edge in points.windows(2) {
                let part = Wall { a: edge[0], b: edge[1], ..w.clone() };
                if let Some(&i) = keys.get(&(part.a, part.b))
                    && walls[i].normal == -part.normal && walls[i].owner != part.owner
                {
                    walls[i].join(part);
                } else {
                    keys.insert((part.a, part.b), walls.len());
                    walls.push(part);
                }
            }
        }
        self.plan.walls = walls;
    }

    //从施工格中分出门窗背后的原墙。涂色和开口随蓝图一起归一化。
    pub fn finish(mut self, out: &mut VoxelMap, sunk: bool) -> Option<Design> {
        self.shared_walls();
        let mut edits = HashMap::new();
        for ((id, p), tag) in self.colors {
            if let Some(v) = out.get_mut(&p).filter(|v| v.4 == id) {
                v.0 = unpack_tag_bgr_linear(tag);
                edits.insert(p, format!("#{:02X}{:02X}{:02X}", tag & 255, (tag >> 8) & 255, (tag >> 16) & 255));
            }
        }
        for p in self.cuts {
            let Some((color, kind, mat, wall, id)) = out.remove(&p) else { continue };
            let part = &self.plan.parts[&id];
            let brush = edits.remove(&p).unwrap_or_else(|| part.brush_for(kind).to_owned());
            self.plan.portal_fill.push((p, DraftVoxel { color, kind, mat, wall, structure: part.owner, brush }));
            if let Some(r) = self.plan.roofs.iter_mut().find(|r| r.structure == part.owner) {
                r.wall_edits.push((p, None));
            }
        }
        for (p, brush) in edits {
            let (color, kind, mat, wall, id) = out[&p];
            let structure = self.plan.parts[&id].owner;
            if let Some(r) = self.plan.roofs.iter_mut().find(|r| r.structure == structure) {
                let v = DraftVoxel { structure, color, kind, mat, wall, brush: brush.clone() };
                if kind == Kind::Roof && !(r.cfg.style == super::design::RoofStyle::Flat && p.y > r.y) {
                    r.edits.push((IVec2::new(p.x, p.z), Some(v)));
                }
                else { r.wall_edits.push((p, Some(v))); }
            }
            self.plan.brush_edits.push((p, brush));
        }
        let origin = out.keys().copied().reduce(IVec3::min)?;
        self.plan.ground = origin.y - i32::from(!sunk);
        self.plan.transform(0, -origin);
        Some(self.plan)
    }
}

//区域盒不包含上界。
fn each_cell(lo: IVec3, hi: IVec3, mut visit: impl FnMut(IVec3)) {
    for y in lo.y..hi.y {
        for z in lo.z..hi.z {
            for x in lo.x..hi.x { visit(IVec3::new(x, y, z)); }
        }
    }
}

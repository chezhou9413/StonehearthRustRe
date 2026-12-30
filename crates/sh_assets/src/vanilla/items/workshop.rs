use super::{collision_regions, region_bounds, extract_vec3};
use glam::{IVec3, Vec3};
use serde_json::Value;

//工位的操作区域、台面落点及设备自身的动作和声音。
#[derive(Debug, Clone)]
pub struct WorkshopSpec {
    pub job_alias: String,
    pub placement_arrow_degrees: i32,
    pub step_over_rim: bool,
    //工作台制作时间修正：0.9 表示同样配方只花 90% 工时，1.0 为无加成。
    pub crafting_time_modifier: f32,
    //保留相邻区域的分组，只有恰好两格宽的区域需要居中。
    pub stands: Vec<Vec<IVec3>>,
    pub drop_offset: Option<Vec3>,
    pub idle_effect: Option<String>,
    pub work_effect: Option<String>,
    pub animation_table: Option<String>,
}

impl WorkshopSpec {
    //实体与预览形态合并之后，效果和骨架路径已包含所属资源包名。
    pub(super) fn read(doc: &Value, collision: (IVec3, IVec3)) -> Option<Self> {
        let c = &doc["components"];
        let workshop = &c["stonehearth:workshop"];
        let destination = &c["destination"];
        let center = destination["adjacency_flags"].as_array().is_some_and(|s| s.iter().any(|v| v == "center"));
        let path = |v: &Value| v.as_str().map(|s| s.trim_start_matches('/').to_owned());
        Some(Self {
            job_alias: workshop["job_alias"].as_str()?.to_owned(),
            //非对称设备保留风箱等部件的真实占位，单独标明箭头方向。
            placement_arrow_degrees: c["mob"]["placement_arrow_degrees"].as_i64().map_or_else(|| {
                if destination["adjacency_flags"].as_array().is_some_and(|sides|
                    sides.iter().any(|v| v == "back") && !sides.iter().any(|v| v == "front")) { 180 } else { 0 }
            }, |degrees| degrees as i32),
            //踩踏桶要跨过一格高的桶沿，普通工位的台面仍然禁止通行。
            step_over_rim: center && collision.0.y == 0 && collision.1.y == 1,
            stands: work_positions(destination, collision, center),
            crafting_time_modifier: workshop["crafting_time_modifier"].as_f64()
                .filter(|v| v.is_finite() && *v > 0.0).map_or(1.0, |v| v as f32),
            drop_offset: extract_vec3(doc.pointer("/entity_data/stonehearth:table/drop_offset")),
            //燃料驱动的工位把待机动作放在消耗组件里，预览和实际摆放共用这条轨道。
            idle_effect: path(&c["effect_list"]["default"]).or_else(|| {
                c.as_object()?.values().find_map(|component| path(&component["fuel_settings"]["fuel_effect"]))
            }),
            work_effect: path(&workshop["workshop_effect"]),
            animation_table: path(&c["render_info"]["animation_table"]),
        })
    }
}

//明确指定的相邻区优先，中心站位只取实际操作区域，不填平区域之间的空隙。
fn work_positions(destination: &Value, collision: (IVec3, IVec3), center: bool) -> Vec<Vec<IVec3>> {
    let mut cells = Vec::new();
    let adjacent = destination["adjacent"].is_array();
    let regions = collision_regions(destination.get(if adjacent { "adjacent" } else { "region" }));
    if adjacent || center {
        for &(min, max) in &regions {
            cells.push((min.x..max.x).flat_map(|x| (min.z..max.z).map(move |z| IVec3::new(x, min.y, z))).collect());
        }
        if adjacent { return cells; }
    }
    let (min, max) = region_bounds(&regions).unwrap_or(collision);
    let allows = |side: &str| destination["adjacency_flags"].as_array()
        .is_none_or(|sides| sides.iter().any(|v| v == side));
    for (side, z) in [("front", min.z - 1), ("back", max.z)] {
        if allows(side) {
            cells.push((min.x..max.x).map(|x| IVec3::new(x, min.y, z)).collect());
        }
    }
    for (side, x) in [("left", min.x - 1), ("right", max.x)] {
        if allows(side) {
            cells.push((min.z..max.z).map(|z| IVec3::new(x, min.y, z)).collect());
        }
    }
    cells
}

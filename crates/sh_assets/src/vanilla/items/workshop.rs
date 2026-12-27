use super::{extract_ivec3, collision_regions, region_bounds, extract_vec3};
use glam::{IVec3, Vec3};
use serde_json::Value;

//工位的操作区域、台面落点及设备自身的动作和声音。
#[derive(Debug, Clone)]
pub struct WorkshopSpec {
    pub job_alias: String,
    pub work_from_back: bool,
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
        let path = |v: &Value| v.as_str().map(|s| s.trim_start_matches('/').to_owned());
        Some(Self {
            job_alias: workshop["job_alias"].as_str()?.to_owned(),
            //只有背面开放而正面封闭的工位用工作侧标注朝向。
            work_from_back: c["destination"]["adjacency_flags"].as_array().is_some_and(|sides|
                sides.iter().any(|v| v == "back") && !sides.iter().any(|v| v == "front")),
            stands: work_positions(&c["destination"], collision),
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

//陶窑等设备直接指定站位，其余按允许的朝向沿操作区外缘取格。
fn work_positions(destination: &Value, collision: (IVec3, IVec3)) -> Vec<Vec<IVec3>> {
    let mut cells = Vec::new();
    if let Some(regions) = destination["adjacent"].as_array() {
        for r in regions {
            let (Some(min), Some(max)) = (extract_ivec3(r.get("min")), extract_ivec3(r.get("max"))) else { continue };
            let mut region = Vec::new();
            for x in min.x..max.x {
                for z in min.z..max.z {
                    region.push(IVec3::new(x, min.y, z));
                }
            }
            cells.push(region);
        }
        return cells;
    }
    let (min, max) = region_bounds(&collision_regions(destination.get("region"))).unwrap_or(collision);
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

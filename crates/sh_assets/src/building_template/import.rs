use super::{BrushCache, CompiledBlueprint, compile_building2_template, parse_hex_color, resolve_template_i18n};
use crate::{AssetDatabase, i18n as lang};
use glam::IVec3;
use serde_json::Value;

//原版玩家图纸以自定义名为准，未命名的图纸仍可按文件名辨认。
pub fn player_template_name(doc: &Value, stem: &str) -> Result<String, String> {
    if doc.get("root").is_some() && doc.get("data").is_none() {
        return Err(lang::tr("ui.build_templates.import_legacy").into());
    }
    let header = &doc["header"];
    if !header.is_object() || !doc["data"].as_object().is_some_and(|data| !data.is_empty()) {
        return Err(invalid());
    }
    Ok(["custom_name", "display_name", "name"].iter()
        .filter_map(|&key| header[key].as_str().map(str::trim)).find(|s| !s.is_empty())
        .map(resolve_template_i18n).unwrap_or_else(|| stem.to_owned()))
}

//只编译玩家选中的结构。原版的截图路径、资源挂载和施工进度都不随图纸导入。
pub fn import_player_template(
    assets: &AssetDatabase, brushes: &mut BrushCache, doc: &Value, id: &str, name: &str,
) -> Result<CompiledBlueprint, String> {
    let data = doc["data"].as_object().ok_or_else(invalid)?;
    let mut budget = 1_000_000;
    for part in data.values().filter(|p| p["removed"] != true) {
        let class = part["__classname"].as_str().ok_or_else(invalid)?;
        match class {
            "stonehearth:RoomData" | "stonehearth:WallData" | "stonehearth:StairsData" |
            "stonehearth:BlocksData" | "stonehearth:RoadData" => {}
            "stonehearth:RoofData" => {
                let brush = part["roof_brush"].as_str().ok_or_else(invalid)?;
                if parse_hex_color(brush).is_none() && !brushes.roof_grids.contains_key(brush) {
                    return Err(lang::trf("ui.build_templates.import_missing", &[format_args!("{brush}")]));
                }
            }
            "stonehearth:FixtureData" => {
                let uri = part["uri"].as_str().ok_or_else(invalid)?;
                if assets.resources.find(uri).is_none() {
                    return Err(lang::trf("ui.build_templates.import_missing", &[format_args!("{uri}")]));
                }
                if let Some(owner) = part["owner_bid"].as_i64()
                    && owner > 0 && !data.contains_key(&owner.to_string()) { return Err(invalid()); }
            }
            _ => return Err(lang::trf("ui.build_templates.import_unknown", &[format_args!("{class}")])),
        }
        check_geometry(part, &mut budget)?;
        if class == "stonehearth:RoofData" {
            if !part["perimeter"].is_array() { return Err(invalid()); }
            check_boxes(&part["wall_map"]["total_mask"], &mut budget)?;
        }
        if let Some(walls) = part["wall_map"]["lookup"].as_object() {
            for wall in walls.values().filter_map(Value::as_array).flatten().filter(|w| w["removed"] != true) {
                check_geometry(wall, &mut budget)?;
            }
        }
    }
    compile_building2_template(&assets.vfs, &assets.registry, brushes, id, name, None, doc, &assets.resources)
        .ok_or_else(invalid)
}

//原版的二维顶点把地面第二轴记为 y。先检查数值范围再参与坐标和体积运算。
fn point(p: &Value) -> Result<IVec3, String> {
    let axis = |v: &Value| v.as_i64().filter(|n| (-1_000_000..=1_000_000).contains(n))
        .map(|n| n as i32).ok_or_else(invalid);
    Ok(IVec3::new(axis(&p["x"])?, axis(&p["y"])?, if p.get("z").is_some() { axis(&p["z"])? } else { 0 }))
}

//紧凑的区域盒可能展开成大量体素，进入预设编译器以前限制总展开量。
fn spend(budget: &mut i64, count: i64) -> Result<(), String> {
    *budget -= count;
    if *budget < 0 { Err(lang::tr("ui.build_templates.import_large").into()) } else { Ok(()) }
}

//原版空区域保存为空对象，非空区域是上界不包含在内的体素盒列表。
fn check_boxes(region: &Value, budget: &mut i64) -> Result<(), String> {
    if let Some(boxes) = region.as_array() {
        for b in boxes {
            let size = point(&b["max"])? - point(&b["min"])?;
            if size.min_element() <= 0 { return Err(invalid()); }
            spend(budget, i64::from(size.x) * i64::from(size.y) * i64::from(size.z))?;
        }
    }
    Ok(())
}

//墙线、阶梯和屋顶会在编译时展开，分别计算其实际循环范围。
fn check_geometry(part: &Value, budget: &mut i64) -> Result<(), String> {
    if let Some(p) = part.get("origin") { point(p)?; }
    for key in ["blocks", "floor_shape", "shape", "color_region", "cutter"] {
        check_boxes(&part[key], budget)?;
    }
    let options = &part["options"];
    for v in [&part["height"], &part["stride"], &options["slope"], &options["max_height"], &options["y_offset"]] {
        if !v.is_null() && !v.as_i64().is_some_and(|n| (-1024..=1024).contains(&n)) { return Err(invalid()); }
    }
    if part["__classname"] == "stonehearth:StairsData" && point(&part["facing"])?.abs().element_sum() != 1 {
        return Err(invalid());
    }
    if part.get("p1").is_some() {
        let d = (point(&part["p1"])? - point(&part["p2"])?).abs() + IVec3::ONE;
        spend(budget, i64::from(d.x) * i64::from(d.y) * (part["height"].as_i64().unwrap_or(5).max(0) + 1))?;
    }
    if let Some(vertices) = part["perimeter"].as_array() {
        if vertices.len() < 3 { return Err(invalid()); }
        let (mut lo, mut hi) = (IVec3::MAX, IVec3::MIN);
        for vertex in vertices {
            let p = point(vertex)?;
            lo = lo.min(p);
            hi = hi.max(p);
        }
        let size = hi - lo + IVec3::ONE;
        let area = i64::from(size.x) * i64::from(size.y);
        spend(budget, area)?;
        let edge = |key: &str| match options["margin"].get(key) {
            None => Ok(0),
            Some(v) => v.as_i64().filter(|n| (-1024..=1024).contains(n)).map(|n| n.max(0)).ok_or_else(invalid),
        };
        let tiles = (1 + edge("left")? + edge("right")?) * (1 + edge("front")? + edge("back")?);
        if area * vertices.len() as i64 > 32_000_000 || area * tiles > 4_000_000 {
            return Err(lang::tr("ui.build_templates.import_large").into());
        }
    }
    Ok(())
}

//图纸结构不完整时整张拒绝，避免保存只有一部分的房屋。
fn invalid() -> String { lang::tr("ui.build_templates.import_invalid").into() }

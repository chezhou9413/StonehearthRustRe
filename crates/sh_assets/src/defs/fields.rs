use crate::i18n as lang;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::CropDef;
use crate::error::{AssetError, Result};

//作物许可位按 CropId 排列，布局按稳定的定义键编号。
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct FieldLayout {
    #[serde(default)]
    pub key: String,
    pub name: String,
    pub size: FieldSize,
    #[serde(default)]
    pub border: u8,
    pub pattern: Vec<Vec<u8>>,
    #[serde(default)]
    pub allow_disable_harvest: bool,
    #[serde(default = "allow_fertilizing")]
    pub allow_fertilizing: bool,
    #[serde(default)]
    pub default_disable_harvest: bool,
    #[serde(default)]
    pub allowed: Vec<bool>,
}

//普通田垄允许施肥，纯观赏布局可在定义中禁用。
fn allow_fertilizing() -> bool { true }

//空列表表示该轴允许范围内的任意边长。
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct FieldSize {
    pub min: u8,
    pub max: u8,
    #[serde(default)]
    pub valid_x: Vec<u8>,
    #[serde(default)]
    pub valid_y: Vec<u8>,
}

impl FieldLayout {
    //只为声明地表布局的包编译种植矩阵。未指定用途的作物仍可种在普通农田。
    pub(super) fn load(doc: &Value, items: &[CropDef]) -> Result<Vec<Self>> {
        let Some(types) = doc["field_types"].as_object() else { return Ok(Vec::new()) };
        let mut layouts = Vec::new();
        for (key, row) in types {
            if key == "underfarm" { continue; }
            let fail = |why: &str| AssetError::Definition(lang::trf("assets.defs.farm_layout_invalid", &[format_args!("{key}"), format_args!("{why}")]));
            let mut layout: Self = serde_json::from_value(row.clone()).map_err(|e| fail(&e.to_string()))?;
            if layouts.len() > u8::MAX as usize { return Err(fail(lang::tr("assets.defs.more_than_layouts_surface"))); }
            let size = &layout.size;
            if size.min > size.max || u16::from(layout.border) * 2 >= u16::from(size.min)
                || [&size.valid_x, &size.valid_y].iter().any(|list| !list.is_empty() &&
                    (list[0] != size.min || list.last() != Some(&size.max) || list.windows(2).any(|w| w[0] >= w[1])))
            {
                return Err(fail(lang::tr("assets.defs.border_lengths_should_cover_minimum")));
            }
            if layout.pattern.is_empty() || layout.pattern.iter().any(|line| line.is_empty()
                || line.len() != layout.pattern[0].len() || line.iter().any(|v| *v > 2))
            {
                return Err(fail(lang::tr("assets.defs.pattern_should_rectangle")));
            }
            let min = i32::from(size.min);
            if !(0..min).any(|x| (0..min).any(|z| layout.slot(x, z, min, min, false) == 2)) {
                return Err(fail(lang::tr("assets.defs.s_place_grow_smallest_size")));
            }
            layout.key = key.clone();
            layout.allowed = items.iter().map(|crop| {
                let allowed = &doc["crops"][&crop.key]["field_types"];
                allowed == "all" || (allowed.is_null() && key == "farm") || allowed[key] == true
            }).collect();
            if !layout.allowed.contains(&true) { return Err(fail(lang::tr("assets.defs.crops_allowed_sow"))); }
            layouts.push(layout);
        }
        layouts.sort_by(|a, b| (a.key != "farm", &a.key).cmp(&(b.key != "farm", &b.key)));
        Ok(layouts)
    }

    //画框时两轴分别吸附到不超过拖动距离的最大合法尺寸。
    pub fn snap(&self, width: i32, depth: i32, rotated: bool) -> Option<(i32, i32)> {
        let size = &self.size;
        let fit = |n: i32, valid: &[u8]| {
            if n < i32::from(size.min) { return None; }
            if valid.is_empty() { return Some(n.min(i32::from(size.max))); }
            valid.iter().rev().map(|&v| i32::from(v)).find(|&v| v <= n)
        };
        let (x, z) = if rotated { (&size.valid_y, &size.valid_x) } else { (&size.valid_x, &size.valid_y) };
        Some((fit(width, x)?, fit(depth, z)?))
    }

    //以田边内侧为图案原点。0 留空，1 只翻土，2 翻土并播种。
    pub fn slot(&self, x: i32, z: i32, width: i32, depth: i32, rotated: bool) -> u8 {
        let b = i32::from(self.border);
        if x < b || z < b || x >= width - b || z >= depth - b { return 0; }
        let (x, z) = if rotated { (z, width - 1 - x) } else { (x, z) };
        let col = &self.pattern[(x - b) as usize % self.pattern.len()];
        col[(z - b) as usize % col.len()]
    }
}

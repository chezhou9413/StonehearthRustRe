use glam::IVec3;
use serde_json::Value;

use super::constants::parse_duration_hours;
use super::jobs::JobClip;

mod shape;
pub use shape::TerrainShape;
pub(crate) use shape::compile_shapes;

//地术师施法完成才交付召唤石，装配动作长度由骨架上的实际剪辑决定。
#[derive(Debug, Clone, serde::Serialize)]
pub struct CastClips {
    pub male: JobClip,
    pub female: JobClip,
    pub rabbit: JobClip,
}

impl CastClips {
    //人形和兔人分别读取各自的动作轨道。
    pub(crate) fn load(vfs: &crate::vfs::ModVfs, registry: &crate::manifest::ModRegistry) -> crate::error::Result<Self> {
        let effect = |rig: &str| registry.load_merged_json(vfs,
            &format!("stonehearth/data/rigs/entities/{rig}/effects/cast_geomancer.json"));
        let human = effect("humans")?;
        Ok(Self {
            male: JobClip::from_effect(vfs, registry, "humans/animations/male", &human)?,
            female: JobClip::from_effect(vfs, registry, "humans/animations/female", &human)?,
            rabbit: JobClip::from_effect(vfs, registry, "rabbit_biped/animations", &effect("rabbit_biped")?)?,
        })
    }
}

//各类召唤物从实体组件取参数，普通摆件不靠名称猜测行为。
#[derive(Debug, Clone, serde::Serialize)]
pub enum Geomancy {
    Water { rate: f32 },
    Patch { tag: Option<String>, limit: u32, interval_hours: f32 },
    Block { tag: Option<String>, size: IVec3 },
    Landmark { brush: String, mask: Option<String>, scale: f32, translation: IVec3, rotation: i32 },
    Vein { tag: String, count: [u32; 2], length: [u32; 2], radius: i32, lode: [u32; 2] },
}

//原版地标采用以放置点为原点的三轴偏移。
fn axes(v: &Value) -> IVec3 {
    IVec3::from_array(["x", "y", "z"].map(|axis| v[axis].as_i64().unwrap_or(0) as i32))
}

impl Geomancy {
    //部分地标参数定义在摆放预览实体上。
    pub fn read(doc: &Value, ghost: Option<&Value>) -> Option<Self> {
        let c = &doc["components"];
        if let Some(w) = c.get("stonehearth:wet_stone") {
            return Some(Self::Water { rate: w["rate"].as_f64().unwrap_or(1.0) as f32 });
        }
        if let Some(p) = c.get("stonehearth:terrain_patch") {
            return Some(Self::Patch {
                tag: (p["mimic_tag"] != true).then(|| p["terrain_tag"].as_str().unwrap_or("dirt").to_owned()),
                limit: p["max_blocks"].as_u64().unwrap_or(144) as u32,
                interval_hours: p["interval"].as_str().and_then(parse_duration_hours).unwrap_or(20.0 / 3600.0),
            });
        }
        if let Some(ore) = c.get("stonehearth:ore_placement") {
            let opts = &ore["vein_options"];
            let range = |name: &str, lower, upper| [
                opts[format!("{name}_min")].as_u64().unwrap_or(lower) as u32,
                opts[format!("{name}_max")].as_u64().unwrap_or(upper) as u32,
            ];
            return Some(Self::Vein {
                tag: ore["kind"].as_str().unwrap_or("copper_ore").into(),
                count: range("num_veins", 1, 1),
                length: range("vein_length", 44, 72),
                radius: opts["vein_radius"].as_i64().unwrap_or(2) as i32,
                lode: range("mother_lode_radius", 3, 5),
            });
        }
        let path = "/components/stonehearth:landmark/landmark";
        let m = doc.pointer(path).or_else(|| ghost?.pointer(path))?;
        if let Some(brush) = m["brush"].as_str() {
            return Some(Self::Landmark {
                brush: brush.trim_start_matches('/').into(),
                mask: m["brush_mask"].as_str().map(|s| s.trim_start_matches('/').to_owned()),
                scale: m["scale"].as_f64().unwrap_or(1.0) as f32,
                rotation: m["rotation"].as_i64().unwrap_or(0) as i32,
                translation: axes(&m["translation"]),
            });
        }
        Some(Self::Block {
            tag: (m["is_mimic"] != true).then(|| m["tag"].as_str().unwrap_or("dirt").into()),
            size: axes(m.get("size")?),
        })
    }
}

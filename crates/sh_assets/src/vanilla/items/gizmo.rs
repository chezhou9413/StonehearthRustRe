use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::rig::{FRAMES_PER_SECOND, load_animation};
use crate::vanilla::constants::parse_duration_minutes;
use crate::vanilla::jobs::FlightSpec;
use crate::vfs::ModVfs;
use serde_json::Value;

//陷阱状态保留来源物品，游戏时间和移动倍率由各自的状态定义决定。
#[derive(Debug, Clone, serde::Serialize)]
pub struct TrapEffect {
    pub minutes: f32,
    pub speed: f32,
    pub chance: f32,
    pub icon: String,
}

//目录中每种机关只解析一次动作和状态。单个实例仅记录本次动作的目标与开始时间。
#[derive(Debug, Clone, serde::Serialize)]
pub struct SiegeGizmoSpec {
    pub max_uses: u32,
    pub max_health: f32,
    pub work_units: u32,
    pub is_turret: bool,
    pub projectile: Option<FlightSpec>,
    pub range: f32,
    pub trap_reach: f32,
    pub damage: f32,
    pub trigger: f32,
    pub duration: f32,
    pub cooldown: f32,
    pub trap: Option<TrapEffect>,
    pub rig: String,
    pub idle: String,
    pub effect: String,
    pub spent: Option<String>,
    pub rotating: Vec<String>,
    pub attachment: Option<String>,
    pub release_offset: Option<[f32; 3]>,
}

impl SiegeGizmoSpec {
    //沿用物品的放置标签，不按文件名猜测种类。
    pub(super) fn read(vfs: &ModVfs, registry: &ModRegistry, doc: &Value, alias: &str,
        scale: f32, furniture: Option<&super::FurnitureSpec>) -> Result<Option<Self>> {
        let components = &doc["components"];
        let data = &doc["entity_data"];
        let Some(siege) = components.get("stonehearth:siege_weapon") else { return Ok(None) };
        let is_turret = match data["stonehearth:item_placement_limit"]["tag"].as_str() {
            Some("turret") => true,
            Some("trap") => false,
            _ => return Ok(None),
        };
        let invalid = |key: &str| AssetError::Definition(format!("{alias} 的机关定义缺少或无法识别 {key}"));
        let units = |v: &Value, key: &str, initial: u32| -> Result<u32> {
            let Some(value) = v.get(key) else { return Ok(initial) };
            value.as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0).ok_or_else(|| invalid(key))
        };
        let number = |v: &Value, key: &str| v[key].as_f64().map(|x| x as f32)
            .filter(|x| x.is_finite() && *x >= 0.0).ok_or_else(|| invalid(key));
        let max_health = number(&components["stonehearth:attributes"]["max_health"], "value")?;
        let sight = number(&components["sensor_list"]["sensors"]["sight"], "radius")?;
        let item = components["stonehearth:equipment"]["items"][0].as_str().ok_or_else(|| invalid("equipment"))?;
        let gear = registry.load_merged_json(vfs, item)?;
        let info = &gear["entity_data"];
        let stats = &info["stonehearth:combat:weapon_data"];
        let list = if is_turret { "stonehearth:combat:ranged_attacks" } else { "stonehearth:combat:melee_attacks" };
        let action = &info[list][0];
        let name = action["effect"].as_str().ok_or_else(|| invalid(list))?;
        let rig = components["render_info"]["animation_table"].as_str()
            .ok_or_else(|| invalid("animation_table"))?.trim_start_matches('/').to_owned();
        let (folder, _) = rig.rsplit_once('/').ok_or_else(|| invalid("animation_table"))?;
        let idle = components["effect_list"]["default"].as_str().ok_or_else(|| invalid("effect_list"))?
            .trim_start_matches('/').to_owned();
        let effect = format!("{folder}/effects/{name}.json");
        let spent = (!is_turret).then(|| format!("{folder}/effects/used.json"));
        let tracks = registry.load_merged_json(vfs, &effect)?;
        let animation = tracks["tracks"]["animation"]["animation"].as_str().ok_or_else(|| invalid("animation"))?;
        let clip = load_animation(vfs, registry, name, &format!("{folder}/animations/{animation}"))?;
        let duration = clip.duration_sec();
        let trigger = number(action, "active_frame")? / FRAMES_PER_SECOND;
        if duration <= 0.0 || trigger > duration || max_health <= 0.0 { return Err(invalid("active_frame / max_health")); }
        let attachment = tracks["tracks"].as_object().and_then(|tracks| tracks.values()
            .find(|track| track["type"] == "attach_item_effect")).and_then(|track| track["bone"].as_str()).map(str::to_owned);
        //发射帧的局部挂点只采样一次。服务端和客户端使用相同的家具原点与缩放。
        let release_offset = if let Some(bone) = &attachment {
            let pose = clip.sample_bone_mode(bone, trigger, false).ok_or_else(|| invalid(bone))?;
            let origin = furniture.ok_or_else(|| invalid("model_origin"))?.model_origin;
            Some((pose.pos * scale - origin).to_array())
        } else { None };
        let rotating = components["stonehearth:bone_transform"]["bones"].as_array().into_iter()
            .flatten().filter_map(Value::as_str).map(str::to_owned).collect();
        let (range, trap_reach, projectile) = if is_turret {
            (sight.min(number(stats, "range")?), 0.0, Some(FlightSpec::read(&gear, item)?))
        } else {
            //接触距离还要加上实际目标的半径，并受观察范围限制。
            let reach = data["stonehearth:entity_reach"].as_f64().unwrap_or(1.0) as f32;
            (sight, reach + number(stats, "reach")? + 2.0, None)
        };
        let trap = if let Some(slow) = action["inflictable_debuffs"].get("slow") {
            let uri = slow["uri"].as_str().ok_or_else(|| invalid("slow.uri"))?;
            let status = registry.load_merged_json(vfs, uri)?;
            let minutes = status["duration"].as_str().and_then(parse_duration_minutes)
                .filter(|m| *m > 0.0).ok_or_else(|| invalid("duration"))?;
            let icon = registry.resolve_uri(status["icon"].as_str().ok_or_else(|| invalid("icon"))?, "")?;
            let speed = number(&status["modifiers"]["speed"], "multiply")?;
            Some(TrapEffect { minutes, speed, chance: number(slow, "chance")?, icon })
        } else { None };
        Ok(Some(Self {
            max_uses: units(siege, "max_uses", 10)?, max_health,
            work_units: units(&data["stonehearth:siege_object"], "repair_work_units", 1)?,
            is_turret, projectile, range, trap_reach,
            damage: number(stats, if is_turret { "base_ranged_damage" } else { "base_damage" })?,
            trigger, duration, cooldown: number(action, "cooldown")? / 1000.0,
            trap, rig, idle, effect, spent, rotating, attachment, release_offset,
        }))
    }
}

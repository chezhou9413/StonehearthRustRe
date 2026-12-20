use crate::i18n as lang;
use glam::Vec3;
use serde::Serialize;
use serde_json::Value;

use super::constants::parse_duration_hours;
use super::jobs::JobClip;
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::rig::FRAMES_PER_SECOND;
use crate::vfs::ModVfs;

//两种触手使用相同的动作表，实体各自指定生命、尺寸和模型原点。
#[derive(Debug, Clone, Serialize)]
pub struct TentacleBody {
    pub health: f32,
    pub menace: f32,
    pub scale: f32,
    pub origin: Vec3,
}

//动画采样使用剪辑秒数，游戏逻辑使用经播放速度换算的时长。
#[derive(Debug, Clone, Serialize)]
pub struct Motion {
    pub clip: JobClip,
    pub effect: String,
    pub speed: f32,
}

impl Motion {
    //换算为模拟秒数。
    pub fn seconds(&self) -> f32 {
        self.clip.end / self.speed
    }
}

//从遭遇、减益和骨骼效果合并出同一套时钟，联机两端共同校验。
#[derive(Debug, Clone, Serialize)]
pub struct TentacleRules {
    pub trap: TentacleBody,
    pub siege: TentacleBody,
    pub distance: u32,
    pub tries: u32,
    pub radius: i32,
    pub delay_hours: f32,
    pub tick_hours: f32,
    pub damage: f32,
    pub retaliation: f32,
    pub exclude_combat: bool,
    pub snare_effect: String,
    pub snare_icon: String,
    pub table: String,
    pub spawn: Motion,
    pub close: Motion,
    pub holding: Motion,
    pub charging: Motion,
    pub smash: Motion,
    pub idle: Motion,
    pub death: Motion,
    pub grab_at: f32,
    pub impact_at: f32,
}

impl TentacleRules {
    //抓取和砸击只在效果声明的触发帧发生，不能用整个动画时长推算。
    pub(super) fn load(vfs: &ModVfs, registry: &ModRegistry) -> Result<Self> {
        let paths = registry.load_merged_json(vfs, "sh_core:titan_tentacles")?;
        let invalid = |field: &str| AssetError::Definition(lang::trf("assets.vanilla.titan_touched_hand_invalid", &[format_args!("{field}")]));
        let string = |v: &Value, key: &str| v[key].as_str().filter(|s| !s.is_empty())
            .map(str::to_owned).ok_or_else(|| invalid(key));
        let positive = |v: &Value, key: &str| v[key].as_f64().map(|n| n as f32)
            .filter(|n| n.is_finite() && *n > 0.0).ok_or_else(|| invalid(key));
        let integer = |v: &Value, key: &str| v[key].as_u64().filter(|n| (1..=i32::MAX as u64).contains(n))
            .map(|n| n as u32).ok_or_else(|| invalid(key));
        let hours = |v: &Value, key: &str| parse_duration_hours(&string(v, key)?)
            .filter(|n| n.is_finite() && *n > 0.0).ok_or_else(|| invalid(key));
        let read = |key: &str| registry.load_merged_json(vfs, &string(&paths, key)?);
        let trap = &read("trap")?["script_info"]["data"];
        let siege = &read("siege")?["script_info"]["data"];
        let debuff = read("debuff")?;
        let tick = &debuff["script_info"];
        let body = |uri: &str| -> Result<_> {
            let doc = registry.load_merged_json(vfs, uri)?;
            let components = &doc["components"];
            let render = &components["render_info"];
            let table = registry.resolve_uri(&string(render, "animation_table")?, "")?;
            let origin = &components["mob"]["model_origin"];
            let coord = |key: &str| origin[key].as_f64().unwrap_or(0.0) as f32;
            Ok((TentacleBody {
                health: positive(&components["stonehearth:attributes"]["max_health"], "value")?,
                menace: components["stonehearth:attributes"]["menace"]["value"].as_f64().unwrap_or(0.0) as f32,
                scale: positive(render, "scale")?,
                origin: Vec3::new(coord("x"), coord("y"), coord("z")),
            }, registry.entity_json_path_in(vfs, &table).into_owned()))
        };
        let (trap_body, table) = body(&string(trap, "uri")?)?;
        let (siege_body, siege_table) = body(&string(siege, "preventer")?)?;
        if table != siege_table { return Err(invalid(lang::tr("assets.vanilla.common_action_sheet"))); }
        let rig = registry.load_merged_json(vfs, &table)?;
        let animations = registry.resolve_uri(&string(&rig, "animation_root")?, "")?;
        let effects = registry.resolve_uri(&string(&rig, "effects_root")?, "")?;
        let motion = |name: &str| -> Result<_> {
            let effect = format!("{effects}/{name}.json");
            let doc = registry.load_merged_json(vfs, &effect)?;
            let clip = JobClip::from_animation_root(vfs, registry, &animations, &doc)?;
            let animation = &doc["tracks"]["animation"];
            let speed = if animation.get("speed").is_some() { positive(animation, "speed")? } else { 1.0 };
            let trigger = doc["tracks"]["trigger"]["start_frame"].as_u64()
                .map(|frame| frame as f32 / FRAMES_PER_SECOND / speed);
            Ok((Motion { clip, effect, speed }, trigger))
        };
        let triggered = |name: &str| -> Result<_> {
            let (action, trigger) = motion(name)?;
            let at = trigger.filter(|at| *at <= action.seconds())
                .ok_or_else(|| invalid(&lang::trf("assets.vanilla.trigger_frame", &[format_args!("{name}")])))?;
            Ok((action, at))
        };
        let (close, grab_at) = triggered("close")?;
        let (smash, impact_at) = triggered("smash")?;
        Ok(Self {
            trap: trap_body, siege: siege_body, table,
            distance: integer(siege, "distance_around_building")?,
            tries: integer(&paths, "placement_tries")?,
            radius: integer(&paths, "search_radius")? as i32,
            delay_hours: hours(siege, "delay")?,
            tick_hours: hours(tick, "damage_tick")?,
            damage: tick["damage"].as_f64().map(|n| -n as f32)
                .filter(|n| n.is_finite() && *n > 0.0).ok_or_else(|| invalid("damage"))?,
            retaliation: positive(&read("retaliation")?["script_info"]["data"], "damage_amount")?,
            exclude_combat: trap["excluded_role"] == "combat",
            snare_effect: string(&debuff, "effect")?,
            snare_icon: registry.resolve_uri(&string(&debuff, "icon")?, "")?,
            spawn: motion("spawn")?.0, close, grab_at, holding: motion("holding")?.0,
            charging: motion("charging")?.0, smash, impact_at, idle: motion("idle_slow")?.0,
            death: motion("death")?.0,
        })
    }
}

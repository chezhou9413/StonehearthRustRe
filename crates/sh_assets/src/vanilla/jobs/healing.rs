use crate::i18n as lang;
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::rig::FRAMES_PER_SECOND;
use crate::vfs::ModVfs;
use serde_json::Value;
use super::JobClip;

//施法者、接受治疗的居民和光环分别有独立的声画轨道。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ClericSpell {
    pub active: f32,
    pub cooldown: f32,
    pub sound: String,
    pub male: JobClip,
    pub female: JobClip,
    pub rabbit: JobClip,
    pub goblin: JobClip,
    pub casting: String,
    pub receiving: String,
    pub healed: String,
    pub pulse: String,
    pub pulse_target: String,
    pub muscle_icons: [String; 2],
}

//只接受唯一的主动治疗定义，帧与毫秒在加载时统一换算成模拟秒。
pub(in crate::vanilla) fn cast_timing(spells: &Value) -> Result<(&str, f32, f32)> {
    let entries = spells.as_array()
        .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.priest_s_heading_spells_must").into()))?;
    let mut matches = entries.iter().filter(|s| s["name"] == "combat_heal");
    let Some(heal) = matches.next().filter(|_| matches.next().is_none()) else {
        return Err(AssetError::Definition(lang::tr("assets.vanilla.pastor_needs_only_combat_health").into()));
    };
    let frame = heal["active_frame"].as_u64().filter(|&n| n > 0)
        .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.compat_health_s_active_frame").into()))?;
    let cooldown = heal["cooldown"].as_f64().map(|ms| (ms / 1000.0) as f32)
        .filter(|s| s.is_finite() && *s >= 0.0)
        .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.cooldown_compat_health_must_negative").into()))?;
    Ok((field(heal, "effect")?, frame as f32 / FRAMES_PER_SECOND, cooldown))
}

//资源引用缺失时指出具体字段。
fn field<'a>(data: &'a Value, key: &str) -> Result<&'a str> {
    data[key].as_str().filter(|s| !s.trim().is_empty())
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.pastoral_treatment_effective", &[format_args!("{key}")])))
}

impl ClericSpell {
    //沿职业的能力引用读取主动施法，按各自的骨架核对生效帧与收势时长。
    pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry, effects: &Value) -> Result<Self> {
        let read = |uri: &str| registry.load_merged_json(vfs, uri);
        let job = read("stonehearth:jobs:cleric")?;
        let abilities = read(field(&job, "abilities")?)?;
        let (action, active, cooldown) = cast_timing(&abilities["entity_data"]["stonehearth:combat:healing_spells"])?;
        let sound = format!("stonehearth/data/rigs/entities/humans/effects/{action}.json");
        let human = read(&sound)?;
        let rabbit = read(&format!("stonehearth/data/rigs/entities/rabbit_biped/effects/{action}.json"))?;
        let clip = |dir: &str, effect: &Value| -> Result<JobClip> {
            let clip = JobClip::from_effect(vfs, registry, dir, effect)?;
            if active > clip.end {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.therapeutic_framework_goes_beyond_animation", &[format_args!("{}", clip.path)])));
            }
            Ok(clip)
        };
        //两级光环共享同一组音效和粒子，范围和恢复量由各级天赋分别结算。
        let aura = read("stonehearth:buffs:cleric:heal_aura_1")?;
        let info = &aura["script_info"];
        let target = read(field(info, "aura_buff")?)?;
        //受益者显示实际增益的图标，牧师的职业天赋使用另一张图。
        let muscle_icon = |uri: &str| {
            let giver = read(uri)?;
            let received = read(field(&giver["script_info"], "aura_buff")?)?;
            registry.resolve_uri(field(&received, "icon")?, "")
        };
        Ok(Self {
            active, cooldown, sound,
            muscle_icons: [muscle_icon("stonehearth:buffs:cleric:minor_muscle_aura")?,
                muscle_icon("stonehearth:buffs:cleric:major_muscle_aura")?],
            male: clip("humans/animations/male", &human)?,
            female: clip("humans/animations/female", &human)?,
            rabbit: clip("rabbit_biped/animations", &rabbit)?,
            //哥布林骨架只有同名短动作，沿用人形施法轨道。
            goblin: clip("monster/goblins/goblin/animations", &human)?,
            casting: field(effects, "IN_PROGRESS_HEAL_CAST")?.into(),
            receiving: field(effects, "IN_PROGRESS_HEAL")?.into(),
            healed: field(effects, "SINGLE_TARGET_HEAL")?.into(),
            pulse: field(info, "pulse_effect")?.into(),
            pulse_target: field(&target, "effect")?.into(),
        })
    }
}

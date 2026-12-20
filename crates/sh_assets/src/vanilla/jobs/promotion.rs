use crate::i18n as lang;
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::rig::FRAMES_PER_SECOND;
use crate::vfs::ModVfs;
use serde_json::Value;

//同一组时间点用于变更职业、移动信物挂点和结束动作。
#[derive(Debug, Clone, serde::Serialize)]
pub struct PromotionClip {
    pub path: String,
    pub change_outfit: f32,
    pub main_hand: f32,
    pub remove_talisman: f32,
    pub end: f32,
}

//不同骨架的换装效果和动作时长独立读取。
#[derive(Debug, Clone, serde::Serialize)]
pub struct PromotionClips {
    pub male: PromotionClip,
    pub female: PromotionClip,
    pub rabbit: PromotionClip,
    pub goblin: PromotionClip,
}

impl PromotionClips {
    //人类和兽人使用人形骨架，兔人和哥布林各有独立的动作目录。
    pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry) -> Result<Self> {
        let load = |rig: &str| registry.load_merged_json(vfs,
            &format!("stonehearth/data/rigs/entities/{rig}/effects/promote.json"));
        let human = load("humans")?;
        Ok(Self {
            male: clip(vfs, registry, "humans/animations/male", &human)?,
            female: clip(vfs, registry, "humans/animations/female", &human)?,
            rabbit: clip(vfs, registry, "rabbit_biped/animations", &load("rabbit_biped")?)?,
            goblin: clip(vfs, registry, "monster/goblins/goblin/animations", &load("monster/goblins/goblin")?)?,
        })
    }
}

//按轨道事件和挂点识别信物的交接，不依赖效果文件中的键名或排列顺序。
fn clip(vfs: &ModVfs, registry: &ModRegistry, dir: &str, effect: &Value) -> Result<PromotionClip> {
    let error = |reason: &str| AssetError::Definition(lang::trf("assets.vanilla.transfer_invalid", &[format_args!("{dir}"), format_args!("{reason}")]));
    let tracks = effect["tracks"].as_object().ok_or_else(|| error(lang::tr("assets.vanilla.missing_tracks")))?;
    let names = [lang::tr("assets.vanilla.change"), lang::tr("assets.vanilla.change_hands"), lang::tr("assets.vanilla.put_mail_away")];
    let mut times = [None; 3];
    let mut animation = None;
    for track in tracks.values() {
        let index = match track["type"].as_str() {
            Some("trigger_effect") if track["info"]["event"] == "change_outfit" => 0,
            Some("attach_item_effect") if track["bone"] == "mainHand" => 1,
            Some("trigger_effect") if track["info"]["event"] == "remove_talisman" => 2,
            Some("animation_effect") => {
                if animation.is_some() { return Err(error(lang::tr("assets.vanilla.repeated_animation_tracks"))); }
                animation = Some(track["animation"].as_str().ok_or_else(|| error(lang::tr("assets.vanilla.missing_animated_filename")))?);
                continue;
            }
            _ => continue,
        };
        let seconds = match (track.get("start_frame"), track.get("start_time")) {
            (Some(f), None) => f.as_f64().map(|f| f as f32 / FRAMES_PER_SECOND),
            (None, Some(ms)) => ms.as_f64().map(|ms| ms as f32 / 1000.0),
            _ => None,
        }.filter(|t| t.is_finite() && *t >= 0.0)
            .ok_or_else(|| error(&lang::trf("assets.vanilla.orbit_takes_only_effective_start", &[format_args!("{}", names[index])])))?;
        if times[index].replace(seconds).is_some() { return Err(error(&lang::trf("assets.vanilla.orbital_repetition", &[format_args!("{}", names[index])]))); }
    }
    let [Some(change_outfit), Some(main_hand), Some(remove_talisman)] = times else {
        return Err(error(lang::tr("assets.vanilla.we_need_three_tracks_reloading")));
    };
    let file = animation.ok_or_else(|| error(lang::tr("assets.vanilla.missing_animated_tracks")))?;
    let path = format!("stonehearth/data/rigs/entities/{dir}/{file}");
    let end = super::animation_seconds(vfs, registry, &path)?;
    if end == 0.0 || change_outfit.max(main_hand) > remove_talisman || remove_talisman > end {
        return Err(error(lang::tr("assets.vanilla.change_clothes_hands_must_take")));
    }
    Ok(PromotionClip { path, change_outfit, main_hand, remove_talisman, end })
}

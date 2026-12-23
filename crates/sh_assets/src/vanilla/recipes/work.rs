use crate::i18n as lang;
use crate::AssetDatabase;
use crate::error::{AssetError, Result};
use crate::rig::{RigAnimation, effect_start_seconds};
use crate::vanilla::items::EquipmentModels;

const HUMAN: &str = "stonehearth/data/rigs/entities/humans";

//短名在共用的人形效果目录解析，模组也可以直接使用别名或文件。
pub fn effect_uri(name: &str) -> String {
    if name.contains([':', '/']) { return name.trim_start_matches('/').to_owned(); }
    format!("{HUMAN}/effects/{}.json", name.strip_suffix(".json").unwrap_or(name))
}

//裸文件名优先取效果所属骨架的剪辑，继承的通用动作仍使用人形动画目录。
pub fn animation_uri(assets: &AssetDatabase, effect: &str, file: &str, gender: &str) -> Result<String> {
    let path = assets.registry.resolve_uri(effect, "")?;
    if file.contains([':', '/']) || file.starts_with("file(") {
        return assets.registry.resolve_uri(file, &path);
    }
    let suffix = format!("animations/{gender}/{file}");
    if let Some((rig, _)) = path.rsplit_once("/effects/") {
        let own = assets.registry.resolve_uri(&format!("{rig}/{suffix}"), "")?;
        if assets.vfs.contains_file(&own) { return Ok(own); }
    }
    assets.registry.resolve_uri(&format!("{HUMAN}/{suffix}"), "")
}

//固定道具使用效果声明的模型，职业工具从当前居民身上取。
pub enum Tool {
    Item(EquipmentModels),
    MainHand,
    OffHand,
}

//道具时间按工作动作的一次循环计算。
pub struct Attachment {
    pub tool: Tool,
    pub bone: String,
    pub start: f32,
    pub end: Option<f32>,
}

//人物、手中道具和粒子共用工作特效的动作时钟。
pub struct Action {
    pub uri: String,
    pub male: RigAnimation,
    pub female: Option<RigAnimation>,
    pub start: f32,
    pub speed: f32,
    pub looping: bool,
    pub attachments: Vec<Attachment>,
}

impl Action {
    //在客户端初始化时按特效去重加载。纯声音效果没有人物动作。
    pub fn load(assets: &AssetDatabase, uri: &str) -> Result<Option<Self>> {
        let doc = assets.registry.load_merged_json(&assets.vfs, uri)?;
        let error = |s: &str| AssetError::Definition(lang::trf("assets.vanilla.working_effects_invalid", &[format_args!("{uri}"), format_args!("{s}")]));
        let tracks = doc["tracks"].as_object().ok_or_else(|| error("tracks"))?;
        let Some(track) = tracks.values().find(|t| t["type"] == "animation_effect") else { return Ok(None) };
        let file = track["animation"].as_str().ok_or_else(|| error("animation"))?;
        let speed = track.get("speed").map_or(Some(1.0), |v| v.as_f64().map(|n| n as f32))
            .filter(|v| v.is_finite() && *v > 0.0).ok_or_else(|| error("speed"))?;
        let male_path = animation_uri(assets, uri, file, "male")?;
        let female_path = animation_uri(assets, uri, file, "female")?;
        let male = assets.load_animation(file, &male_path)?;
        let female = (female_path != male_path && assets.vfs.contains_file(&female_path))
            .then(|| assets.load_animation(file, &female_path)).transpose()?;
        if male.frame_count == 0 || female.as_ref().is_some_and(|a| a.frame_count == 0) {
            return Err(error(lang::tr("assets.vanilla.animation_frame")));
        }
        let mut attachments = Vec::new();
        for item in tracks.values().filter(|t| t["type"] == "attach_item_effect") {
            let bone = item["bone"].as_str().ok_or_else(|| error("bone"))?.to_owned();
            let tool = if let Some(slot) = item["item_in_slot"].as_str() {
                match slot {
                    "mainhand" | "mainHand" => Tool::MainHand,
                    "offhand" | "offHand" | "leftArm" => Tool::OffHand,
                    _ => return Err(error("item_in_slot")),
                }
            } else {
                let target = item["item"].as_str().ok_or_else(|| error("item"))?;
                let path = assets.registry.resolve_uri(target, uri)?;
                let doc = assets.registry.load_merged_json(&assets.vfs, &path)?;
                let models = EquipmentModels::read(&assets.vfs, &assets.registry, &doc, &path);
                if models.standard.is_empty() {
                    return Err(AssetError::Definition(lang::trf("assets.vanilla.work_props_default_model_missing", &[format_args!("{uri}"), format_args!("{target}")])));
                }
                Tool::Item(models)
            };
            let start = effect_start_seconds(item);
            let end = item["end_time"].as_f64().map(|ms| ms as f32 * 0.001).filter(|end| *end > start);
            attachments.push(Attachment { tool, bone, start, end });
        }
        Ok(Some(Self {
            uri: uri.to_owned(), male, female, start: effect_start_seconds(track), speed,
            looping: track["loop"].as_bool().unwrap_or(false), attachments,
        }))
    }

    //同一份动作可供没有专用女性剪辑的效果使用。
    pub fn clip(&self, female: bool) -> &RigAnimation {
        if female { self.female.as_ref().unwrap_or(&self.male) } else { &self.male }
    }

    //返回当次工作循环编号和相对秒数，供音画同步。
    pub fn cycle(&self, female: bool, age: f32) -> (u32, f32) {
        if !self.looping { return (0, age); }
        let period = self.clip(female).duration_sec() / self.speed;
        if period <= 0.0 { return (0, age); }
        ((age / period) as u32, age.rem_euclid(period))
    }
}

use crate::i18n as lang;
use serde::Serialize;
use serde_json::Value;

use super::{constants::parse_duration_hours, items, jobs};
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::palette::BiomeKind;
use crate::vfs::ModVfs;

//牧场寝具和各成长阶段使用相同的体型标记。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum PastureSize {
    Small,
    Large,
}

impl PastureSize {
    //未标记体型的动物不参与寝具分配。
    pub(super) fn read(value: &Value) -> Option<Self> {
        match value.as_str()? {
            "small" => Some(Self::Small),
            "large" => Some(Self::Large),
            _ => None,
        }
    }
}

//落地寝具可直接走入，挂在墙上的小型寝具还允许从下方的操作区进入。
#[derive(Debug, Clone)]
pub struct PastureBed {
    pub size: PastureSize,
    pub access: Vec<glam::IVec3>,
}

impl PastureBed {
    //按实体定义预先展开所有可接近寝具的格子，摆放后再随家具旋转。
    pub(super) fn read(doc: &Value) -> Option<Self> {
        let size = PastureSize::read(&doc["entity_data"]["stonehearth_ace:pasture_bed"]["size"])?;
        let mut access = Vec::new();
        for (lo, hi) in items::collision_regions(doc.pointer("/components/destination/region")) {
            for y in lo.y..hi.y {
                for z in lo.z..hi.z {
                    access.extend((lo.x..hi.x).map(|x| glam::IVec3::new(x, y, z)));
                }
            }
        }
        Some(Self { size, access })
    }
}

//牧场从繁育实体开始，按进化顺序走到本栏的成畜。
#[derive(Debug, Clone, Serialize)]
pub struct Stages {
    pub adult: Stage,
    young: Option<Stage>,
    egg: Option<Stage>,
}

//蛋只占栏位，有净值和模型，孵化后才使用动物属性。
#[derive(Debug, Clone, Serialize)]
pub struct Stage {
    duration: f32,
    pub net_worth: u32,
    pub animal: Option<AnimalStats>,
    #[serde(skip)]
    pub icon: Option<String>,
    #[serde(skip)]
    pub scale: f32,
    #[serde(skip)]
    models: Vec<Model>,
    #[serde(skip)]
    depleted: Option<Model>,
}

//同一外观在沙漠中使用清单提供的替换资源。
#[derive(Debug, Clone)]
pub(super) struct Model {
    base: String,
    desert: Option<String>,
}

impl Model {
    //清单中的覆盖键使用带前导斜线的完整资源路径。
    pub(super) fn load(vfs: &ModVfs, registry: &ModRegistry, base: String, overrides: &Value) -> Result<Self> {
        let desert = if let Some(uri) = overrides.get(format!("/{base}")).and_then(Value::as_str) {
            let path = registry.resolve_uri(uri, "")?;
            if !vfs.contains_file(&path) { return Err(AssetError::NotFound(path)); }
            Some(path)
        } else { None };
        Ok(Self { base, desert })
    }

    //选定个体外观后再按地形应用替换。
    pub(super) fn path(&self, biome: BiomeKind) -> &str {
        if biome.base() == BiomeKind::DESERT && let Some(path) = &self.desert { return path; }
        &self.base
    }
}

//移动、取食、受饿和繁育读取当前成长阶段的属性。
#[derive(Debug, Clone, Serialize)]
pub struct AnimalStats {
    #[serde(skip)]
    pub motion: super::monsters_gm::SpawnRig,
    pub size: Option<PastureSize>,
    pub health: u8,
    pub speed: f32,
    pub reproduction_rate: Option<f32>,
    pub min_calories: f32,
    pub max_calories: f32,
    pub hungry: f32,
    pub malnourished: f32,
    pub calorie_loss: f32,
    pub bite_seconds: f32,
    pub social: super::social::SocialRange,
    pub radius: f32,
    pub play_response: f32,
}

impl Stages {
    //幼畜、成畜和采收后的外观都使用对应阶段实体的骨架。
    pub fn motion_for(&self, path: &str) -> Option<&super::monsters_gm::SpawnRig> {
        std::iter::once(&self.adult).chain(&self.young).find_map(|stage| {
            let stats = stage.animal.as_ref()?;
            stage.models.iter().chain(&stage.depleted)
                .any(|model| model.base == path || model.desert.as_deref() == Some(path))
                .then_some(&stats.motion)
        })
    }

    //每个非成年阶段只允许出现一次，避免配置错误造成循环。
    pub(super) fn load(vfs: &ModVfs, registry: &ModRegistry, uri: &str, birth: Option<&str>,
                       overrides: &Value) -> Result<Self> {
        let doc = registry.load_merged_json(vfs, uri)?;
        let adult = Stage::load(vfs, registry, uri, &doc, 0.0, false, overrides)?;
        let mut stages = Self { adult, young: None, egg: None };
        let mut current = birth.unwrap_or(uri).to_owned();
        while current != uri {
            let doc = registry.load_merged_json(vfs, &current)?;
            let evolve = &doc["entity_data"]["stonehearth:evolve_data"];
            let invalid = || AssetError::Definition(lang::trf("assets.vanilla.pasture_irreversible_growth_duration", &[format_args!("{uri}"), format_args!("{current}")]));
            let duration = evolve["evolve_time"].as_str().and_then(parse_duration_hours)
                .filter(|h| h.is_finite() && *h > 0.0).ok_or_else(invalid)?;
            let egg = match evolve["current_stage"].as_str() {
                Some("egg") if stages.egg.is_none() && stages.young.is_none() => true,
                Some("young") if stages.young.is_none() => false,
                _ => return Err(invalid()),
            };
            let stage = Stage::load(vfs, registry, &current, &doc, duration, egg, overrides)?;
            if egg { stages.egg = Some(stage); } else { stages.young = Some(stage); }
            current = evolve["next_stage"].as_str().ok_or_else(invalid)?.to_owned();
        }
        Ok(stages)
    }

    //只有孵化后的个体带社交属性，交谈补充范围不能超过本阶段的上限。
    pub(super) fn validate_social(&self, uri: &str, rules: &super::social::SocialRules) -> Result<()> {
        for stage in std::iter::once(&self.adult).chain(&self.young) {
            if let Some(stats) = &stage.animal && (stats.social.maximum < rules.refill
                || f32::from(stats.social.maximum) < rules.animal_talk
                || !rules.standing_distance(stats.radius).is_finite()) {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.ranch_animals_social_ceiling_site", &[format_args!("{uri}")])));
            }
        }
        Ok(())
    }

    //存档保存距成年的总小时数，蛋的剩余时间要扣除幼畜期。
    pub fn hatch_in(&self, left: f32) -> Option<f32> {
        self.egg.as_ref()?;
        let hours = left - self.young.as_ref().map_or(0.0, |s| s.duration);
        (hours > 0.0).then_some(hours)
    }

    //计算从繁育到成年需要的总小时数。
    pub fn growth_hours(&self) -> f32 {
        self.egg.as_ref().map_or(0.0, |s| s.duration) + self.young.as_ref().map_or(0.0, |s| s.duration)
    }

    //跨过孵化和成年时间点后立即采用下一阶段的定义。
    pub fn stage(&self, left: f32) -> &Stage {
        if left <= 0.0 { return &self.adult; }
        if let Some(egg) = &self.egg && self.hatch_in(left).is_some() { return egg; }
        self.young.as_ref().unwrap_or(&self.adult)
    }
}

impl Stage {
    //对话气泡没有具体个体，以目录中的首个外观表示该物种。
    pub fn default_model(&self) -> &str {
        &self.models[0].base
    }

    //永久编号决定毛色，放归、重新入栏和读档都不消耗模拟随机数。
    pub fn model(&self, id: u32, depleted: bool, biome: BiomeKind) -> &str {
        if depleted && let Some(model) = &self.depleted { return model.path(biome); }
        if self.models.len() == 1 { return self.models[0].path(biome); }
        let mut h = id;
        h = (h ^ (h >> 16)).wrapping_mul(0x85eb_ca6b);
        h = (h ^ (h >> 13)).wrapping_mul(0xc2b2_ae35);
        self.models[(h ^ (h >> 16)) as usize % self.models.len()].path(biome)
    }

    //模型和缩放来自合并后的当前阶段实体，包括受精蛋继承的模型。
    fn load(vfs: &ModVfs, registry: &ModRegistry, uri: &str, doc: &Value, duration: f32, egg: bool,
            overrides: &Value) -> Result<Self> {
        let base = registry.resolve_uri(uri, "")?;
        let base = registry.entity_json_path_in(vfs, &base);
        let invalid = || AssetError::Definition(lang::trf("assets.vanilla.pasture_entities_invalid_model_zoom", &[format_args!("{uri}")]));
        let components = &doc["components"];
        let variants = &components["model_variants"];
        let first = &variants["default"]["models"][0];
        let mut models = Vec::new();
        if first["type"] == "one_of" {
            for item in first["items"].as_array().ok_or_else(invalid)? {
                let path = registry.resolve_uri(item.as_str().ok_or_else(invalid)?, &base)?;
                if !vfs.contains_file(&path) { return Err(AssetError::NotFound(path)); }
                models.push(Model::load(vfs, registry, path, overrides)?);
            }
            if models.is_empty() { return Err(invalid()); }
        } else {
            let path = items::extract_qb_path(vfs, registry, doc, &base).ok_or_else(invalid)?;
            models.push(Model::load(vfs, registry, path, overrides)?);
        }
        let depleted = if variants.get("depleted").is_some() {
            let path = items::variant_qb_path(vfs, registry, doc, &base, "depleted").ok_or_else(invalid)?;
            Some(Model::load(vfs, registry, path, overrides)?)
        } else { None };
        let scale = components["render_info"]["scale"].as_f64().unwrap_or(0.10) as f32;
        if !scale.is_finite() || scale <= 0.0 { return Err(invalid()); }
        let net_worth = doc["entity_data"]["stonehearth:net_worth"]["value_in_gold"].as_u64()
            .and_then(|v| u32::try_from(v).ok()).ok_or_else(invalid)?;
        let animal = if egg { None } else { Some(AnimalStats::load(vfs, registry, uri, doc)?) };
        let icon = items::extract_icon(vfs, registry, doc, &base);
        Ok(Self { duration, net_worth, animal, scale, models, depleted, icon })
    }
}

impl AnimalStats {
    //读取本阶段的生理属性，按骨架查进食时长和互动的接话帧。
    fn load(vfs: &ModVfs, registry: &ModRegistry, uri: &str, doc: &Value) -> Result<Self> {
        let invalid = || AssetError::Definition(lang::trf("assets.vanilla.ranch_animals_invalid_properties_calorie", &[format_args!("{uri}")]));
        let attr = &doc["components"]["stonehearth:attributes"];
        let food = &doc["entity_data"]["stonehearth:calories"];
        let number = |v: &Value| v.as_f64().map(|v| v as f32).filter(|v| v.is_finite()).ok_or_else(invalid);
        let rig = doc["components"]["render_info"]["animation_table"].as_str().ok_or_else(invalid)?;
        let rig = registry.resolve_uri(rig, "")?;
        let effect = registry.load_merged_json(vfs, &format!("{rig}/effects/eat.json"))?;
        let clip = effect["tracks"]["animation"]["animation"].as_str().ok_or_else(invalid)?;
        let bite_seconds = jobs::animation_seconds(vfs, registry, &format!("{rig}/animations/{clip}"))?;
        let cute = registry.load_merged_json(vfs, &format!("{rig}/effects/emote_cute.json"))?;
        let track = &cute["tracks"]["animation"];
        let file = track["animation"].as_str().ok_or_else(invalid)?;
        let full = jobs::animation_seconds(vfs, registry, &format!("{rig}/animations/{file}"))?;
        let play_response = match track.get("response_frame") {
            Some(frame) => frame.as_u64().map(|n| n as f32 / crate::rig::FRAMES_PER_SECOND)
                .filter(|s| *s > 0.0 && *s <= full)
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.fashionable_action_response_frame_longer", &[format_args!("{uri}")])))?,
            None => full,
        };
        let stats = Self {
            motion: super::monsters_gm::SpawnRig {
                rig: registry.entity_json_path_in(vfs, &rig).into_owned(),
                idle: format!("{rig}/animations/idle_breathe.json"),
                run: format!("{rig}/animations/run.json"),
            },
            size: PastureSize::read(&doc["entity_data"]["stonehearth:pasture_animal"]["size"]),
            health: attr["max_health"]["value"].as_u64().and_then(|n| u8::try_from(n).ok()).ok_or_else(invalid)?,
            speed: number(&attr["speed"]["value"])?,
            reproduction_rate: attr.get("reproduction_rate_multiplier").map(|a| {
                a["value"].as_f64().map(|v| v as f32).filter(|v| v.is_finite() && *v >= 0.0)
                    .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.fertility_ratio_non_negative", &[format_args!("{uri}")])))
            }).transpose()?,
            min_calories: number(&attr["min_calories"]["value"])?,
            max_calories: number(&attr["max_calories"]["value"])?,
            hungry: number(&food["hungry_threshold"])?,
            malnourished: number(&food["malnourished_threshold"])?,
            calorie_loss: number(&food["hourly_calorie_loss"])?,
            bite_seconds,
            social: super::social::SocialRange::read(doc, uri)?,
            radius: super::social::entity_radius(doc),
            play_response,
        };
        if stats.radius < 0.0 || stats.play_response <= 0.0 || stats.health == 0 || stats.speed <= 0.0 || stats.calorie_loss <= 0.0 || bite_seconds <= 0.0
            || stats.min_calories > stats.malnourished || stats.malnourished > stats.hungry
            || stats.hungry >= stats.max_calories {
            return Err(invalid());
        }
        Ok(stats)
    }
}

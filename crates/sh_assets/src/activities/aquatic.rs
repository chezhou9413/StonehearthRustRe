use crate::i18n as lang;
use super::*;

//同一种鱼的成鱼与幼鱼各有独立的呼吸线、游泳深度和存留时长。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AquaticStage {
    pub uri: String,
    pub label: String,
    pub model: String,
    pub scale: u16,
    pub duration: u16,
    pub height: u16,
    pub depth: u8,
    pub bottom: bool,
    pub health: u16,
    pub speed: u16,
}

//活捕与自然巢群共用一套物种。鱼卵的采集掉落在地表资源表中编译。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Aquatic {
    pub captive: String,
    pub stages: [AquaticStage; 2],
    pub roe: String,
    pub incubation: u16,
    pub renewal: [u16; 2],
    pub meat: String,
    pub rolls: [u8; 2],
    pub rig: String,
    pub motions: [String; 3],
    pub pulse: u16,
    pub damage: u8,
    pub slow: u16,
    pub product: Option<ResourceId>,
}

impl Aquatic {
    //加载时核对阶段别名、动作及循环产物，避免模拟途中查询资源文件。
    pub(super) fn bind(&mut self, items: &ResourceCatalog, vfs: &ModVfs, keys: &mut BTreeSet<String>) -> Result<()> {
        self.product = items.find(&self.meat);
        if !keys.insert(self.captive.clone()) || !keys.insert(self.roe.clone())
            || items.find(&self.captive).is_none_or(|k| items.get(k).meta.furniture.is_none())
            || self.product.is_none() || self.incubation == 0 || self.renewal[0] == 0 || !self.rolls.is_sorted()
            || self.pulse == 0 || !(1..=100).contains(&self.damage) || self.slow == 0
            || !vfs.contains_file(&self.rig) || self.motions.iter().any(|m| !vfs.contains_file(m))
            || self.stages.iter().any(|stage| !keys.insert(stage.uri.clone()) || !vfs.contains_file(&stage.model)
                || stage.label.is_empty() || stage.duration == 0 || stage.scale == 0 || stage.height == 0
                || stage.depth == 0 || stage.health == 0 || stage.speed == 0) {
            return Err(AssetError::Definition(lang::trf("assets.activities.aquatic_species_actions_fall_timing", &[format_args!("{}", self.captive)])));
        }
        Ok(())
    }
}

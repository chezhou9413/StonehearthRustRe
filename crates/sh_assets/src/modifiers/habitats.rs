use crate::{error::{AssetError, Result}, defs::ResourceCatalog, vanilla::VanillaData};
use serde::{Deserialize, Serialize};

//生态标记与 SDK 的 MapSpan.habitat 对应。
#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Site { Dry = 1, Entrance, Bank, Underwater }

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Kind { Plant, Creature, Fish }

//按生境和权重选择植株、非战斗生物或鱼类，关卡生成时直接使用目录编号。
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Spawn {
    pub site: Site,
    pub biome: Option<String>,
    pub kind: Kind,
    pub uri: String,
    pub weight: u16,
    #[serde(skip_deserializing)]
    pub index: u16,
}

//在骨架、鱼种与植被加载完毕后检查水陆适应性并解析 URI。
pub(crate) fn bind(resources: &mut ResourceCatalog, vanilla: &VanillaData) -> Result<()> {
    for s in &mut resources.modifiers.map_ecology {
        let invalid = || AssetError::Definition(format!("地图生态项 {} 的生境、权重或定义引用无效", s.uri));
        if s.weight == 0 || s.biome.as_ref().is_some_and(|b| !resources.biomes.iter().any(|v| v.id == *b)) {
            return Err(invalid());
        }
        let index = match s.kind {
            Kind::Plant => vanilla.landmarks.flora.iter().position(|f| f.node.uri == s.uri),
            Kind::Creature => vanilla.monsters_gm.mod_critters.iter().position(|c|
                c.entity == s.uri && !c.attack && c.aquatic == (s.site == Site::Underwater)),
            Kind::Fish => resources.activities.aquatic.iter().position(|d|
                s.site == Site::Underwater && d.stages[0].uri == s.uri),
        };
        s.index = index.and_then(|i| i.try_into().ok()).ok_or_else(invalid)?;
    }
    Ok(())
}

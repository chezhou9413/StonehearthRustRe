use crate::i18n as lang;
use super::*;

//现场改装只领取一件符合要求的实物，完成前不消耗，不替换原件。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Refit {
    pub label: String,
    pub to: String,
    pub jobs: Vec<String>,
    pub inputs: Vec<String>,
    pub bonus: Vec<String>,
    pub actions: u16,
    pub auto: bool,
    pub craft: bool,
    pub quality: bool,
    pub return_old: bool,
    pub door: Option<bool>,
    pub after: Option<Recovery>,
    pub variant: Option<String>,
    #[serde(default)] pub materials: BTreeSet<ResourceId>,
    #[serde(default)] pub drops: Vec<ResourceId>,
}

//取出产物后可等待设施自行恢复。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Recovery {
    pub target: String,
    pub hours: [u16; 2],
}

impl Refit {
    //绑定候选物品和产物，不在工人寻找货源时解析名称。
    pub(super) fn bind(&mut self, items: &ResourceCatalog, vfs: &ModVfs, id: &str) -> Result<()> {
        let error = |s: &str| AssetError::Definition(lang::trf("assets.activities.invalid_definition_modification", &[format_args!("{id}"), format_args!("{s}")]));
        let item = |s: &String| items.find(s).ok_or_else(|| error(s));
        if self.actions == 0 || !self.materials.is_empty() || !self.drops.is_empty()
            || self.craft && self.inputs.len() != 1 {
            return Err(error(lang::tr("assets.activities.error_number_jobs_raw_materials")));
        }
        if let Some(qb) = &self.variant && (!qb.ends_with(".qb") || !vfs.contains_file(qb)) {
            return Err(error(qb));
        }
        if self.door.is_some() && (self.to != id || self.auto || self.variant.is_some()
            || items.get(item(&self.to)?).meta.furniture.as_ref().is_none_or(|s| s.door.is_none())) {
            return Err(error(lang::tr("assets.activities.animal_door_switch_needs_same")));
        }
        for target in std::iter::once(&self.to).chain(self.after.iter().map(|a| &a.target)) {
            if items.get(item(target)?).meta.furniture.is_none() { return Err(error(target)); }
        }
        self.materials = self.inputs.iter().map(item).collect::<Result<_>>()?;
        self.drops = self.bonus.iter().map(item).collect::<Result<_>>()?;
        Ok(())
    }
}

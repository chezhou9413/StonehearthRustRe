use crate::i18n as lang;
use std::collections::BTreeMap;
use serde::{Deserialize, Serialize};
use crate::{defs::ResourceCatalog, error::{AssetError, Result}, manifest::ModRegistry,
    native::abi, vanilla::VanillaData, vfs::ModVfs};

//实体种类参与存档键，同编号的建筑与物品各自拥有独立组件。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u32)]
pub enum Kind {
    Citizen = abi::ENTITY_CITIZEN,
    Building = abi::ENTITY_BUILDING,
    Furniture = abi::ENTITY_FURNITURE,
    Object = abi::ENTITY_OBJECT,
}

//默认值由定义提供，实体只保存发生过写入的字段。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Values {
    #[serde(default)] pub numbers: BTreeMap<String, i64>,
    #[serde(default)] pub texts: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentDef {
    pub id: String,
    pub entity: Kind,
    #[serde(default)] pub subject: String,
    #[serde(default)] pub race: Option<String>,
    #[serde(default)] pub automatic: bool,
    pub defaults: Values,
}

pub type Catalog = BTreeMap<String, ComponentDef>;

//组件标识和字段名保留路径分隔符，避免文本读取路径有多种解释。
fn local_name(s: &str) -> bool {
    !s.trim().is_empty() && !s.contains([':', '/']) && s.trim() == s
}

//数据包无需 DLL 即可声明组件，路径和补丁沿用现有定义加载器。
pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry, resources: &ResourceCatalog, vanilla: &VanillaData,
                   crops: &crate::defs::CropCatalog) -> Result<Catalog> {
    let mut catalog = Catalog::new();
    for package in registry.summaries() {
        let Some(path) = &package.component_defs else { continue };
        let defs: Vec<ComponentDef> = registry.definition(vfs, path)?;
        for mut d in defs {
            let error = |why: &str| AssetError::Definition(lang::trf("assets.components.component", &[format_args!("{path}"), format_args!("{}", d.id), format_args!("{why}")]));
            if !d.id.split_once(':').is_some_and(|(ns, name)| ns == package.namespace && local_name(name)) {
                return Err(error(lang::tr("assets.components.package_must_named_space_valid")));
            }
            if catalog.contains_key(&d.id) { return Err(error(lang::tr("assets.components.repeat_declaration"))); }
            let fields = &d.defaults;
            if fields.numbers.is_empty() && fields.texts.is_empty() { return Err(error(lang::tr("assets.components.declaration_fields"))); }
            if fields.numbers.values().any(|n| *n == abi::INVALID) {
                return Err(error(lang::tr("assets.components.numeric_default_value_cannot_retained")));
            }
            if fields.numbers.keys().chain(fields.texts.keys()).any(|s| !local_name(s))
                || fields.numbers.keys().any(|s| fields.texts.contains_key(s)) {
                return Err(error(lang::tr("assets.components.field_name_invalid_different_types")));
            }
            if let Some(id) = &d.race && (d.entity != Kind::Citizen || vanilla.races.resolve(id).is_none()) {
                return Err(error(id));
            }
            if !d.subject.is_empty() {
                match d.entity {
                    Kind::Citizen => {
                        if !vanilla.jobs.by_kingdom.iter().any(|jobs| jobs.contains_key(&d.subject)) {
                            return Err(error(&lang::trf("assets.components.quote_unknown_occupation", &[format_args!("{}", d.subject)])));
                        }
                    }
                    Kind::Building => return Err(error(lang::tr("assets.components.architects_bound_site_number_please"))),
                    Kind::Furniture | Kind::Object => {
                        let item = resources.find(&d.subject).ok_or_else(|| error(&lang::trf("assets.components.objects_found", &[format_args!("{}", d.subject)])))?;
                        let resource = resources.get(item);
                        if d.entity == Kind::Furniture && resource.meta.furniture.is_none() {
                            return Err(error(lang::tr("assets.components.specified_items_cannot_deployed_furniture")));
                        }
                        d.subject = resource.uri.clone();
                    }
                }
            }
            catalog.insert(d.id.clone(), d);
        }
    }
    //配方和盆栽共用居民的分类熟练度，组件目录加载完成后再核对数值字段。
    let recipes = vanilla.recipes.recipes.iter().map(|r| (&r.full_id, &r.job_alias, &r.quality_scale));
    let plants = crops.planters.iter().flat_map(|p| p.crops.iter().map(|c| (&c.key, &p.job, &c.quality_scale)));
    for (key, job, scale) in recipes.chain(plants) {
        let Some(rule) = scale else { continue };
        if !catalog.get(&rule.component).is_some_and(|d| {
            d.entity == Kind::Citizen && d.automatic && d.race.is_none()
                && (d.subject.is_empty() || d.subject == *job)
                && d.defaults.numbers.contains_key(&rule.field)
        }) {
            return Err(AssetError::Definition(lang::trf("assets.components.quality_multiplier_requires_automatic_residentia", &[format_args!("{}", key), format_args!("{}", rule.component), format_args!("{}", rule.field)])));
        }
    }
    Ok(catalog)
}

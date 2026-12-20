use crate::i18n as lang;
use serde::Serialize;
use serde_json::Value;

use crate::defs::{ResourceCatalog, ResourceId};
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;

//组数、组内抽取次数和选中一项后的数量是三个不同层次。
#[derive(Debug, Clone, Serialize)]
pub struct LootTable(pub Vec<LootGroup>);

//总权重和数量是否固定只在载入时计算，联机校验使用原始条目。
#[derive(Debug, Clone, Serialize)]
pub struct LootGroup {
    pub each: bool,
    pub rolls: [u32; 2],
    pub items: Vec<LootItem>,
    #[serde(skip)]
    pub total_weight: f64,
    #[serde(skip)]
    pub fixed_counts: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct LootItem {
    pub weight: f64,
    pub rolls: [u32; 2],
    pub quality: super::LootQuality,
    pub reward: Reward,
}

//空项参加权重计算，抽中时没有实物。
#[derive(Debug, Clone, Serialize)]
pub enum Reward {
    Empty,
    Gold,
    Item(ResourceId),
    Bag(LootTable),
    Gathering(String),
    Spawn(Box<Encounter>),
}

//遭遇项在开采或采集现场触发，不加入物品库存。
#[derive(Debug, Clone, Serialize)]
pub struct Encounter {
    pub entity: String,
    pub depth_bias: bool,
    pub multiplier: Option<f32>,
    #[serde(skip)]
    pub title: Option<String>,
}

//允许省略次数、给出固定次数或指定首尾都包含的区间。
fn rolls(data: &Value, source: &str) -> Result<[u32; 2]> {
    let count = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.num_rolls_non_negative_integer", &[format_args!("{source}")])));
    let Some(value) = data.get("num_rolls") else { return Ok([1, 1]); };
    if value.is_number() { return Ok([count(value)?; 2]); }
    let (min, max) = (count(&value["min"])?, count(&value["max"])?);
    if min > max {
        return Err(AssetError::Definition(lang::trf("assets.vanilla.lower_limit_extraction_greater_than", &[format_args!("{source}")])));
    }
    Ok([min, max])
}

//同一加载过程共享物品目录和挂载包，嵌套奖励只在加载阶段解析。
pub(crate) struct TableReader<'a> {
    pub registry: &'a ModRegistry,
    pub vfs: &'a ModVfs,
    pub resources: &'a ResourceCatalog,
    pub currency: &'a str,
}

impl TableReader<'_> {
    //实体与调校必须在同一份战斗登记表里配对。
    fn encounter(&self, source: &str, uri: &str, options: &Value) -> Result<Reward> {
        let invalid = || AssetError::Definition(lang::trf("assets.vanilla.what_happened_me_unregistered_modified", &[format_args!("{source}"), format_args!("{uri}")]));
        let spawn = self.resources.creatures.spawns.get(uri).ok_or_else(invalid)?;
        if options["hostile"] != true || options.get("tuning").is_some_and(|t| t != &spawn.tuning) {
            return Err(invalid());
        }
        let multiplier = options.get("override_spawn_chance_multiplier").map(|v| v.as_f64().map(|n| n as f32)
            .filter(|n| n.is_finite() && *n >= 0.0).ok_or_else(invalid)).transpose()?;
        let depth_bias = options.get("depth_bias").map(|v| v.as_bool().ok_or_else(invalid)).transpose()?.unwrap_or(false);
        let title = options["bulletin"]["title"].as_str().map(crate::i18n::resolve_text);
        Ok(Reward::Spawn(Box::new(Encounter { entity: uri.to_owned(), depth_bias, multiplier, title })))
    }

    //先按实际目录解析物品。部分卧室套装省略了袋子类型，目标定义的 entries 仍能确定它是掉落表。
    fn reward(&self, uri: &str, bag: bool, stack: &mut Vec<String>) -> Result<Reward> {
        if uri.is_empty() { return Ok(Reward::Empty); }
        if uri == self.currency { return Ok(Reward::Gold); }
        if !bag && self.resources.activities.gathering.as_ref().is_some_and(|rules| rules.nodes.contains(uri)) {
            return Ok(Reward::Gathering(uri.to_owned()));
        }
        if !bag && let Some(id) = self.resources.find(uri) { return Ok(Reward::Item(id)); }
        if stack.iter().any(|key| key == uri) {
            return Err(AssetError::Definition(lang::trf("assets.vanilla.treasure_falls_clock_reference", &[format_args!("{}", stack.join(" → ")), format_args!("{uri}")])));
        }
        let doc = self.registry.load_merged_json(self.vfs, uri)?;
        if !doc["entries"].is_object() {
            return Err(AssetError::Definition(lang::trf("assets.vanilla.unregistered_treasures_quoted", &[format_args!("{}", stack.join(" → ")), format_args!("{uri}")])));
        }
        stack.push(uri.to_owned());
        let result = self.read_groups(&doc, stack);
        stack.pop();
        result.map(Reward::Bag)
    }

    //从场景实体或营地覆盖表编译全部掉落组。
    pub fn read(&self, source: &str, table: &Value) -> Result<LootTable> {
        self.read_groups(table, &mut vec![source.to_owned()])
    }

    //每组按原定义整组发放或独立抽样，相同物品在不同条目中的权重分别保留。
    fn read_groups(&self, doc: &Value, stack: &mut Vec<String>) -> Result<LootTable> {
        let source = stack.join(" → ");
        let entries = doc["entries"].as_object().ok_or_else(||
            AssetError::Definition(lang::trf("assets.vanilla.missing_falling_group", &[format_args!("{source}")])))?;
        let mut groups = Vec::new();
        for (key, group) in entries {
            let each = match group["roll_type"].as_str() {
                None | Some("some_of") => false,
                Some("each_of") => true,
                Some(kind) => return Err(AssetError::Definition(lang::trf("assets.vanilla.way_fell_undefined", &[format_args!("{source}"), format_args!("{key}"), format_args!("{kind}")]))),
            };
            let rows = group["items"].as_object().ok_or_else(||
                AssetError::Definition(lang::trf("assets.vanilla.missing_falling_objects", &[format_args!("{source}"), format_args!("{key}")])))?;
            let mut items = Vec::new();
            for (name, row) in rows {
                let uri = match row["uri"].as_str() {
                    Some(uri) => uri,
                    None if name == "none" || name.is_empty() => "",
                    _ => return Err(AssetError::Definition(lang::trf("assets.vanilla.lack_identification_items", &[format_args!("{source}"), format_args!("{key}"), format_args!("{name}")]))),
                };
                let weight = row["weight"].as_f64().unwrap_or(1.0);
                if weight < 0.0 { return Err(AssetError::Definition(lang::trf("assets.vanilla.weights_heavy", &[format_args!("{source}"), format_args!("{key}"), format_args!("{name}")]))); }
                if !each && weight == 0.0 { continue; }
                items.push(LootItem {
                    weight, rolls: rolls(row, &source)?,
                    quality: super::LootQuality::read(&row["quality"], &source, key, name)?,
                    reward: if row["type"] == "spawn" {
                        self.encounter(&source, uri, &row["options"])?
                    } else {
                        self.reward(uri, row["type"] == "bag", stack)?
                    },
                });
            }
            if items.is_empty() {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.falls_available", &[format_args!("{source}"), format_args!("{key}")])));
            }
            let total_weight = items.iter().map(|item| item.weight).sum();
            let fixed_counts = items.iter().all(|item| item.rolls[0] == item.rolls[1]);
            groups.push(LootGroup { each, rolls: rolls(group, &source)?, items, total_weight, fixed_counts });
        }
        Ok(LootTable(groups))
    }
}

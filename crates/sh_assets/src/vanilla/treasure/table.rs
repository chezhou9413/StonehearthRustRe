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
    pub reward: Reward,
}

//空项参加权重计算，抽中时没有实物。
#[derive(Debug, Clone, Serialize)]
pub enum Reward {
    Empty,
    Gold,
    Item(ResourceId),
    Bag(LootTable),
}

//原版允许省略次数、给出固定次数或指定首尾都包含的区间。
fn rolls(data: &Value, source: &str) -> Result<[u32; 2]> {
    let count = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| AssetError::Definition(format!("{source} 的 num_rolls 不是非负整数")));
    let Some(value) = data.get("num_rolls") else { return Ok([1, 1]); };
    if value.is_number() { return Ok([count(value)?; 2]); }
    let (min, max) = (count(&value["min"])?, count(&value["max"])?);
    if min > max {
        return Err(AssetError::Definition(format!("{source} 的抽取次数下限大于上限")));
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
    //先按实际目录解析物品。部分卧室套装省略了袋子类型，目标定义的 entries 仍能确定它是掉落表。
    fn reward(&self, uri: &str, bag: bool, stack: &mut Vec<String>) -> Result<Reward> {
        if uri.is_empty() { return Ok(Reward::Empty); }
        if uri == self.currency { return Ok(Reward::Gold); }
        if !bag && let Some(id) = self.resources.find(uri) { return Ok(Reward::Item(id)); }
        if stack.iter().any(|key| key == uri) {
            return Err(AssetError::Definition(format!("宝藏掉落表循环引用 {} → {uri}", stack.join(" → "))));
        }
        let doc = self.registry.load_merged_json(self.vfs, uri)?;
        if !doc["entries"].is_object() {
            return Err(AssetError::Definition(format!("{} 引用了未登记的宝藏物品 {uri}", stack.join(" → "))));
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
            AssetError::Definition(format!("{source} 缺少掉落组 entries")))?;
        let mut groups = Vec::new();
        for (key, group) in entries {
            let each = match group["roll_type"].as_str() {
                None | Some("some_of") => false,
                Some("each_of") => true,
                Some(kind) => return Err(AssetError::Definition(format!("{source}.{key} 的掉落方式 {kind} 未定义"))),
            };
            let rows = group["items"].as_object().ok_or_else(||
                AssetError::Definition(format!("{source}.{key} 缺少掉落物 items")))?;
            let mut items = Vec::new();
            for (name, row) in rows {
                let uri = match row["uri"].as_str() {
                    Some(uri) => uri,
                    None if name == "none" || name.is_empty() => "",
                    _ => return Err(AssetError::Definition(format!("{source}.{key}.{name} 缺少物品标识"))),
                };
                let weight = row["weight"].as_f64().unwrap_or(1.0);
                if weight < 0.0 { return Err(AssetError::Definition(format!("{source}.{key}.{name} 的权重为负"))); }
                if !each && weight == 0.0 { continue; }
                items.push(LootItem {
                    weight, rolls: rolls(row, &source)?,
                    reward: self.reward(uri, row["type"] == "bag", stack)?,
                });
            }
            if items.is_empty() {
                return Err(AssetError::Definition(format!("{source}.{key} 没有可用的掉落项")));
            }
            let total_weight = items.iter().map(|item| item.weight).sum();
            let fixed_counts = items.iter().all(|item| item.rolls[0] == item.rolls[1]);
            groups.push(LootGroup { each, rolls: rolls(group, &source)?, items, total_weight, fixed_counts });
        }
        Ok(LootTable(groups))
    }
}

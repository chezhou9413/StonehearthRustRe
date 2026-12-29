use crate::{defs::{ResourceDef, ResourceId}, error::{AssetError, Result}};
use serde::{Deserialize, Serialize};
use std::{collections::{BTreeMap, BTreeSet}, sync::Arc};

//数值为点数或百分点。编号同时供检视器识别词条类型。
#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq, Ord, PartialOrd)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Kind {
    Mind = 1, Body, Spirit, Attack, Defense, Speed, Lifesteal, CritChance, CritDamage,
    Thorns, ShieldDefense, MaxHp, ShieldBash, Courage, Willpower,
}

//同一组里的候选项互斥，不填组名时只排除已抽到的属性。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub kind: Kind,
    pub label: String,
    pub weight: u16,
    pub ranges: [[i16; 2]; 4],
    #[serde(default)] pub group: String,
}

//物品白名单优先于通用槽位规则，物品及槽位均为空时拒绝装载。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pool {
    #[serde(default)] pub slots: Vec<String>,
    #[serde(default)] pub material_any: Vec<String>,
    #[serde(default)] pub items: Vec<String>,
    pub counts: [[u8; 2]; 4],
    pub entries: Vec<Entry>,
    #[serde(default)] pub seed: u32,
}

//读取物品表时一次绑定，实物长期沿用已有的组件编号。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Pools {
    pub defs: BTreeMap<String, Pool>,
    #[serde(skip)] by_item: Vec<Option<Arc<Pool>>>,
}

impl Pools {
    //槽位冲突和无效配置必须能定位到来源。
    pub(crate) fn bind(&mut self, items: &mut [ResourceDef], materials: &crate::vanilla::materials::MaterialRegistry) -> Result<()> {
        if self.defs.is_empty() { return Ok(()); }
        let mut slots = BTreeMap::new();
        let mut selected = BTreeMap::new();
        for (name, def) in &self.defs {
            let invalid = |reason: &str| AssetError::Definition(format!("词条池 {name} {reason}"));
            if !name.contains(':') || (def.slots.is_empty() && def.items.is_empty()) || def.entries.is_empty() {
                return Err(invalid("需要命名空间、适用槽位或物品，以及词条列表"));
            }
            let mut kinds = BTreeSet::new();
            for e in &def.entries {
                if !kinds.insert(e.kind) || e.weight == 0 || e.label.is_empty()
                    || e.ranges.iter().any(|&[lo, hi]| lo > hi || lo < 0) {
                    return Err(invalid("存在重复属性、空名称、无效权重或范围"));
                }
            }
            let capacity = def.capacity();
            if def.counts.iter().any(|&[lo,hi]| lo > hi || hi as usize > capacity) {
                return Err(invalid("品质数量超过可同时抽取的词条数"));
            }
            let pool = Arc::new(def.clone());
            for slot in &def.slots {
                if slots.insert(slot.to_ascii_lowercase(), pool.clone()).is_some() {
                    return Err(invalid(&format!("重复指定槽位 {slot}")));
                }
            }
            for uri in &def.items {
                if selected.insert(uri.as_str(), pool.clone()).is_some() {
                    return Err(invalid(&format!("重复指定单品 {uri}")));
                }
            }
        }
        self.by_item.resize(items.len(), None);
        for item in items {
            let Some(eq) = &item.meta.equipment else { continue };
            let Some(mut pool) = selected.remove(item.uri.as_str()).or_else(|| {
                let p = slots.get(&eq.slot.to_ascii_lowercase())?;
                (p.material_any.is_empty() || p.material_any.iter().any(|tag| {
                    materials.query_mask(tag).is_some_and(|(mask, extra)| item.meta.material_mask.contains_all(mask)
                        && extra.iter().all(|id| item.meta.extra_tags.contains(id)))
                })).then(|| p.clone())
            }) else { continue };
            //无甲装备不抽取按基础护甲放大的词条，剩余候选数同时限制品质上限。
            if eq.base_armor <= 0. && pool.entries.iter().any(|e| matches!(e.kind, Kind::Defense | Kind::ShieldDefense)) {
                let p = Arc::make_mut(&mut pool);
                p.entries.retain(|e| !matches!(e.kind, Kind::Defense | Kind::ShieldDefense));
                if p.entries.is_empty() { continue; }
                let max = p.capacity() as u8;
                for counts in &mut p.counts {
                    for n in counts { *n = (*n).min(max); }
                }
            }
            self.by_item[item.id.0 as usize] = Some(pool);
            item.tracked_object = true;
        }
        if let Some(uri) = selected.keys().next() {
            return Err(AssetError::Definition(format!("词条池引用了未注册的装备 {uri}")));
        }
        Ok(())
    }

    //目录预览只读范围，实例属性由固定身份派生。
    pub fn get(&self, item: ResourceId) -> Option<&Pool> {
        self.by_item.get(item.0 as usize)?.as_deref()
    }
}

impl Pool {
    //同一互斥组至多占一个名额。
    fn capacity(&self) -> usize {
        self.entries.iter().filter(|e| e.group.is_empty()).count()
            + self.entries.iter().filter(|e| !e.group.is_empty()).map(|e| &e.group).collect::<BTreeSet<_>>().len()
    }

    //固定顺序的带权不放回抽样，不依赖帧数、容器位置或临时的资源编号。
    pub fn roll(&self, id: u32, grade: usize) -> Vec<(&Entry, i16)> {
        let mut state = u64::from(id) | (u64::from(self.seed) << 32);
        let mut draw = |max: u32| {
            state = state.wrapping_add(0x9e3779b97f4a7c15);
            let mut n = state;
            n = (n ^ (n >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
            n = (n ^ (n >> 27)).wrapping_mul(0x94d049bb133111eb);
            ((n ^ (n >> 31)) % u64::from(max)) as u32
        };
        let [lo, hi] = self.counts[grade];
        let count = u32::from(lo) + draw(u32::from(hi - lo) + 1);
        let mut result = Vec::with_capacity(count as usize);
        let mut candidates: Vec<_> = self.entries.iter().collect();
        for _ in 0..count {
            let mut ticket = draw(candidates.iter().map(|e| u32::from(e.weight)).sum());
            let entry = candidates.iter().copied().find(|e| {
                if ticket < u32::from(e.weight) { return true; }
                ticket -= u32::from(e.weight);
                false
            }).expect("已校验词条池容量");
            let [low, high] = entry.ranges[grade];
            result.push((entry, low + draw((high - low) as u32 + 1) as i16));
            candidates.retain(|e| e.kind != entry.kind && (entry.group.is_empty() || e.group != entry.group));
        }
        result
    }
}

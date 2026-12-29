use crate::combat::GearSlotItem;
use crate::{Citizen, ResourceCatalog, ResourceId, storage::ItemQuality};
use sh_assets::modifiers::affix::Kind;
use sh_assets::native::Point;
use std::sync::{Arc, Mutex, OnceLock};
use serde::{Deserialize, Serialize};

//装备只在领取和更换时解析词条，属性查询直接读取合计。
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stats([f32; 15]);

impl Stats {
    //由实物身份决定词条，空装备和未配置物品不产生加成。
    pub fn for_item(resources: &ResourceCatalog, item: ResourceId, grade: ItemQuality, id: u32) -> Self {
        let mut total = Self::default();
        if let Some(pool) = resources.modifiers.affixes.get(item) {
            for (entry, value) in pool.roll(id, grade as usize - 1) {
                total.0[entry.kind as usize - 1] += f32::from(value);
            }
        }
        total
    }

    //属性以点数或百分点保存。
    pub fn value(&self, kind: Kind) -> f32 { self.0[kind as usize - 1] }

    //把百分点换算为一倍基础值之上的倍率。
    pub fn factor(&self, kind: Kind) -> f32 { 1.0 + self.value(kind) * 0.01 }

    //同一居民多件装备的加成相加。
    pub fn add(&mut self, other: &Self) {
        for (dst, src) in self.0.iter_mut().zip(other.0) { *dst += src; }
    }

    //没有附魔的装备不额外写入词条字段。
    pub fn empty(&self) -> bool { self.0 == [0.0; 15] }
}

impl GearSlotItem {
    //首次装备时计算该件的实际攻防，卸下后沿用同一个实物编号。
    pub(crate) fn identify(&mut self, resources: &ResourceCatalog, id: Option<std::num::NonZeroU32>) {
        self.component_id = id;
        let Some(id) = id else { return };
        let stats = Stats::for_item(resources, self.resource, self.quality, id.get());
        if stats.empty() { return; }
        self.atk *= stats.factor(Kind::Attack);
        self.def *= stats.factor(Kind::Defense) + stats.value(Kind::ShieldDefense) * 0.01;
        self.affixes = Some(Box::new(stats));
    }
}

//只对声明了补丁的属性分配缓存，快照与存档不携带回调结果。
#[derive(Debug, Clone, Default)]
pub(crate) struct Cache(OnceLock<Arc<Mutex<[Option<(Input, f32)>; 5]>>>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Input {
    generation: u64,
    id: u32,
    job: usize,
    owner: u8,
    level: u8,
    ranged: bool,
    value: u32,
}

impl Citizen {
    //转职和升级后按当前职业等级派生，无需把加成另存一份。
    pub(crate) fn growth<'a>(&self, resources: &'a ResourceCatalog) -> Option<(&'a sh_assets::modifiers::Growth, f32)> {
        let rows = &resources.modifiers.growth;
        if rows.is_empty() { return None; }
        let rule = rows.get(self.job.alias(resources))?;
        Some((rule, f32::from(self.job_level.saturating_sub(rule.after))))
    }

    //这些纯数值目标只能依赖职业、城镇、居民编号、等级、是否远程和输入值。
    pub(crate) fn stat(&self, resources: &ResourceCatalog, point: Point, base: f32, ranged: bool) -> f32 {
        if resources.native.hooks(point).is_empty() { return base; }
        let input = Input {
            generation: resources.native.stamp, id: self.id, job: self.job.index(), owner: self.owner,
            level: self.job_level, ranged, value: base.to_bits(),
        };
        let index = point as usize - Point::MaxHp as usize;
        let slots = self.gear.stat_cache.0.get_or_init(Default::default);
        if let Some((last, result)) = slots.lock().expect("属性缓存锁")[index] && last == input { return result; }
        let alias = self.job.alias(resources);
        let mut call = self.mod_call(alias, f64::from(base));
        call.pos = [0.0; 3];
        call.args[0] = f64::from(ranged);
        let result = resources.native.numeric(point, call, alias, |v| v).clamp(0.0, f64::from(f32::MAX)) as f32;
        slots.lock().expect("属性缓存锁")[index] = Some((input, result));
        result
    }
}

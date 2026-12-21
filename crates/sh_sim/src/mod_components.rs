use std::collections::{BTreeMap, HashSet};
use serde::{Deserialize, Serialize};
use sh_assets::{components::{Kind, Values}, native::{Point, abi}};
use crate::{GameWorld, ResourceId, storage::{CarriedItem, ItemQuality}};

pub type Fields = BTreeMap<String, Values>;
pub type Edits = BTreeMap<(u64, String), Option<Values>>;

//高位区分实体种类，低位为稳定编号。存档使用数值键，无须拼接运行时字符串。
pub fn key(kind: Kind, id: u32) -> u64 { (u64::from(kind as u32) << 32) | u64::from(id) }

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct Store {
    pub(crate) data: BTreeMap<u64, Fields>,
    pub(crate) piles: BTreeMap<u32, Vec<CarriedItem>>,
    pub(crate) honors: BTreeMap<u64, crate::titles::Record>,
    #[serde(skip)]
    pub(crate) revision: u64,
}

//只同步变动的实物，开堆时不会把其他堆的原料清单一起发给客机。
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub(crate) struct Updates {
    fields: Vec<(u64, Option<Fields>)>,
    piles: Vec<(u32, Option<Vec<CarriedItem>>)>,
    pub(crate) honors: Vec<(u64, Option<crate::titles::Record>)>,
}

impl Updates {
    //空差量无需发送。
    pub(crate) fn is_empty(&self) -> bool { self.fields.is_empty() && self.piles.is_empty() && self.honors.is_empty() }
}

//比较快照时同步更新基线，删除最后一项时发送空记录。
fn changed<K: Copy + Ord, V: Clone + PartialEq>(base: &mut BTreeMap<K, V>, current: &BTreeMap<K, V>) -> Vec<(K, Option<V>)> {
    let mut out = Vec::new();
    base.retain(|id, _| {
        if current.contains_key(id) { return true; }
        out.push((*id, None));
        false
    });
    for (&id, value) in current {
        if base.get(&id) != Some(value) {
            out.push((id, Some(value.clone())));
            base.insert(id, value.clone());
        }
    }
    out
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Change {
    pub owner: u8,
    pub entity: u64,
    pub component: String,
    pub operation: u32,
}

impl Store {
    //读操作不创建记录，未写过的字段由调用方读取定义默认值。
    pub fn read(&self, entity: u64, id: &str) -> Option<&Values> {
        self.data.get(&entity)?.get(id)
    }

    //没有写入时跳过整张稀疏表。
    pub(crate) fn changes(&mut self, current: &Self) -> Updates {
        if self.revision == current.revision { return Updates::default(); }
        self.revision = current.revision;
        Updates { fields: changed(&mut self.data, &current.data), piles: changed(&mut self.piles, &current.piles),
            honors: changed(&mut self.honors, &current.honors) }
    }

    //联机端只应用已经确认的结果，不重复触发 DLL 事件。
    pub(crate) fn apply(&mut self, changes: Updates) {
        for (id, fields) in changes.fields {
            if let Some(fields) = fields { self.data.insert(id, fields); }
            else { self.data.remove(&id); }
        }
        for (id, items) in changes.piles {
            if let Some(items) = items { self.piles.insert(id, items); }
            else { self.piles.remove(&id); }
        }
        for (id, title) in changes.honors {
            if let Some(title) = title { self.honors.insert(id, title); }
            else { self.honors.remove(&id); }
        }
        self.revision = self.revision.wrapping_add(1);
    }
}

impl GameWorld {
    //同一回调写多次只提交最终结果，不向订阅者重复派发相同值。
    pub fn apply_mod_components(&mut self, owner: u8, edits: Edits) {
        let listen = !self.resources.native.hooks(Point::ComponentChanged).is_empty();
        let store = &mut self.mod_state.components;
        for ((entity, component), next) in edits {
            let old = store.read(entity, &component);
            if old == next.as_ref() { continue; }
            let operation = if let Some(values) = next {
                let attach = old.is_none() && !self.resources.components[&component].automatic;
                store.data.entry(entity).or_default().insert(component.clone(), values);
                if attach { abi::COMP_ATTACHED } else { abi::COMP_UPDATED }
            } else {
                let row = store.data.get_mut(&entity).unwrap();
                row.remove(&component);
                if row.is_empty() { store.data.remove(&entity); }
                if self.resources.components[&component].automatic { abi::COMP_UPDATED } else { abi::COMP_REMOVED }
            };
            if listen { self.mod_state.component_events.push(Change { owner, entity, component, operation }); }
            store.revision = store.revision.wrapping_add(1);
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }

    //搬迁蓝图会接替原家具编号，已有字段和待发通知要随原件移动。
    pub(crate) fn relocate_mod_furniture(&mut self, source: u32, target: u32) {
        let store = &mut self.mod_state.components;
        let old = key(Kind::Furniture, source);
        let new = key(Kind::Furniture, target);
        if let Some(values) = store.data.remove(&old) {
            store.data.insert(new, values);
            store.revision = store.revision.wrapping_add(1);
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
        for change in &mut self.mod_state.component_events {
            if change.entity == old { change.entity = new; }
        }
    }

    //已消耗的物品与已销毁的实体不占用永久存档。仅存在对应组件时清点该类对象。
    pub(crate) fn prune_mod_components(&mut self) {
        let store = &self.mod_state.components;
        if store.data.is_empty() && store.piles.is_empty() && store.honors.is_empty() { return; }
        let mut live = HashSet::new();
        let has = |kind| {
            let range = key(kind, 0)..=key(kind, u32::MAX);
            store.data.range(range.clone()).next().is_some() || store.honors.range(range).next().is_some()
        };
        if has(Kind::Citizen) { live.extend(self.citizens.iter().map(|c| key(Kind::Citizen, c.id))); }
        if has(Kind::Building) { live.extend(self.buildings.iter().map(|b| key(Kind::Building, b.id))); }
        if has(Kind::Furniture) { live.extend(self.furniture.iter().map(|f| key(Kind::Furniture, f.id))); }
        if has(Kind::Object) || !store.piles.is_empty() {
            self.visit_mod_objects(None, |item| { live.insert(key(Kind::Object, item.id)); });
            //尚未上台、暂存交易或正在施工交接的实物不能视作消耗。
            let mut keep = |item: &CarriedItem| {
                if let Some(id) = item.component_id { live.insert(key(Kind::Object, id.get())); }
            };
            for item in store.piles.values().flatten() { keep(item); }
            for depot in self.campaigns.quest_storage.values() {
                for (_, item) in &depot.items { keep(item); }
            }
            for item in self.mod_state.work_inputs.values().flatten() { keep(item); }
            for item in self.traders.iter().flat_map(|t| &t.escrow).chain(self.return_trade_items()) { keep(item); }
            for b in &self.buildings {
                for item in b.fixtures.iter().filter_map(|f| f.delivered.as_ref()) { keep(item); }
            }
            for order in self.workshops.iter().flat_map(|q| &q.orders) {
                for (_, item) in &order.supplies { keep(item); }
                for item in &order.products { keep(item); }
            }
            for f in &self.furniture {
                if let Some(st) = &f.storage {
                    for (_, item) in &st.installation_claims { keep(item); }
                    if let Some(bin) = &st.fuel { for item in &bin.items { keep(item); } }
                }
            }
            for c in &self.citizens {
                if let crate::CitizenTask::Promoting { tool, .. } = c.task { keep(&tool); }
            }
            for c in &self.citizens {
                if let Some(id) = c.gear.promotion_component { live.insert(key(Kind::Object, id.get())); }
            }
        }
        let store = &mut self.mod_state.components;
        let before = store.data.len() + store.piles.len() + store.honors.len();
        store.honors.retain(|id, _| live.contains(id));
        store.data.retain(|id, _| live.contains(id));
        store.piles.retain(|&id, _| live.contains(&key(Kind::Object, id)));
        if store.data.len() + store.piles.len() + store.honors.len() != before {
            store.revision = store.revision.wrapping_add(1);
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }
}

//地面实体编号随搬运变化，组件编号跟随原物。箱柜和手中仅枚举有身份的单件。
#[derive(Clone, Copy)]
pub struct Object {
    pub id: u32,
    pub kind: ResourceId,
    pub quality: ItemQuality,
    pub cell: glam::IVec3,
    pub location: &'static str,
    pub holder: u32,
}

impl Object {
    //同一物件落回地面后沿用最初的编号，货位编号单独放在 holder。
    fn ground(d: &crate::DroppedItem) -> Self {
        Self { id: d.component_id.map_or(d.id, |id| id.get()), kind: d.kind, quality: d.quality,
            cell: d.cell, location: "ground", holder: d.id }
    }
}

impl GameWorld {
    //制作回调常直接按编号查询刚刚做好的物品，避免为单件查询构造全镇清单。
    pub fn mod_object(&self, owner: u8, id: u32) -> Option<Object> {
        if let Some(o) = self.bench_products(owner).find(|o| o.id == id) { return Some(o); }
        if let Some(d) = self.dropped_items.iter().rev().find(|d| d.component_id.map_or(d.id, |v| v.get()) == id) {
            return (self.drop_owner(d) == owner).then(|| Object::ground(d));
        }
        let mut found = None;
        self.visit_held_objects(Some(owner), |o| { if o.id == id { found = Some(o); } });
        found
    }

    //工坊完成制作到领走成品之前，台面上的成品仍可由制作事件访问。
    fn bench_products(&self, owner: u8) -> impl Iterator<Item = Object> {
        self.workshops.iter().flat_map(|q| &q.orders).filter(move |o| o.owner == owner)
            .flat_map(|o| o.products.iter().filter_map(move |item| {
                Some(Object { id: item.component_id?.get(), kind: item.resource_id(), quality: item.quality,
                    cell: o.supply_cell?, location: "bench", holder: o.bench_id.unwrap_or(0) })
            }))
    }

    //权威端与界面共用相同的归属筛选。清理时只关注已保存组件的物品。
    pub fn visit_mod_objects(&self, owner: Option<u8>, mut visit: impl FnMut(Object)) {
        for d in &self.dropped_items {
            if owner.is_none() && d.component_id.is_none() || owner.is_some_and(|id| self.drop_owner(d) != id) { continue; }
            visit(Object::ground(d));
        }
        if let Some(owner) = owner { self.bench_products(owner).for_each(&mut visit); }
        self.visit_held_objects(owner, visit);
    }

    //手持、穿戴、部署和箱内物品按持有位置列出。
    fn visit_held_objects(&self, owner: Option<u8>, mut visit: impl FnMut(Object)) {
        for f in self.furniture.iter().filter(|f| owner.is_none_or(|id| id == f.owner)) {
            if (f.built || owner.is_none()) && let Some(id) = f.component_id && let Some(kind) = self.resources.find(&f.uri) {
                visit(Object { id: id.get(), kind, quality: f.quality, cell: f.cell, location: "installed", holder: f.id });
            }
            if let Some(st) = &f.storage {
                for item in &st.items {
                    if let Some(id) = item.component_id {
                        visit(Object { id: id.get(), kind: item.resource_id(), quality: item.quality,
                            cell: f.cell, location: "storage", holder: f.id });
                    }
                }
            }
        }
        for c in &self.citizens {
            let cell = c.cell_pos();
            if owner.is_none_or(|id| id == c.hand_owner()) && let Some(item) = c.hand_cargo()
                && let Some(id) = item.component_id {
                visit(Object { id: id.get(), kind: item.resource_id(), quality: item.quality, cell, location: "hand", holder: c.id });
            }
            if owner.is_none_or(|id| id == c.work_player()) {
                for item in c.packed_items() {
                    if let Some(id) = item.component_id {
                        visit(Object { id: id.get(), kind: item.resource_id(), quality: item.quality, cell, location: "pack", holder: c.id });
                    }
                }
            }
            if owner.is_some_and(|id| id != c.owner) { continue; }
            if let Some(golem) = c.golem && let Some(id) = golem.component_id {
                visit(Object { id: id.get(), kind: golem.kind, quality: golem.quality, cell, location: "golem", holder: c.id });
            }
            for gear in c.gear.slots.iter().flatten() {
                if let Some(id) = gear.component_id {
                    visit(Object { id: id.get(), kind: gear.resource, quality: gear.quality, cell, location: "gear", holder: c.id });
                }
            }
        }
    }
}

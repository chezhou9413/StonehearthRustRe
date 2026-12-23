use sh_assets::i18n::ExpectText as _;
use super::{Activity, GameWorld, PlacedFurniture, interrupt_citizen_task};
use crate::{crafting::CraftOrder, mod_components::Store, scheduler, storage::{CarriedItem, ItemQuality}};
use sh_assets::defs::ResourceCatalog;
use std::num::NonZeroU32;

impl Store {
    //工匠把手上和工作台上的原件封入成品，拆堆时按相反顺序取出。
    pub(crate) fn pack_pile(&mut self, resources: &ResourceCatalog, order: &mut CraftOrder) {
        let [product] = order.products.as_mut_slice() else { return };
        let Some(id) = product.component_id else { return };
        if !resources.activities.piles.contains_key(&resources.get(product.resource_id()).uri) { return; }
        let mut items = Vec::with_capacity(order.supplies.len() + order.reserve_supplies.len());
        items.extend(order.supplies.drain(..).map(|(_, item)| item));
        for (_, key) in order.reserve_supplies.drain(..) {
            let kind = resources.find(&key).expect_text("sim.activities.reserved_raw_materials_recipe_verified");
            items.push(CarriedItem::new(kind, ItemQuality::Normal, 1));
        }
        product.quality = items.iter().map(|item| item.quality).max().expect_text("sim.activities.we_need_raw_materials_collide");
        product.maker = None;
        self.piles.insert(id.get(), items);
        self.revision = self.revision.wrapping_add(1);
    }
}

impl PlacedFurniture {
    //拆取期间保留原地占用，取消后才能搬迁或收回。
    pub fn opening_pile(&self) -> bool {
        matches!(self.activity.as_deref(), Some(Activity::Opening { .. }))
    }
}

impl GameWorld {
    //商队带来的整堆尚未开封时没有逐件清单，界面使用资源节点上的默认容量。
    pub fn pile_contents(&self, f: &PlacedFurniture) -> Option<&[CarriedItem]> {
        self.mod_state.components.piles.get(&f.component_id?.get()).map(Vec::as_slice)
    }

    //重复下令不会重置进度。取消时退还预约，已经落地的物品不回填。
    pub(super) fn order_pile(&mut self, idx: usize, open: Option<bool>) {
        let f = &self.furniture[idx];
        if !self.resources.activities.piles.contains_key(&f.uri) { return; }
        if let Some(all) = open {
            if f.activity.is_some() || f.reserved_by.is_some() { return; }
            self.labor_requests[f.owner as usize].harvest += 1;
            self.cooldowns.forget(super::FailureCooldowns::pack_id(23, f.id));
            self.furniture[idx].activity = Some(Box::new(Activity::Opening { all }));
        } else {
            if !f.opening_pile() { return; }
            if let Some(who) = f.reserved_by && let Some(i) = self.citizens.iter().position(|c| c.id == who) {
                interrupt_citizen_task(self, i, false);
            }
            self.furniture[idx].activity = None;
        }
        self.spatial.layout.furniture += 1;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //框选采集与撤销共用单体操作的所有权、拆除与搬迁检查。
    pub(crate) fn order_piles_in_rect(&mut self, owner: Option<u8>, a: glam::IVec2, b: glam::IVec2,
        open: bool, layer: std::ops::Range<i32>) -> usize {
        let defs = &self.resources.activities.piles;
        if defs.is_empty() { return 0; }
        let (min, max) = (a.min(b), a.max(b));
        let ids: Vec<_> = self.furniture.iter().enumerate().filter_map(|(idx, f)| {
            if !f.built || f.should_restock || f.opening_pile() == open || owner.is_some_and(|id| f.owner != id)
                || !layer.contains(&f.cell.y) || !defs.contains_key(&f.uri)
                || open && (f.reserved_by.is_some() || f.activity.is_some()) { return None; }
            //多格资源堆框到任意占地即可，所在高度仍按堆底判断。
            let (lo, hi) = f.shape(&self.resources)?.fixture_bounds(f.yaw.to_degrees().round() as i32);
            (f.cell.x + lo.x <= max.x && f.cell.x + hi.x > min.x
                && f.cell.z + lo.z <= max.y && f.cell.z + hi.z > min.y
                && !self.fixture_relocating(f.id) && !self.dismantling_fixture(f)).then_some(idx)
        }).collect();
        for &idx in &ids { self.order_pile(idx, open.then_some(true)); }
        ids.len()
    }

    //一次动作最多取出指定件数，剩余品质由堆内实际最高品质决定。
    pub(super) fn unpack_pile(&mut self, i: usize, idx: usize) -> bool {
        let f = &self.furniture[idx];
        let spec = self.resources.activities.piles[&f.uri];
        let (owner, quality, maker) = (f.owner, f.quality, f.maker);
        let all = matches!(f.activity.as_deref(), Some(Activity::Opening { all: true }));
        let id = match f.component_id {
            Some(id) => id.get(),
            None => {
                let id = self.alloc_entity_id();
                self.furniture[idx].component_id = NonZeroU32::new(id);
                id
            }
        };
        let store = &mut self.mod_state.components;
        let items = store.piles.entry(id).or_insert_with(|| {
            let (kind, count) = spec.unit.expect_text("sim.activities.resource_stack_verified");
            vec![CarriedItem { maker, ..CarriedItem::new(kind, quality, 1) }; usize::from(count)]
        });
        let start = items.len().saturating_sub(usize::from(spec.rate));
        let taken = items.split_off(start);
        let quality = items.iter().map(|item| item.quality).max();
        store.revision = store.revision.wrapping_add(1);
        let mut more = false;
        if let Some(quality) = quality {
            let f = &mut self.furniture[idx];
            f.quality = quality;
            if all {
                f.reserved_by = Some(self.citizens[i].id);
                more = true;
            } else {
                f.activity = None;
                self.spatial.layout.furniture += 1;
            }
        } else {
            store.piles.remove(&id);
            self.remove_furniture_raw(idx);
            self.ledger.mark_dirty();
        }
        let cell = self.citizens[i].cell_pos();
        for item in taken.into_iter().rev() {
            scheduler::drop_carried_for(self, cell, item, Some(owner));
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        more
    }
}

mod approach;
mod occupants;
mod orders;
mod placement;
mod requirements;
mod relocation;
mod restock;
mod slots;

pub use slots::SiegeSlots;

pub use orders::{PlacementError, PlacementReceipt, PlacementResult};

use glam::IVec3;
use serde::{Deserialize, Serialize};

use crate::scheduler::place_owned_resource;
use crate::storage::{CarriedItem, ItemQuality};
use crate::{GameWorld, ResourceId};

//蓝图预约后只保留具体的地面实物或箱内货位。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemSource { Ground(u32), Container(u32, ItemQuality, Option<u32>) }

//点单件指定货源，点城镇库存格只指定品质，由城镇在落点附近寻找实物。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StockSelection { Exact(ItemSource), Quality(ItemQuality) }

//箱内预约始终占用原箱的库存，只有工人到达以后才转移到手中。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Delivery {
    Waiting(ItemSource),
    Relocating(u32),
    Carrying(u32),
    #[default]
    OnSite,
    //战损补建先保留原位和名额，领到同款成品后才进入搬运队列。
    AwaitingReplacement,
    //移栽要等指定植株收起，不能改领仓库里的另一株。
    AwaitingPlant(u32),
}

impl GameWorld {
    //把工人交付的成品装到图纸位置，保留品质、所属城镇、容器容量和碰撞。
    pub(crate) fn finish_site_fixture(&mut self, site_index: usize, index: usize) -> (glam::Vec3, u32) {
        let id = self.alloc_entity_id();
        let site = &mut self.buildings[site_index];
        let fixture = &mut site.fixtures[index];
        let blocks = self.resources.find(&fixture.uri)
            .and_then(|rid| self.resources.get(rid).meta.furniture.as_ref()).is_some_and(|s| s.blocks_walk);
        let mut furniture = crate::building::PlacedFurniture::new(id, fixture.uri.clone(), fixture.cell, fixture.yaw, true, blocks, Some(site.id));
        furniture.owner = site.owner;
        //同城交付的实体从工地转入已安装清单，数量和品质不变。
        if let Some(item) = fixture.delivered.take() {
            furniture.quality = item.quality;
            furniture.maker = item.maker;
            furniture.component_id = item.component_id;
        } else {
            self.ledger.mark_dirty();
        }
        furniture.init_storage(&self.resources);
        fixture.delivered_reserve = None;
        fixture.placed = true;
        fixture.reserved_by = None;
        site.missing_reason = None;
        site.unreachable_cells.clear();
        let pos = furniture.pos;
        //随建筑栽下的树苗从实际交付起作为植株管理，不再额外保留一件家具。
        if let Some(species) = self.resources.find(&furniture.uri).and_then(|rid| self.sapling_species(rid)) {
            self.plant_sapling(furniture.owner, species, furniture.cell, furniture.yaw);
            self.ledger.mark_dirty();
        } else {
            furniture.sync_occupancy(&mut self.terrain, &self.resources, true);
            self.workshop_installed(furniture.owner, &furniture.uri);
            self.furniture.push(furniture);
            self.cabinet_opened(self.furniture.len() - 1);
            self.spatial.layout.furniture += 1;
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        (pos, id)
    }

    //摆放和引导共用可预约货源，搬迁、清空和拆除中的箱柜不能取货。
    pub fn installation_stock(&self, owner: u8, uri: &str) -> u32 {
        let Some(id) = self.resources.find(uri) else { return 0; };
        let reserve = self.free_fixture_account(owner, id).map_or(0, |(_, n)| n);
        self.physical_units(owner, id).saturating_add(reserve)
    }

    //成品账本可能按配方键或摆件实体名登记。
    pub fn reserve_resource(&self, key: &str) -> Option<ResourceId> {
        self.resources.find(key).or_else(|| crate::crafting::ALL_RECIPES.iter().find_map(|recipe| match recipe.output {
            crate::crafting::CraftOutput::Item { key: k, placeable_uri: Some(uri), .. } if k == key => self.resources.find(uri),
            _ => None,
        }))
    }

    //按工人真实领货的顺序分摊预约，避免不同遍历顺序把预约扣在不同账上。
    pub(crate) fn visit_free_accounts<'a>(&'a self, owner: u8, mut add: impl FnMut(&'a str, Option<ResourceId>, u32)) {
        let remote = if owner == 0 {
            if self.crafted_items.is_empty() { return; }
            None
        } else {
            let Some(player) = self.players.iter().find(|p| p.player_id == owner && !p.reserve_items.is_empty()) else { return };
            Some(&player.reserve_items)
        };
        let mut held = std::collections::HashMap::new();
        for id in self.pending_fixture_accounts(owner) { *held.entry(id).or_insert(0u32) += 1; }
        let mut claims = std::collections::HashMap::new();
        for (id, mut left) in held {
            self.visit_fixture_accounts(owner, id, |key, n| {
                let used = left.min(n);
                if used > 0 {
                    claims.insert(key.to_owned(), used);
                    left -= used;
                }
            });
        }
        let count = |(key, n): (&'a String, &u32)| {
            let free = *n - claims.get(key).copied().unwrap_or(0);
            if free > 0 { add(key, self.reserve_resource(key), free); }
        };
        match remote {
            Some(items) => items.iter().for_each(count),
            None => self.crafted_items.iter().for_each(count),
        }
    }

    //物资清单只收录可还原成实体的账面成品。
    pub(crate) fn visit_available_reserves(&self, owner: u8, mut add: impl FnMut(&str, ResourceId, u32)) {
        self.visit_free_accounts(owner, |key, kind, n| {
            if let Some(id) = kind { add(key, id, n); }
        });
    }

    //按资源编号合并同一成品在不同账目下的可用份额。
    pub(crate) fn count_reserves(&self, owner: u8, mut add: impl FnMut(usize, u32)) {
        self.visit_available_reserves(owner, |_, id, n| add(id.0 as usize, n));
    }

    //目录和库存窗口一次汇总本城物资，避免为每个图标重新遍历整张地图。
    pub fn available_resource_counts(&self, owner: u8) -> Vec<u32> {
        let mut counts = self.physical_stock(owner);
        self.count_reserves(owner, |i, n| counts[i] = counts[i].saturating_add(n));
        counts
    }

    //账本到营地领货时才扣减，已派人前往的订单也占用一件普通库存。
    fn pending_fixture_accounts(&self, owner: u8) -> impl Iterator<Item = ResourceId> + '_ {
        self.citizens.iter().filter_map(move |c| {
            if c.work_player() != owner || c.carrying_reserve.is_some() { return None; }
            let crate::CitizenTask::WorkSupply(trip) = c.task else { return None };
            if trip.has_physical_reservation() { return None; }
            let (site, idx) = trip.fixture_job()?;
            let fixture = self.building(site)?.fixtures.get(idx)?;
            self.resources.find(&fixture.uri)
        })
    }

    //配方键、实体名和资源键依次核算，同名键只算一次，不能串用其他物品的短名。
    fn visit_fixture_accounts(&self, owner: u8, id: ResourceId, mut visit: impl FnMut(&str, u32)) {
        let def = self.resources.get(id);
        let crafted = crate::crafting::craft_key_for_uri(&def.uri);
        let keys = [crafted.as_str(), def.uri.as_str(), def.key.as_str()];
        for (i, &key) in keys.iter().enumerate() {
            if keys[..i].contains(&key) { continue; }
            let n = self.reserve_count(owner, key);
            if n == 0 || self.reserve_resource(key) != Some(id) { continue; }
            visit(key, n);
        }
    }

    //已预约的搬运工按账本顺序领取第一笔有货的成品。
    pub(crate) fn fixture_account(&self, owner: u8, id: ResourceId) -> Option<(String, u32)> {
        let mut first = None;
        let mut total = 0u32;
        self.visit_fixture_accounts(owner, id, |key, n| {
            first.get_or_insert_with(|| key.to_owned());
            total = total.saturating_add(n);
        });
        Some((first?, total))
    }

    //派往营地领货的工人先占用账本，独立摆放和交付委托只能使用剩余件数。
    pub(crate) fn visit_free_fixture_accounts(&self, owner: u8, id: ResourceId, mut visit: impl FnMut(&str, u32)) {
        let mut pending = None;
        self.visit_fixture_accounts(owner, id, |key, n| {
            let held = pending.get_or_insert_with(|| {
                self.pending_fixture_accounts(owner).filter(|&other| other == id).count() as u32
            });
            let claim = (*held).min(n);
            *held -= claim;
            if n > claim { visit(key, n - claim); }
        });
    }

    //独立摆放家具和建筑工地不可重复预约同一件账本成品。
    pub(crate) fn free_fixture_account(&self, owner: u8, id: ResourceId) -> Option<(String, u32)> {
        let mut first = None;
        let mut free = 0u32;
        self.visit_free_fixture_accounts(owner, id, |key, n| {
            first.get_or_insert_with(|| key.to_owned());
            free = free.saturating_add(n);
        });
        Some((first?, free))
    }

    //设计器中的普通品质包括可领取的账本物品，高品质必须有相应实物。
    pub fn available_fixture_counts(&self, owner: u8) -> Vec<[u32; 4]> {
        let mut counts = self.fixture_stock_by_quality(owner);
        self.count_reserves(owner, |i, n| counts[i][0] = counts[i][0].saturating_add(n));
        counts
    }


    //工人先走向被预约的货源，到货后再走向安装点。
    pub(crate) fn delivery_cell(&self, source: ItemSource) -> Option<IVec3> {
        match source {
            ItemSource::Ground(id) => self.dropped_items.iter().find(|d| d.id == id).map(|d| d.cell),
            ItemSource::Container(id, ..) => self.furniture.iter().find(|f| f.id == id && f.built).map(|f| f.cell),
        }
    }


    //只移交该蓝图对应的货物，按实物和预约的品质取货。
    fn collect_installation_item(&mut self, index: usize, source: ItemSource) -> Option<CarriedItem> {
        let f = &self.furniture[index];
        let (id, kind, quality, maker) = (f.id, self.resources.find(&f.uri)?, f.quality, f.maker);
        match source {
            ItemSource::Ground(drop) => crate::work_supplies::take_unit_of_quality(
                self, crate::work_supplies::Source::Ground(drop), kind, id, Some(quality), 0),
            ItemSource::Container(box_id, ..) => {
                let now = self.tick_count;
                let st = self.furniture.iter_mut().find(|f| f.id == box_id && f.built)?.storage.as_mut()?;
                let at = st.installation_claims.iter().position(|(fid, item)| {
                    *fid == id && item.resource_id() == kind && item.quality == quality && item.maker == maker
                        && item.build_voxels == 0 && !item.food.expired(now)
                })?;
                let item = st.installation_claims.swap_remove(at).1;
                self.ledger.mark_dirty();
                Some(item)
            }
        }
    }

    //货柜被拆或搬运中断时，让成品在实际位置落地并继续归原订单领取。
    fn drop_installation_item(&mut self, id: u32, item: CarriedItem, cell: IVec3, owner: u8, expected: Delivery) {
        let target = self.furniture.iter().position(|f| f.id == id && !f.built && f.delivery == expected
            && f.owner == owner && self.resources.find(&f.uri) == Some(item.resource_id()));
        let cell = if self.terrain.is_walkable(cell.x, cell.y, cell.z) { cell } else {
            crate::scheduler::drop_cells(self, cell, 1, None).into_iter().next().unwrap_or(cell)
        };
        let at = place_owned_resource(self, item.resource_id(), cell, None, Some(owner));
        let d = &mut self.dropped_items[at];
        d.quality = item.quality;
        d.maker = item.maker;
        d.component_id = item.component_id.or(d.component_id);
        d.food = item.food;
        d.build_voxels = item.build_voxels;
        if let Some(idx) = target {
            d.reserved_by = Some(id);
            self.furniture[idx].delivery = Delivery::Waiting(ItemSource::Ground(d.id));
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //将中断搬运的成品从工人手中归还给蓝图。
    pub(crate) fn return_installation(&mut self, id: u32, who: u32) {
        let expected = Delivery::Carrying(who);
        if let Some(f) = self.furniture.iter().find(|f| f.id == id && !f.built && f.delivery == expected)
            && let Some(c) = self.citizens.iter_mut().find(|c| c.id == who)
            && c.carrying == self.resources.find(&f.uri) && c.carrying_quality == f.quality && c.carrying_maker == f.maker
            && let Some(item) = c.take_hand_cargo() {
            let (cell, owner) = (c.cell_pos(), f.owner);
            self.drop_installation_item(id, item, cell, owner, expected);
        }
    }

    //取消蓝图只解锁实物，原箱和地面货位都保留原件。
    pub(crate) fn cancel_installation(&mut self, id: u32, source: ItemSource) {
        let (owner, kind) = match source {
            ItemSource::Ground(drop) => {
                let Some(i) = self.dropped_items.iter().position(|d| d.id == drop && d.reserved_by == Some(id)) else { return; };
                let d = &mut self.dropped_items[i];
                d.reserved_by = None;
                d.haul_retry_at = 0.0;
                (self.drop_owner(&self.dropped_items[i]), self.dropped_items[i].kind)
            }
            ItemSource::Container(box_id, ..) => {
                let Some(f) = self.furniture.iter_mut().find(|f| f.id == box_id) else { return; };
                let Some(st) = f.storage.as_mut() else { return; };
                let Some(at) = st.installation_claims.iter().position(|(fid, _)| *fid == id) else { return; };
                let item = st.installation_claims.swap_remove(at).1;
                let kind = item.resource_id();
                //食物的份数与期限单独保管，成品不能并入施工余料。
                if item.component_id.is_none() && item.food.expires_at == 0 && item.food.portions == 0 && self.resources.get(kind).meta.food.is_none()
                    && let Some(stack) = st.items.iter_mut().find(|s| s.component_id.is_none() && s.resource_id() == kind
                        && s.food == item.food && s.quality == item.quality && s.maker == item.maker
                        && s.build_voxels == 0 && s.stacks_left < u16::MAX)
                {
                    stack.stacks_left += 1;
                } else {
                    st.items.push(item);
                }
                (f.owner, kind)
            }
        };
        if self.resources.get(kind).meta.equipment.is_some() { self.equipment_dirty = true; }
        self.workshop_stock_added(owner, kind);
    }
}

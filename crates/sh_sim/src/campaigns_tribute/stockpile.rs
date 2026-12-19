use glam::{IVec3, Vec3};
use sh_assets::vanilla::goblin_tribute::{CampStockpile, Rules};

use super::{GameWorld, MonsterKind, ResourceId, mission::{Action, Member}};
use crate::storage::{CarriedItem, ItemQuality};
use crate::SimEvent;

//移动目标与实际扣货共用同一份货位约束，居民预约后窃贼必须重选。
fn loose_in_zone(world: &GameWorld, index: usize, zone: u32) -> bool {
    let item = &world.dropped_items[index];
    item.reserved_by.is_none() && item.stored_slot.and_then(|s| world.stockpile_slots.get(s))
        .is_some_and(|slot| slot.zone_id == zone && slot.occupied_by == Some(item.id))
}

impl GameWorld {
    //原版预置物从横纵偏移一格处开始摆放，空格与实物分开排列，依次接收后续物资。
    pub(crate) fn install_raid_stores(&mut self, id: u32, stores: &[CampStockpile]) {
        let i = self.enemy_camps.iter().position(|c| c.id == id).unwrap();
        let center = self.enemy_camps[i].center;
        let mut stock = Vec::new();
        let mut empty = Vec::new();
        let mut goods = Vec::new();
        for store in stores {
            let [w, h] = store.size.map(i32::from);
            let [fw, fh] = store.filled.map(i32::from);
            let (x0, z0) = ((w - fw).min(1), (h - fh).min(1));
            for x in 0..w {
                for z in 0..h {
                    let dx = store.offset[0] - w / 2 + x;
                    let dz = store.offset[1] - h / 2 + z;
                    let Some(p) = self.formation_ground(center, dx as f32, dz as f32) else { continue };
                    let cell = Vec3::from_array(p).floor().as_ivec3();
                    if p == center || self.stockpile_lookup.contains_key(&cell)
                        || self.is_plot_blocked_by_obstacle(cell) || stock.contains(&cell) || empty.contains(&cell) { continue; }
                    if let Some(kind) = store.initial && (x0..x0 + fw).contains(&x) && (z0..z0 + fh).contains(&z) {
                        stock.push(cell);
                        goods.push(CarriedItem::new(kind, ItemQuality::Normal, 1));
                    } else {
                        empty.push(cell);
                    }
                }
            }
        }
        stock.extend(empty);
        self.enemy_camps[i].stolen_loot = goods;
        self.enemy_camps[i].stores = stock;
    }

    //客户端读取敌营里实际存放的物品，不把它们当成本城可用库存。
    pub fn raid_store_items(&self) -> impl Iterator<Item = (IVec3, ResourceId)> + '_ {
        self.enemy_camps.iter().flat_map(|c| {
            c.stores.iter().copied().zip(c.stolen_loot.iter().map(|item| item.resource_id()))
        })
    }

    //酋长阵亡或狼笼消失时释放该营地库存，后续清剿不会再次掉落相同的物品。
    pub(crate) fn release_raid_stores(&mut self, id: u32) {
        let Some(camp) = self.enemy_camps.iter_mut().find(|c| c.id == id) else { return };
        let owner = camp.owner;
        let slots = std::mem::take(&mut camp.stores);
        let contents = std::mem::take(&mut camp.stolen_loot);
        for (slot, item) in slots.into_iter().zip(contents) {
            crate::scheduler::drop_carried_for(self, slot, item, Some(owner));
        }
    }

    //从营地到堆场边界的距离决定先后顺序，不选邻城、空仓或不可达的地面。
    pub(super) fn closest_raid_zone(&self, owner: u8, origin: IVec3) -> Option<(u32, IVec3)> {
        let mut best = None;
        for zone in self.stockpile_zones.iter().filter(|z| z.owner == owner) {
            let mut nearest = None;
            let mut occupied = false;
            for slot in self.stockpile_slots.iter().filter(|s| s.zone_id == zone.id) {
                if !self.topology.are_connected(origin, slot.cell) { continue; }
                occupied |= slot.occupied_by.is_some();
                let d = (slot.cell - origin).length_squared();
                if nearest.is_none_or(|(old, _)| d < old) { nearest = Some((d, slot.cell)); }
            }
            if occupied && let Some((d, cell)) = nearest
                && best.is_none_or(|(old, _, _)| d < old) {
                best = Some((d, zone.id, cell));
            }
        }
        best.map(|(_, id, cell)| (id, cell))
    }

    //窃贼从未预约的实物中等概率挑选，破坏者按原物价值选最便宜的一件。
    pub(super) fn raid_item(&mut self, zone: u32, stealing: bool, claimed: &[u32], from: IVec3) -> Option<(u32, IVec3)> {
        let mut choices = Vec::new();
        for (i, item) in self.dropped_items.iter().enumerate() {
            if loose_in_zone(self, i, zone) && !claimed.contains(&item.id) && self.topology.are_connected(from, item.cell) {
                choices.push(i);
            }
        }
        if choices.is_empty() { return None; }
        let i = if stealing {
            choices[self.loot_count([0, choices.len() as u32 - 1]) as usize]
        } else {
            choices.into_iter().min_by_key(|&i| self.resources.get(self.dropped_items[i].kind).meta.net_worth_gold)?
        };
        let item = &self.dropped_items[i];
        Some((item.id, item.cell))
    }

    //交到营地才产生失窃心情，窃贼在途中被击退时仍可追回原件。
    pub(super) fn deposit_raid_item(&mut self, hi: usize, ci: usize, member: &mut Member, rules: &Rules) {
        let owner = self.enemy_camps[ci].owner;
        let slot = self.enemy_camps[ci].stolen_loot.len();
        let Some(&goal) = self.enemy_camps[ci].stores.get(slot) else { return; };
        let h = &mut self.hostiles[hi];
        if member.goal != goal { member.action = None; }
        member.direct(h, goal);
        if !member.adjacent(h, &self.terrain) { return; }
        if member.action.is_none() {
            let delta = goal.as_vec3() + Vec3::splat(0.5) - Vec3::from_array(h.pos);
            h.yaw = delta.x.atan2(delta.z);
            h.path.clear();
            member.action = Some((Action::Putdown, self.sim_time));
            return;
        }
        member.action = None;
        let item = h.carried_loot.take().unwrap();
        self.enemy_camps[ci].stolen_loot.push(item);
        self.events.push(SimEvent::ItemDelivered { pos: Vec3::from_array(h.pos), kind: item.resource_id(), animated: false });
        let thoughts = self.resources.vanilla.as_ref().map(|v| &v.traits_thoughts);
        for c in self.citizens.iter_mut().filter(|c| c.owner == owner && c.race != crate::CitizenRace::Construct) {
            crate::survival::add_vanilla_thought(c, thoughts, &rules.orders.theft_thought, "堆场的物资被偷走了", -2, 48.0);
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //到达货位后复核物品编号。破坏者做完工作动作才真正移除货物。
    pub(super) fn handle_raid_item(&mut self, hi: usize, zone: u32, member: &mut Member, rules: &Rules) {
        let h = &mut self.hostiles[hi];
        if !member.adjacent(h, &self.terrain) { return; }
        let Some(i) = self.dropped_items.iter().position(|d| Some(d.id) == member.item)
            .filter(|&i| loose_in_zone(self, i, zone)) else {
            member.clear_item();
            return;
        };
        let h = &mut self.hostiles[hi];
        h.path.clear();
        let pos = Vec3::from_array(h.pos);
        let dest = self.dropped_items[i].pos;
        h.yaw = (dest.x - pos.x).atan2(dest.z - pos.z);
        if h.kind == MonsterKind::GoblinBannerman {
            if h.attack_cd > 0.0 || h.target_citizen.is_some() { return; }
            if member.swings < rules.orders.smash_actions {
                member.swings += 1;
                member.action = Some((Action::Work, self.sim_time));
                self.events.push(SimEvent::GoblinWork { pos, yaw: h.yaw });
                return;
            }
        }
        let item = self.dropped_items.swap_remove(i);
        self.stockpile_slots[item.stored_slot.unwrap()].occupied_by = None;
        if h.kind.is_thief() {
            h.carried_loot = Some(item.as_carried());
            member.action = Some((Action::Pickup, self.sim_time));
            self.events.push(SimEvent::ItemPickedUp { pos: dest });
        } else {
            self.events.push(SimEvent::ObjectDestroyed { pos: dest });
        }
        member.clear_item();
        h.repath_timer = 0.0;
        self.ledger.mark_dirty();
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }
}

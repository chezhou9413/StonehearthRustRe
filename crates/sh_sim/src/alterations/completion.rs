use sh_assets::i18n as lang;
use super::{Alter, GameWorld, ResourceId, Site};
use crate::{PlacedFurniture, calendar::TICKS_PER_HOUR, storage::ItemQuality};

//额外权重留给尚未完成的毛坯，普通礼品组的额外权重为零。
fn choose<'a, T>(w: &mut GameWorld, items: &'a [(T, u16)], repeat: u16) -> Option<&'a T> {
    let total = u32::from(repeat) + items.iter().map(|x| u32::from(x.1)).sum::<u32>();
    let mut draw = w.next_rand_u32() % total;
    for (item, weight) in items {
        if draw < u32::from(*weight) { return Some(item); }
        draw -= u32::from(*weight);
    }
    None
}

impl GameWorld {
    //乐器只改变本城的配乐，拆走时提前结束。
    pub fn active_instrument(&self, owner: u8) -> Option<u16> {
        let (_, index, end) = self.town(owner).story.gm.instrument?;
        (self.tick_count < end).then_some(index)
    }

    //天然石块和原木失去采集碰撞后，现场安放制品。占地不足时保留可搬运的实物。
    fn shape_resource(&mut self, owner: u8, idx: usize, target: &str) {
        let node = &self.harvest_nodes[idx];
        let (id, cell, yaw, quality) = (node.id, node.cell, node.yaw, node.quality);
        if let Some((min, max)) = node.collision_bounds() { self.terrain.remove_collision_box(min, max); }
        self.finish_harvest_removals(&[id].into());
        let key = self.resources.find(target).unwrap();
        if !self.installation_fits(key, cell, yaw, None, None, None) {
            self.drop_gathered_items(owner, cell, vec![(key, quality)]);
            return;
        }
        let blocks = self.resources.get(key).meta.furniture.as_ref().unwrap().blocks_walk;
        let mut f = PlacedFurniture::new(self.alloc_entity_id(), target.to_owned(), cell, yaw, true, blocks, None);
        f.owner = owner;
        f.quality = quality;
        f.init_storage(&self.resources);
        f.sync_occupancy(&mut self.terrain, &self.resources, true);
        self.furniture.push(f);
        self.spatial.layout.furniture += 1;
        self.ledger.mark_dirty();
    }

    //更换柜体前取消在途存取，清出内容物并保留原有品质和所属建筑。
    fn rebuild_counter(&mut self, idx: usize, target: String) {
        let idx = if self.furniture[idx].storage.is_some() {
            let mut old = self.remove_furniture_raw(idx);
            let storage = old.storage.take();
            old.sync_occupancy(&mut self.terrain, &self.resources, true);
            self.furniture.push(old.clone());
            old.storage = storage;
            self.empty_removed_storage(old);
            self.furniture.len() - 1
        } else { idx };
        self.replace_fixture(idx, target);
        self.cabinet_opened(idx);
    }

    //返回假时需要再派一轮工人，毛坯和下一轮次数随家具保存。
    pub(super) fn complete_alteration(&mut self, owner: u8, site: Site, index: u16, action: &Alter<ResourceId>) -> bool {
        let idx = match site {
            Site::Node(i) => {
                if let Some(target) = &action.target { self.shape_resource(owner, i, target); }
                else {
                    let id = self.harvest_nodes[i].id;
                    self.growing_saplings.retain(|s| s.id != id);
                }
                return true;
            }
            Site::Fixture(i) => i,
        };
        let f = &self.furniture[idx];
        let (cell, id) = (f.cell, f.id);
        if let Some(device) = &action.device {
            use sh_assets::encounters::devices::Device;
            match device {
                Device::Weather { models, blocked, .. } => return self.operate_weather_device(idx, action.inputs[0], models.len() as u8, blocked),
                Device::Recycler => { self.finish_recycling(idx); return true; }
                _ => unreachable!("{}", lang::tr("sim.alterations.immediate_orders_send_workers")),
            }
        }
        if let Some(s) = &action.sculpture {
            if f.sculpture.is_none() {
                self.furniture[idx].sculpture = Some(index);
                return false;
            }
            let Some(target) = choose(self, &s.products, s.repeat) else { return false };
            self.replace_fixture(idx, target.clone());
        } else if let Some(target) = &action.target {
            self.rebuild_counter(idx, target.clone());
        } else if let Some(m) = &action.music {
            let end = self.tick_count + u64::from(m.hours) * TICKS_PER_HOUR;
            self.town_mut(owner).story.gm.instrument = Some((id, index, end));
        } else if !action.keep {
            let removed = self.remove_furniture_raw(idx);
            self.empty_removed_storage(removed);
            self.ledger.mark_dirty();
        }
        if !action.drops.is_empty() {
            let mut drops = Vec::new();
            for group in &action.drops {
                let [lo, hi] = group.rolls;
                let count = u32::from(lo) + self.next_rand_u32() % (1 + u32::from(hi - lo));
                for _ in 0..count {
                    let &item = choose(self, &group.items, 0).unwrap();
                    drops.push((item, ItemQuality::Normal));
                }
            }
            self.drop_gathered_items(owner, cell, drops);
        }
        true
    }
}

use std::collections::BTreeMap;

use crate::storage::ItemQuality;
use crate::{CropId, GameWorld, ResourceId};

//选种界面按种类和品质显示未预约的实物种子。
#[derive(Clone, Copy)]
pub struct SeedStock {
    pub crop: CropId,
    pub kind: ResourceId,
    pub quality: ItemQuality,
    pub count: u32,
    pub required: u32,
}

impl GameWorld {
    //散籽仍能单独栽种，只有存在对应农田种子包时才提供留种入口。
    pub fn field_seed(&self, owner: u8, kind: ResourceId) -> Option<(&str, u32)> {
        let &(pack, amount) = self.recipe_book.field_seeds[self.player_kingdom(owner) as usize].get(&kind)?;
        let key = self.resources.get(pack).meta.unlock_crop.as_deref()?;
        self.crops.find(key).map(|_| (key, amount))
    }

    //详情和使用操作都以未预约的本城散籽为准。
    pub fn loose_seed_stock(&self, owner: u8, kind: ResourceId) -> Option<(u32, u32)> {
        let (key, amount) = self.field_seed(owner, kind)?;
        if self.crop_known(owner, key) { return None; }
        Some((self.owned_count(owner, kind), amount))
    }

    //与领用命令共用整件和箱柜预约条件，同一品质的地面与仓柜存量合并显示。
    pub fn available_crop_seeds(&self, owner: u8) -> Vec<SeedStock> {
        let mut seeds = BTreeMap::new();
        let loose = &self.recipe_book.field_seeds[self.player_kingdom(owner) as usize];
        let mut raw = BTreeMap::new();
        let mut add = |kind: ResourceId, quality: ItemQuality, count: u32| {
            if loose.contains_key(&kind) {
                let entry = raw.entry(kind).or_insert((quality, 0));
                entry.0 = entry.0.min(quality);
                entry.1 += count;
            } else {
                *seeds.entry((kind, quality)).or_insert(0) += count;
            }
        };
        for d in &self.dropped_items {
            if d.reserved_by.is_none() && (self.resources.get(d.kind).meta.unlock_crop.is_some() || loose.contains_key(&d.kind))
                && self.drop_owner(d) == Some(owner) && self.intact_unit(d) {
                add(d.kind, d.quality, 1);
            }
        }
        for lot in self.free_box_items(owner) {
            if lot.units > 0 && (self.resources.get(lot.kind).meta.unlock_crop.is_some() || loose.contains_key(&lot.kind)) {
                add(lot.kind, lot.quality, lot.units);
            }
        }
        seeds.into_iter().filter_map(|((kind, quality), count)| {
            let key = self.resources.get(kind).meta.unlock_crop.as_deref()?;
            if self.crop_known(owner, key) { return None; }
            Some(SeedStock { crop: self.crops.find(key)?, kind, quality, count, required: 1 })
        }).chain(raw.into_iter().filter_map(|(kind, (quality, count))| {
            let (key, required) = self.field_seed(owner, kind)?;
            if self.crop_known(owner, key) { return None; }
            Some(SeedStock { crop: self.crops.find(key)?, kind, quality, count, required })
        })).collect()
    }
}

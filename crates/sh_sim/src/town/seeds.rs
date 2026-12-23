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
}

impl GameWorld {
    //与领用命令共用整件和箱柜预约条件，同一品质的地面与仓柜存量合并显示。
    pub fn available_crop_seeds(&self, owner: u8) -> Vec<SeedStock> {
        let mut seeds = BTreeMap::new();
        for d in &self.dropped_items {
            if d.reserved_by.is_none() && self.resources.get(d.kind).meta.unlock_crop.is_some()
                && self.drop_owner(d) == Some(owner) && self.intact_unit(d) {
                *seeds.entry((d.kind, d.quality)).or_insert(0) += 1;
            }
        }
        for lot in self.free_box_items(owner) {
            if lot.units > 0 && self.resources.get(lot.kind).meta.unlock_crop.is_some() {
                *seeds.entry((lot.kind, lot.quality)).or_insert(0) += lot.units;
            }
        }
        seeds.into_iter().filter_map(|((kind, quality), count)| {
            let key = self.resources.get(kind).meta.unlock_crop.as_deref()?;
            if self.crop_known(owner, key) { return None; }
            Some(SeedStock { crop: self.crops.find(key)?, kind, quality, count })
        }).collect()
    }
}

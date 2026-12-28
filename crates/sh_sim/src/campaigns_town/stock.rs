use sh_assets::vanilla::MaterialMask;

use crate::storage::{CarriedItem, ItemQuality};
use crate::{GameWorld, ResourceId};

impl GameWorld {
    //晋级只核验本城持有的成品，工坊、药柜、搬运途中和营地账本都按库存面板的归属计数。
    pub(crate) fn trial_owned_item(&self, owner: u8, uri: &str) -> u32 {
        let Some(id) = self.resources.find(uri) else { return 0 };
        let mut count = self.undeployed_units(owner, id);
        self.visit_reserves(|player, key, units, _| {
            if player == owner && units > 0 && !key.starts_with("unlocked:") && self.resources.find(key) == Some(id) {
                count += units;
            }
        });
        count
    }

    //熟食按实物篮数统计，已预约或吃过几份都不影响仍在原地的篮子。
    pub(crate) fn trial_prepared_food(&self, owner: u8) -> u32 {
        let mask = MaterialMask(MaterialMask::PREPARED_FOOD);
        let matches = |id: ResourceId| self.resources.get(id).meta.material_mask.intersects(mask);
        let mut count = self.dropped_items.iter().filter(|d| {
            matches(d.kind) && self.drop_owner(d) == Some(owner) && d.build_voxels == 0
                && !d.food.expired(self.tick_count)
                && self.resources.get(d.kind).meta.food.as_ref().is_none_or(|_| d.food.portions > 0)
        }).count() as u32;
        let units = |item: &CarriedItem| {
            let kind = item.resource_id();
            if item.build_voxels != 0 || !matches(kind) || item.food.expired(self.tick_count) {
                return 0;
            }
            let stacks = u32::from(item.stacks_left);
            if item.food.portions == 0 && self.resources.get(kind).meta.food.is_some() {
                stacks.saturating_sub(1)
            } else {
                stacks
            }
        };
        for f in self.furniture.iter().filter(|f| f.owner == owner) {
            let Some(storage) = &f.storage else { continue };
            count += storage.items.iter().chain(storage.installation_claims.iter().map(|(_, item)| item))
                .map(&units).sum::<u32>();
        }
        count + self.traders.iter().filter(|t| t.owner == owner).flat_map(|t| &t.escrow)
            .map(units).sum::<u32>()
    }

    //按城镇总清单核对品质，搬运、临时寄存和部署都不改变物品归属。
    pub(crate) fn trial_quality_items(&self, owner: u8, minimum: ItemQuality) -> u32 {
        let mut total = 0;
        self.visit_inventory(|player, _, quality, units, _| {
            if player == owner && quality >= minimum { total += units; }
        });
        total
    }
}

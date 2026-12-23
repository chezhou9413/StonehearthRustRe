use sh_assets::vanilla::MaterialMask;

use crate::storage::{CarriedItem, ItemQuality};
use crate::{GameWorld, ResourceId};

impl GameWorld {
    //熟食按实物篮数统计，已预约或吃过几份都不影响仍在原地的篮子。
    pub(crate) fn trial_prepared_food(&self, owner: u8) -> u32 {
        let mask = MaterialMask(MaterialMask::PREPARED_FOOD);
        self.trial_units(owner, false, |id| self.resources.get(id).meta.material_mask.intersects(mask))
    }

    //指定货物必须已经进入本城公共仓储或交易暂存区。
    pub(crate) fn trial_stored_item(&self, owner: u8, uri: &str) -> u32 {
        let Some(id) = self.resources.find(uri) else { return 0 };
        if !self.resources.get(id).meta.shop_sellable { return 0; }
        self.trial_units(owner, true, |kind| kind == id)
    }

    //仅核验本城拥有量，公共仓储要求容器已落位且食物整件未开封。
    fn trial_units(&self, owner: u8, public_only: bool, matches: impl Fn(ResourceId) -> bool) -> u32 {
        let mut count = self.dropped_items.iter().filter(|d| {
            if !matches(d.kind) || self.drop_owner(d) != Some(owner) {
                return false;
            }
            if public_only {
                d.stored_slot.is_some() && self.intact_unit(d)
            } else {
                d.build_voxels == 0
                    && !d.food.expired(self.tick_count)
                    && self.resources.get(d.kind).meta.food.as_ref().is_none_or(|_| d.food.portions > 0)
            }
        }).count() as u32;
        let units = |item: &CarriedItem| {
            let kind = item.resource_id();
            if item.build_voxels != 0 || !matches(kind) || item.food.expired(self.tick_count) {
                return 0;
            }
            let stacks = u32::from(item.stacks_left);
            let Some(spec) = self.resources.get(kind).meta.food.as_ref() else {
                return stacks;
            };
            if public_only {
                if item.food.portions < item.food.full_portions(spec) {
                    stacks.saturating_sub(1)
                } else {
                    stacks
                }
            } else if item.food.portions == 0 {
                stacks.saturating_sub(1)
            } else {
                stacks
            }
        };
        for f in self.furniture.iter().filter(|f| f.owner == owner) {
            let Some(storage) = &f.storage else { continue };
            if public_only && (!f.built || !self.public_stock_storage(&f.uri)) { continue; }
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

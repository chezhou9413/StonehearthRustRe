use sh_assets::defs::{ResourceCatalog, ResourceId};

use super::ItemQuality;
use crate::{GameWorld, JobId, MAX_TOWNS, town::TownScores};

//全量盘点只使用分城库存。施工期间另记尚未入账的整件消耗。
#[derive(Debug, Clone)]
pub struct TownInventoryLedger {
    dirty: bool,
    spent: [TownScores; MAX_TOWNS],
}

impl Default for TownInventoryLedger {
    fn default() -> Self {
        Self { dirty: true, spent: [TownScores::default(); MAX_TOWNS] }
    }
}

impl TownInventoryLedger {
    //物品增减或归属改变后，在下一个模拟步统一盘点。
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    //完整盘点已经包含此前消耗的材料，不能再扣一次。
    pub(crate) fn reconciled(&mut self) {
        self.dirty = false;
        self.spent.fill(TownScores::default());
    }

    //整料第一次使用后变成余料，之后的砌筑只改变建筑价值。
    pub(crate) fn spend_material(&mut self, owner: u8, resources: &ResourceCatalog, id: ResourceId, quality: ItemQuality) {
        if self.dirty { return; }
        //若扩展建材本身提供城镇祝福，需重新判断是否还持有同类信物。
        if resources.get(id).meta.town_bonus.is_some() {
            self.mark_dirty();
            return;
        }
        let spent = &mut self.spent[owner as usize];
        spent.items += 1;
        spent.add_item_worth(resources, id, quality, 1);
    }
}

impl GameWorld {
    //普通砌筑直接使用构件索引的最新总价，农牧和人口仍按每秒更新。
    pub(crate) fn settle_inventory(&mut self) {
        let _timing = sh_assets::profile::subsystem("sim.storage.inventory_statistics", concat!(module_path!(), "::settle_inventory"));
        if self.ledger.dirty || self.tick_count % 20 == 1 {
            self.refresh_player_summaries();
            return;
        }
        for player in &mut self.players {
            let i = player.player_id as usize;
            let town = &mut self.towns[i];
            let built = self.spatial.buildings.worth[i];
            let spent = &mut self.ledger.spent[i];
            if spent.items == 0 && town.scores.buildings == built { continue; }
            //刚收获并直接投入施工的物品可能尚未计入上次盘点，此时按实物结账。
            if spent.items > town.scores.items || spent.inventory > town.scores.inventory || spent.edibles > town.scores.edibles {
                self.refresh_player_summaries();
                return;
            }
            let was_full = town.inventory_full();
            town.scores.items -= spent.items;
            town.scores.inventory -= spent.inventory;
            town.scores.edibles -= spent.edibles;
            *spent = TownScores::default();
            town.scores.buildings = built;
            player.net_worth = town.scores.net_worth();
            if was_full && !town.inventory_full() {
                self.farm_requests[i] = true;
                self.job_requests[i].insert(JobId::Trapper);
            }
        }
    }
}

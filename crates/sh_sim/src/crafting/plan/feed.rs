use sh_assets::i18n as lang;
use super::{CraftOrderMode, CraftPlan, GameWorld, Planner, supplier};

impl GameWorld {
    //按当前牧场的畜种重查饲料，客户端不能指定其他城镇的货物或制作数量。
    pub(super) fn feed_plan(&self, owner: u8, pasture_id: u32) -> Result<CraftPlan, String> {
        let def = self.pasture_zones.iter().find(|p| p.owner == owner && p.id == pasture_id)
            .and_then(|p| p.definition(&self.resources)).filter(|d| d.feed_resource.is_some())
            .ok_or(lang::tr("sim.crafting.pastures_have_removed_animals_have"))?;
        let feed = def.feed_resource.unwrap();
        let choices: Vec<_> = def.feeds.keys().copied().collect();
        let bags = self.town_feed_bags(owner, feed);
        if bags == 0 { return Err(lang::tr("sim.crafting.we_don_t_need_any").into()); }

        let mut stock = self.physical_stock(owner);
        self.add_incoming_products(owner, &mut stock);
        let mut planner = Planner::new(self, owner, None, stock);
        //先按现货与排队产量计算要追加的饲料，避免通用食谱提前用掉指定作物。
        let extra = choices.iter().fold(bags, |n, f| n.saturating_sub(planner.stock[f.0 as usize]));
        if extra > 0 && let Some((recipe, _)) = supplier::choose(&planner, &[feed], extra)
            && !self.workshops[recipe.job.index()].paused_for(owner, false) {
            planner.reserves.include(self, recipe, None, recipe.batches_for(feed, extra));
        }
        planner.assign_orders(None);
        let missing = planner.take_surplus(&choices, bags);
        planner.plan.feed_bags = bags;
        planner.plan.feed_missing = missing;
        //先追查已经排队的饲料单，只为尚未覆盖的整袋追加制作。
        planner.supply_linked();
        if missing > 0 && planner.plan.full.is_empty() {
            if let Some((recipe, _)) = supplier::choose(&planner, &[feed], missing) {
                if self.workshops[recipe.job.index()].paused_for(owner, false) {
                    planner.plan.gap(&self.resources.get(feed).display_name, missing, &[feed], Some(recipe.job));
                    return Ok(planner.plan);
                }
                let batches = recipe.batches_for(feed, missing);
                planner.prepare(recipe, batches, None);
                planner.supply_linked();
                if planner.plan.full.is_empty() {
                    planner.append(recipe, CraftOrderMode::Make(batches));
                }
            } else {
                planner.plan.gap(&self.resources.get(feed).display_name, missing, &[feed], None);
            }
        }
        Ok(planner.plan)
    }
}

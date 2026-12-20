use sh_assets::i18n as lang;
use sh_assets::building_template::BuildMaterial;
use super::{materials, CraftOrderMode, CraftPlan, GameWorld, Planner, ResolvedRecipe, ResourceId};

//扣完工地实物后，尚需由在途成品、现有工单或新配方提供的物品。
struct Need {
    item: ResourceId,
    material: Option<BuildMaterial>,
    count: u32,
}

impl GameWorld {
    //工地只提交选中编号和合并范围，来访玩家无法替另一座城申请备料。
    pub(super) fn construction_plan(&self, owner: u8, site_id: u32, town: bool) -> Result<CraftPlan, String> {
        let site = self.buildings.iter().find(|s| s.id == site_id && s.owner == owner && s.can_restock())
            .ok_or(lang::tr("sim.crafting.construction_site_completed_longer_available"))?;
        let mut stock = self.physical_stock(owner);
        let demand = materials::collect(self, site, town, &mut stock);
        let mut planner = Planner::new(self, owner, None, stock);
        planner.assign_orders(None);
        planner.plan.sites = demand.sites;
        for (name, count) in demand.manual { planner.plan.gap(&name, count, &[], None); }
        let mut needs = Vec::new();
        for (item, count) in demand.fixtures {
            needs.push(Need { item, material: None, count });
        }
        for mat in self.resources.building_materials() {
            let count = demand.materials[mat.slot()];
            if count > 0 {
                needs.push(Need { item: self.resources.building_resource(mat).id, material: Some(mat), count });
            }
        }
        planner.prepare_site(needs);
        Ok(planner.plan)
    }
}

impl<'a> Planner<'a> {
    //先扣施工会直接用到的预计产量，剩下的才能作为工坊原料。替代品也按实际来源追溯。
    fn reserve_site(&mut self, need: &Need) -> u32 {
        let mut left = self.take_surplus(&[need.item], need.count);
        if let Some(mat) = need.material && left > 0 {
            for def in &self.world.resources.items {
                if def.id == need.item || self.stock[def.id.0 as usize] == 0 { continue; }
                if self.world.matches_build_material(def.id, mat) {
                    left = self.take_surplus(&[def.id], left);
                    if left == 0 { break; }
                }
            }
        }
        left
    }

    //结构用料沿用建材定义指定的工坊，家具与门窗沿用开工时的配方权限。
    fn site_recipe(&self, need: &Need) -> Option<&'a ResolvedRecipe> {
        let job = match need.material {
            Some(mat) => Some(self.world.building_crafter(mat)?),
            None => None,
        };
        self.world.blueprint_recipe(self.owner, need.item, job)
            .filter(|recipe| recipe.produces.is_empty() || recipe.net_output(need.item) > 0)
    }

    //先把工地必需的成品与新工单逐一配对，再共同分配原料和追查已有工单。
    fn prepare_site(&mut self, needs: Vec<Need>) {
        let mut extra = vec![0u32; self.world.resources.len()];
        let mut orders = Vec::new();
        let mut manual = Vec::new();
        for need in needs {
            let missing = self.reserve_site(&need);
            let left = self.world.take_build_output(&mut extra, need.item, need.material, missing);
            if left == 0 { continue; }
            let Some(recipe) = self.site_recipe(&need) else {
                manual.push((need.item, need.material, left, None));
                continue;
            };
            if self.world.workshops[recipe.job.index()].paused(self.owner) {
                manual.push((need.item, need.material, left, Some(recipe.job)));
                continue;
            }
            let batches = recipe.batches_for(need.item, left);
            orders.push((recipe, batches));
            for (i, &(id, _)) in recipe.produces.iter().enumerate() {
                if recipe.produces[..i].iter().any(|&(other, _)| other == id) { continue; }
                let produced = recipe.net_output(id).saturating_mul(batches);
                let spare = produced.saturating_sub(if id == need.item { left } else { 0 });
                let total = &mut extra[id.0 as usize];
                *total = total.saturating_add(spare);
            }
        }
        for (id, material, count, paused) in manual {
            let left = self.world.take_build_output(&mut extra, id, material, count);
            if left > 0 {
                let name = &self.world.resources.get(id).display_name;
                let mut choices = vec![id];
                if let Some(mat) = material {
                    choices.extend(self.world.resources.items.iter().filter(|def| def.id != id
                        && self.world.matches_build_material(def.id, mat)).map(|def| def.id));
                }
                self.plan.gap(name, left, &choices, paused);
            }
        }
        let mut pending = Vec::new();
        for (recipe, batches) in orders {
            let missing = self.claim(recipe, batches, None, None);
            pending.push((recipe, batches, missing));
        }
        self.supply_linked();
        for (recipe, batches, missing) in pending {
            if !self.plan.full.is_empty() { break; }
            self.expand(recipe, missing);
            self.supply_linked();
            if self.plan.full.is_empty() { self.append(recipe, CraftOrderMode::Make(batches)); }
        }
    }
}

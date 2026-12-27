use sh_assets::i18n::ExpectText as _;
use sh_assets::vanilla::MaterialMask;

use crate::{Citizen, ConstructionPhase, ConstructionSite, CraftOrder, GameWorld, JobId, KingdomKind, PlacedFurniture, SiteFixture};

//开局引导随世界保存，读取进度后按实际工地和时间继续。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum IntroTutorial {
    Inactive,
    Invitation,
    Harvest { logs: u8 },
    HarvestComplete,
    ExplainStockpile,
    Stockpile,
    ExplainCarpenter,
    Carpenter,
    TownCrafters,
    AwaitCarpenter,
    ExplainBench,
    CraftBench,
    ExplainPlacement,
    PlaceBench,
    Complete,
    Homestead,
    Settled,
}

impl IntroTutorial {
    //教程索引只为优势王国定义了开局引导。
    pub fn new(kingdom: KingdomKind) -> Self {
        if kingdom == KingdomKind::Ascendancy { Self::Invitation } else { Self::Inactive }
    }
}

impl GameWorld {
    //说明、进度和实际达标共用开局时加载的采木目标。
    pub fn tutorial_log_target(&self) -> u8 {
        self.resources.vanilla.as_ref().expect_text("sim.tutorial.unloaded_starter_rule").embark.tutorial_log_target
    }

    //配方、家具目录和建造引导使用同一个工作台标识。
    pub fn tutorial_bench(&self) -> &str {
        &self.resources.vanilla.as_ref().expect_text("sim.tutorial.unloaded_starter_rule").embark.tutorial_workbench
    }

    //教程高亮和工单追踪按实际产物识别木匠工作台。
    pub fn tutorial_bench_recipe(&self, recipe: &crate::ResolvedRecipe) -> bool {
        self.resources.get(recipe.primary_item()).uri == self.tutorial_bench()
    }

    //选址、标记树木和清点实物共用木材条件。
    pub(crate) fn tutorial_wood(&self, id: crate::ResourceId) -> bool {
        let mask = MaterialMask(MaterialMask::WOOD | MaterialMask::RESOURCE);
        id == self.resources.wood || self.resources.get(id).meta.material_mask.contains_all(mask)
    }

    //优先找附近尚未标记且有工人能到达的木材，已标记的目标只供查看。
    pub fn tutorial_wood_source(&self) -> Result<&crate::HarvestNode, crate::HarvestBlock> {
        self.nearest_harvest_source(0, self.camp_center, |id| self.tutorial_wood(id))
    }

    //引导只检查本城木材实物。转运时按归属计入手持和背包，房屋、家具不计作原木。
    fn tutorial_logs(&self) -> u8 {
        let wood = |id| self.tutorial_wood(id);
        let mut count = self.dropped_items.iter()
            .filter(|d| d.build_voxels == 0 && wood(d.kind) && self.drop_owner(d) == Some(0)).count() as u32;
        for f in self.furniture.iter().filter(|f| f.owner == 0) {
            if let Some(storage) = &f.storage {
                count += storage.items.iter().filter(|i| i.build_voxels == 0 && wood(i.resource_id()))
                    .map(|i| u32::from(i.stacks_left)).sum::<u32>();
            }
        }
        for c in &self.citizens {
            if c.hand_owner() == 0 {
                count += u32::from(c.carrying_voxels == 0 && c.carrying.is_some_and(wood));
            }
            if c.work_player() == 0 {
                count += c.packed_items().filter(|i| i.build_voxels == 0 && wood(i.resource_id()))
                    .map(|i| u32::from(i.stacks_left)).sum::<u32>();
            }
        }
        count.min(u32::from(self.tutorial_log_target())) as u8
    }

    //盖章后等居民拿到锯子并完成转职，途中取消时恢复委任提示。
    pub fn tutorial_apprentice(&self) -> Option<&Citizen> {
        self.citizens.iter().find(|c| c.owner == 0 && c.pending_promotion() == Some(JobId::Carpenter))
    }

    //独立摆放从预约到安装一直定位同一张蓝图。
    pub fn tutorial_pending_bench(&self) -> Option<&PlacedFurniture> {
        let bench = self.tutorial_bench();
        self.furniture.iter().find(|f| f.owner == 0 && !f.built && f.uri == bench)
    }

    //建筑内的配件需已领料才算，定位和引导进度共用同一处工地。
    pub fn tutorial_bench_site(&self) -> Option<(&ConstructionSite, &SiteFixture)> {
        let bench = self.tutorial_bench();
        self.buildings.iter().filter(|b| b.owner == 0
            && !matches!(b.phase, ConstructionPhase::Designing | ConstructionPhase::Demolishing | ConstructionPhase::Completed))
            .find_map(|b| b.fixtures.iter().find(|f| !f.placed && f.uri == bench
                && (f.delivered.is_some() || f.delivered_reserve.is_some() || b.free_build)).map(|f| (b, f)))
    }

    //两种安装方式共用等待状态，撤单后重新检查实物库存。
    pub fn tutorial_bench_blueprint(&self) -> bool {
        self.tutorial_pending_bench().is_some() || self.tutorial_bench_site().is_some()
    }

    //工位上尚未收取的成品仍依赖派工，只有工人已经拿走的工作台才算在途。
    pub fn tutorial_bench_carrier(&self) -> Option<&Citizen> {
        let bench = self.resources.vanilla.as_ref().expect_text("sim.tutorial.unloaded_starter_rule").tutorial_bench;
        self.citizens.iter().find(|c| {
            (c.hand_owner() == 0 && c.carrying_voxels == 0 && c.carrying == Some(bench))
                || (c.work_player() == 0
                    && c.packed_items().any(|i| i.build_voxels == 0 && i.resource_id() == bench))
        })
    }

    //多张同配方订单依次优先定位待收成品、在制批次、尚未领单的任务。
    pub fn tutorial_bench_order(&self) -> Option<&CraftOrder> {
        let queue = &self.workshops[JobId::Carpenter.index()];
        queue.visible_orders(0)
            .filter(|o| self.workshop_recipe(0, JobId::Carpenter, &o.recipe_id)
                    .is_some_and(|r| self.tutorial_bench_recipe(r)))
            .min_by_key(|o| queue.family(o.id)
                .map(|b| (b.products.is_empty(), b.assigned_to.is_none(), !b.on_bench(), o.paused))
                .min())
    }

    //已有工地优先于草稿，已竣工的建筑优先于施工中的建筑。道路和单独铺地不算房屋。
    pub fn tutorial_site(&self) -> Option<&ConstructionSite> {
        use sh_assets::building_template::BuildVoxelKind;
        self.buildings.iter().filter(|b| b.owner == 0 && b.phase != ConstructionPhase::Demolishing
            && b.voxels.iter().any(|v| matches!(v.kind, BuildVoxelKind::Wall | BuildVoxelKind::Roof)))
            .min_by_key(|b| match b.phase {
                ConstructionPhase::Completed => 0,
                ConstructionPhase::Designing => 2,
                _ => 1,
            })
    }

    //跨过午夜仍是第一夜，第二天日出后即可达标。
    pub fn first_dawn_passed(&self) -> bool {
        self.calendar.elapsed_days > 1 || (self.calendar.elapsed_days == 1
            && self.calendar.hour_f32() >= crate::calendar::SUNRISE_HOUR)
    }

    //确认分段说明。工具、配方和放置的完成条件仍由模拟状态决定。
    pub fn acknowledge_tutorial(&mut self) {
        use IntroTutorial::*;
        if !self.is_camp_placed { return; }
        self.tutorial = match self.tutorial {
            Invitation => Harvest { logs: 0 },
            HarvestComplete => ExplainStockpile,
            ExplainStockpile => Stockpile,
            ExplainCarpenter => Carpenter,
            TownCrafters => AwaitCarpenter,
            ExplainBench => CraftBench,
            ExplainPlacement => PlaceBench,
            Complete => Homestead,
            Settled => Inactive,
            _ => return,
        };
        self.advance_tutorial();
    }

    //按实际完成条件跳过提前做完的步骤，提交制作或摆放命令本身不会结算。
    pub fn advance_tutorial(&mut self) {
        use IntroTutorial::*;
        if !self.is_camp_placed { return; }
        loop {
            self.tutorial = match self.tutorial {
                Harvest { .. } => {
                    let logs = self.tutorial_logs();
                    if logs < self.tutorial_log_target() {
                        self.tutorial = Harvest { logs };
                        return;
                    }
                    HarvestComplete
                }
                ExplainStockpile | Stockpile if self.stockpile_zones.iter().any(|zone| zone.owner == 0) => ExplainCarpenter,
                Homestead if self.first_dawn_passed()
                    && self.tutorial_site().is_some_and(|b| b.phase == ConstructionPhase::Completed) => Settled,
                ExplainCarpenter | Carpenter | TownCrafters | AwaitCarpenter
                | ExplainBench | CraftBench | ExplainPlacement | PlaceBench => {
                    self.tutorial = self.workbench_step();
                    return;
                }
                _ => return,
            };
        }
    }

    //从实物逆推尚需完成的工作，撤销摆放、失去木匠或领工具中断时也能重新引导。
    fn workbench_step(&self) -> IntroTutorial {
        use IntroTutorial::*;
        let step = self.tutorial;
        if self.furniture.iter().any(|f| f.owner == 0 && f.built && f.uri == self.tutorial_bench()) {
            return Complete;
        }
        if self.tutorial_bench_blueprint() { return PlaceBench; }
        if self.installation_stock(0, self.tutorial_bench()) > 0 {
            return if step == PlaceBench { PlaceBench } else { ExplainPlacement };
        }
        if self.tutorial_bench_carrier().is_some() { return CraftBench; }
        if self.job_staff_stats(0, JobId::Carpenter).0 > 0 {
            return if matches!(step, CraftBench | PlaceBench | ExplainPlacement) || self.tutorial_bench_order().is_some() {
                CraftBench
            } else { ExplainBench };
        }
        if self.tutorial_apprentice().is_some() {
            return if step == AwaitCarpenter { AwaitCarpenter } else { TownCrafters };
        }
        if step == ExplainCarpenter { ExplainCarpenter } else { Carpenter }
    }
}

use super::HarvestDemand;
use crate::{Citizen, CitizenTask, FarmPlotCell, FarmPlotState, FarmWorkKind, GameWorld, HarvestNode, ResourceId};

//预计收获只参与派工评分，不写入库存或工坊可领货源。
pub(super) struct Expected {
    pub id: ResourceId,
    pub region: u32,
    pub portions: u16,
    pub in_transit: bool,
}

impl Expected {
    //接着采同一篮时只按手上已有的份数计算，途中改派也不会多算一篮。
    pub(super) fn active(world: &GameWorld, owner: u8) -> Vec<Self> {
        let mut items = Vec::new();
        for c in world.citizens.iter().filter(|c| c.work_player() == owner) {
            match c.task {
                CitizenTask::Harvest { node_id, .. } => {
                    if let Some(idx) = world.reserved_harvest(node_id, c) {
                        Self::node(world, c, &world.harvest_nodes[idx], &mut items);
                    }
                }
                CitizenTask::FarmWork { plot_idx, kind: FarmWorkKind::Harvest, .. } if c.carrying.is_none() => {
                    if let Some(plot) = world.farm_plots.get(plot_idx).filter(|p| p.reserved_by == Some(c.id)) {
                        Self::plot(world, c, plot, &mut items);
                    }
                }
                CitizenTask::FarmWork { .. } | CitizenTask::DropHarvest { .. } | CitizenTask::HaulDeliver { .. }
                    | CitizenTask::PuttingDown { .. } if c.carrying_food.harvest_stacks > 0 => {
                    if !world.delivering_fuel(c) && let Some(item) = c.hand_cargo() && world.intact_stack_units(&item) > 0 {
                        items.push(Self {
                            id: item.resource_id(), region: world.topology.region_of(c.cell_pos()),
                            portions: item.food.portions,
                            in_transit: !matches!(c.task, CitizenTask::FarmWork { .. }),
                        });
                    }
                }
                _ => {}
            }
        }
        items
    }

    //第一株只保证一份，达到整篮前可能转田、中断或遇到枯株。
    fn plot(world: &GameWorld, c: &Citizen, plot: &FarmPlotCell, items: &mut Vec<Self>) {
        if let FarmPlotState::Mature { crop, .. } = plot.state {
            let id = world.crops.get(crop).drop_resource;
            items.push(Self { id, region: world.topology.region_of(c.cell_pos()), portions: 1, in_transit: false });
        }
    }

    //只预估下一次采集动作必得的产物，随机种子与后续动作等实物落地再算。
    fn node(world: &GameWorld, c: &Citizen, node: &HarvestNode, items: &mut Vec<Self>) {
        if node.depleted && !node.clear_permanently || node.transplant_target().is_some() { return; }
        let region = world.topology.region_of(c.cell_pos());
        let mut record = |id| {
            let portions = world.resources.get(id).meta.food.as_ref().map_or(0, |food| food.servings);
            items.push(Self { id, region, portions, in_transit: false });
        };
        if node.uproot {
            if let Some(id) = node.transplant_item(&world.resources, world.biome, c.work_player()) { record(id); }
        } else {
            node.harvest_products(&world.resources, world.biome).for_each(record);
        }
    }
}

impl HarvestDemand {
    //同轮派工尚未提交路径，按本次实际预约的田格记录收获。
    pub(crate) fn reserve_plot(&mut self, world: &GameWorld, c: &Citizen, plot: &FarmPlotCell) {
        Expected::plot(world, c, plot, &mut self.pending);
    }

    //野外采集和田间采摘共用同一份剩余订单、建材与口粮需求。
    pub(crate) fn reserve_node(&mut self, world: &GameWorld, c: &Citizen, node: &HarvestNode) {
        Expected::node(world, c, node, &mut self.pending);
    }
}

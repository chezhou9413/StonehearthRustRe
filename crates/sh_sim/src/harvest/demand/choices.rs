use std::collections::HashMap;

use super::HarvestDemand;
use crate::{GameWorld, ResourceId};

//同类采集点共用产物和评分，节点仍保留玩家标记时的顺序。
#[derive(Default)]
pub(crate) struct HarvestChoices {
    nodes: ironvoxel::stream::RegionIndex<(usize, usize, usize)>,
    uproots: Vec<(usize, usize, usize)>,
    products: Vec<(Vec<ResourceId>, u8)>,
}

impl HarvestChoices {
    //按城镇分组，每种植株只解析一次固定产物。收起整株时只考虑移栽物。
    pub(crate) fn collect(world: &GameWorld, owner: u8, marked: &[usize]) -> Self {
        let mut groups = HashMap::new();
        let mut choices = Self::default();
        for (order, &idx) in marked.iter().enumerate() {
            let node = &world.harvest_nodes[idx];
            if node.harvest_owner != Some(owner) { continue; }
            let unavailable = node.depleted || node.transplant_target().is_some();
            let group = *groups.entry((node.kind, node.uproot, node.clear_permanently, unavailable)).or_insert_with(|| {
                let ids = if unavailable && !node.clear_permanently {
                    Vec::new()
                } else if node.uproot {
                    node.transplant_item(&world.resources, world.biome, owner).into_iter().collect()
                } else {
                    node.harvest_products(&world.resources, world.biome).collect()
                };
                choices.products.push((ids, 0));
                choices.products.len() - 1
            });
            if node.uproot {
                choices.uproots.push((order, idx, group));
            } else {
                choices.nodes.insert(node.pos, (order, idx, group));
            }
        }
        choices
    }

    //每位工人只复核各类产物的剩余需求，不为每个节点重新查询库存。
    pub(crate) fn rank(&mut self, world: &GameWorld, owner: u8, region: u32, demand: &mut HarvestDemand) {
        let limit = u32::from(world.resources.harvesting.demand_limit);
        for (products, score) in &mut self.products {
            let mut need = 0;
            for &id in products.iter() {
                need = need.max(demand.need(world, owner, region, id));
                if need >= limit { break; }
            }
            *score = need.min(limit) as u8;
        }
    }

    //普通采集按半径筛选，玩家指定的移栽只检查道路是否连通。
    pub(crate) fn nearby(&self, pos: glam::Vec3, limit: f32) -> impl Iterator<Item = (usize, usize, u8)> + '_ {
        self.nodes.candidates(pos, limit).map(|(_, entry)| entry).chain(&self.uproots)
            .map(|&(order, idx, group)| (order, idx, self.products[group].1))
    }

    //本轮没有本城待分配的采集点。
    pub(crate) fn is_empty(&self) -> bool { self.nodes.is_empty() && self.uproots.is_empty() }
}

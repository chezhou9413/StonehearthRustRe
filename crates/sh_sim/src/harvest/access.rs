use sh_assets::i18n as lang;
use std::collections::HashMap;

use glam::{IVec3, Vec3};
use sh_assets::building_template::BuildMaterial;

use crate::ai::JobCapabilities;
use crate::nav::FailureCooldowns;
use crate::scheduler::collect_adjacent_cells_for_node;
use crate::{ConstructionSite, GameWorld, HarvestNode, ResourceId};

//区分全城停工、单个目标受阻和地图上没有材料，供造价单和选中面板提示。
#[derive(Clone, Copy)]
pub enum HarvestBlock {
    InventoryFull,
    Alert,
    WorkDisabled,
    NoWorkers,
    TooFar,
    NoRoute,
    Retry,
    NoSource,
}

//从居民起身后的站位判断道路，派工半径仍以居民当前位置为准。
struct Worker {
    pos: Vec3,
    start: IVec3,
    radius_sq: f32,
}

impl GameWorld {
    //派工和资源定位共用同一段寻路失败等待时间。
    pub(crate) fn harvest_cooling_down(&self, id: u32) -> bool {
        self.cooldowns.is_cooling(FailureCooldowns::pack_id(1, id), self.tick_count)
    }

    //只暂停自动采摘，玩家指定的采集、移栽和清障始终可以派工。
    pub(crate) fn harvest_waits_for_space(&self, node: &HarvestNode) -> bool {
        node.auto_harvest && !node.clear_permanently && node.harvest_owner.is_some_and(|owner| self.town(owner).inventory_full())
    }

    //不要求工人此刻空闲，忙完后仍可接手。农夫只能协助清障。
    fn eligible_harvest_workers(&self, owner: u8, clearing: bool) -> Result<impl Iterator<Item = Worker> + '_, HarvestBlock> {
        let town = self.town(owner);
        if town.town_alert { return Err(HarvestBlock::Alert); }
        let labor = self.resources.labor_rules();
        let enabled = town.work_enabled.allows(labor.harvest.order)
            || (clearing && town.work_enabled.allows(labor.clearing.order));
        let rules = &self.resources.harvesting;
        let mut crew = self.citizens.iter().enumerate().filter_map(move |(i, c)| {
            if c.work_player() != owner || c.is_incapacitated() || self.town(c.owner).town_alert
                || self.current_order(c).0 != crate::PartyOrder::None { return None; }
            let caps = JobCapabilities::for_citizen(self, c);
            let mut radius_sq = if caps.can_gather(clearing) { rules.radius_squared(false) } else { 0.0 };
            if clearing && caps.farm { radius_sq = radius_sq.max(rules.radius_squared(true)); }
            if radius_sq <= 0.0 { return None; }
            Some(Worker { pos: c.pos, start: self.departure_cell(i)?, radius_sq })
        }).peekable();
        //搬运暂停时，开启本职的农夫和采集魔像仍可能接手。
        if crew.peek().is_some() { Ok(crew) }
        else if !enabled { Err(HarvestBlock::WorkDisabled) }
        else { Err(HarvestBlock::NoWorkers) }
    }

    //检查多个采集点时复用同一组起点，面板只问有无人手时不必收集整组居民。
    fn harvest_workers(&self, owner: u8, clearing: bool) -> Result<Vec<Worker>, HarvestBlock> {
        Ok(self.eligible_harvest_workers(owner, clearing)?.collect())
    }

    //普通采集先筛选工作半径，指定移栽只核对工位连通性。
    fn check_harvest_access(&self, node: &HarvestNode, crew: &[Worker]) -> Result<(), HarvestBlock> {
        if self.harvest_waits_for_space(node) { return Err(HarvestBlock::InventoryFull); }
        let mut nearby = crew.iter().filter(|c| node.uproot || node.pos.distance_squared(c.pos) < c.radius_sq).peekable();
        if nearby.peek().is_none() { return Err(HarvestBlock::TooFar); }
        let goals = collect_adjacent_cells_for_node(&self.terrain, node);
        if !nearby.any(|c| self.topology.any_connected(c.start, &goals)) {
            return Err(HarvestBlock::NoRoute);
        }
        if self.harvest_cooling_down(node.id) { return Err(HarvestBlock::Retry); }
        Ok(())
    }

    //查看单个采集点时给出未派工的具体原因。
    pub fn harvest_block(&self, owner: u8, node: &HarvestNode) -> Option<HarvestBlock> {
        self.harvest_workers(owner, node.clear_permanently)
            .and_then(|crew| self.check_harvest_access(node, &crew)).err()
    }

    //只检查还没派工的本城清障任务，别城已经接手的树木不要求本城再派人。
    pub fn clearing_block(&self, site: &ConstructionSite) -> Option<HarvestBlock> {
        if !site.clear_nodes.iter().filter_map(|&id| self.harvest_node(id))
            .any(|n| n.harvest_owner == Some(site.owner) && n.reserved_by.is_none()) { return None; }
        self.eligible_harvest_workers(site.owner, true).err()
    }

    //一次清点能清障的工人和农夫。只要还能推进，便不把整座工地标为断路。
    pub(crate) fn clearing_problem(&self, site: &ConstructionSite, blocked: &mut Vec<IVec3>) -> Option<&'static str> {
        let nodes = || site.clear_nodes.iter().filter_map(|&id| self.harvest_node(id));
        if nodes().any(|n| n.reserved_by.is_some()) { return None; }
        if nodes().all(|n| n.harvest_owner != Some(site.owner)) {
            return Some(lang::tr("sim.harvest.waiting_other_towns_complete_their"));
        }
        let crew = match self.harvest_workers(site.owner, true) {
            Ok(crew) => crew,
            Err(HarvestBlock::Alert) => return Some(lang::tr("sim.harvest.town_alert_we_ll_clear")),
            Err(HarvestBlock::WorkDisabled) => return Some(lang::tr("sim.harvest.towns_have_suspended_collection_division")),
            Err(_) => return Some(lang::tr("sim.harvest.one_clear_up_check_porter")),
        };
        let mut too_far = true;
        for node in nodes().filter(|n| n.harvest_owner == Some(site.owner)) {
            match self.check_harvest_access(node, &crew) {
                Ok(()) | Err(HarvestBlock::Retry) => {
                    blocked.clear();
                    return None;
                }
                Err(HarvestBlock::TooFar) => {}
                Err(_) => too_far = false,
            }
            blocked.push(node.cell);
        }
        Some(if too_far { lang::tr("sim.harvest.barrier_points_too_far_away") } else { lang::tr("sim.harvest.we_t_get_check_roads") })
    }

    //造价单以工地为中心，接受与施工领料相同的替代品。
    pub fn nearest_building_harvest(&self, site: &ConstructionSite, material: BuildMaterial)
        -> Result<&HarvestNode, HarvestBlock> {
        self.nearest_harvest_source(site.owner, site.center_world(), |id| self.matches_build_material(id, material))
    }

    //工坊可定位到能收起的整株材料，普通采摘与整株任务不能互相顶替。
    pub(crate) fn nearest_ingredient_harvest(&self, owner: u8, choices: &[ResourceId])
        -> Result<crate::farming::IngredientSource, HarvestBlock> {
        use crate::farming::IngredientSource;
        let center = self.players.iter().find(|p| p.player_id == owner)
            .map_or(self.camp_center, |p| Vec3::from_array(p.camp_center));
        self.nearest_harvest_action(owner, center, true, |id| choices.contains(&id))
            .map(|(node, uproot)| if uproot { IngredientSource::Transplant(node.id) } else { IngredientSource::Harvest(node.id) })
    }

    //建筑和交付只查找可直接采集的物资。
    pub(crate) fn nearest_harvest_source(&self, owner: u8, origin: Vec3, accepts: impl Fn(ResourceId) -> bool)
        -> Result<&HarvestNode, HarvestBlock> {
        self.nearest_harvest_action(owner, origin, false, accepts).map(|(node, _)| node)
    }

    //优先定位可直接采收的植株，只有配方需要整株时才考虑收起。
    fn nearest_harvest_action(&self, owner: u8, origin: Vec3, allow_transplant: bool, accepts: impl Fn(ResourceId) -> bool)
        -> Result<(&HarvestNode, bool), HarvestBlock> {
        //标记为清障的植株可能由另一组居民完成，两组人手按需各查一次。
        let mut crews = [None, None];
        let mut kinds = HashMap::new();
        let mut best = None;
        let mut blocked = None;
        for node in &self.harvest_nodes {
            if !node.can_harvest(&self.resources) || node.harvest_owner.is_some_and(|town| town != owner)
                || node.transplant_target().is_some() { continue; }
            let marked = node.harvest_owner.is_some();
            if !marked && node.reserved_by.is_some() { continue; }
            let (pick, whole) = *kinds.entry((node.kind, node.clear_permanently)).or_insert_with(|| {
                let pick = node.harvest_products(&self.resources, self.biome).any(&accepts);
                let whole = allow_transplant && node.kind.landscape(&self.resources, self.biome)
                    .and_then(|p| p.transplant).is_some_and(&accepts);
                (pick, whole)
            });
            let uproot = if marked { node.uproot } else { !pick };
            if uproot {
                if !whole || node.planted_by.is_some_and(|town| town != owner) { continue; }
            } else if !pick { continue; }
            let rank = (uproot, marked, node.pos.distance_squared(origin), node.id);
            if best.is_some_and(|(prev, _)| prev <= rank) { continue; }
            if node.reserved_by.is_none() {
                let crew = crews[usize::from(node.clear_permanently)]
                    .get_or_insert_with(|| self.harvest_workers(owner, node.clear_permanently));
                let access = crew.as_ref().map_err(|&reason| reason).and_then(|workers| self.check_harvest_access(node, workers));
                if let Err(reason) = access {
                    if blocked.is_none_or(|(prev, _)| rank < prev) { blocked = Some((rank, reason)); }
                    continue;
                }
            }
            best = Some((rank, (node, uproot)));
        }
        best.map(|(_, node)| node).ok_or_else(|| blocked.map_or(HarvestBlock::NoSource, |(_, reason)| reason))
    }
}

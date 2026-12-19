use super::{GameWorld, HaulOffers, JobCapabilities, PendingAssignment, pick_harvest_node, pick_nearest_mine_cell};
use crate::build_scheduler::{BuildSearch, pick_egress, pick_next_build_job, pick_placement};
use crate::building::ConstructionPhase;

//各城共享本轮的候选目录，每个居民再按所属城镇、开关和可达范围做选择。
pub(super) struct Labor {
    offers: Option<HaulOffers>,
    pub haul: bool,
    mine: bool,
    build: bool,
    pub(super) build_search: BuildSearch,
    place: bool,
    ladders: bool,
    egress: bool,
}

//同一居民只领取其中一种通用工作。
#[derive(Clone, Copy)]
enum Chore {
    Harvest,
    Deliver,
    Install,
    Construct,
    Excavate,
    Ladder,
}

//固定长度的候选表在栈上排序。同分保留原有先后，空项不占派工机会。
fn rank(mut choices: [(Chore, Option<f32>); 6]) -> impl Iterator<Item = Chore> {
    for i in 1..choices.len() {
        let mut j = i;
        while j > 0 && choices[j - 1].1 < choices[j].1 {
            choices.swap(j - 1, j);
            j -= 1;
        }
    }
    choices.into_iter().filter_map(|(chore, score)| score.map(|_| chore))
}

impl Labor {
    //空城、无物资或没有在建项目时跳过相应的候选查询。
    pub fn collect(world: &GameWorld, haul: bool, mut build_search: BuildSearch) -> Self {
        let mine = world.mining_zones.iter().any(|z| !z.paused && z.exposed_indices.iter()
            .any(|&ci| z.cells.get(ci).is_some_and(|c| !c.done && c.reserved_by.is_none())));
        let build = world.unfinished_buildings().any(|b| matches!(b.phase, ConstructionPhase::Clearing | ConstructionPhase::Building)
            || b.phase == ConstructionPhase::PlacingFixtures && !b.unreachable_cells.is_empty());
        build_search.installations.extend(world.furniture.iter().enumerate()
            .filter_map(|(i, f)| (!f.built && f.reserved_by.is_none()).then_some(i)));
        let place = !build_search.installations.is_empty()
            || world.unfinished_buildings().any(|b| matches!(b.phase, ConstructionPhase::Building | ConstructionPhase::PlacingFixtures)
                && b.fixtures.iter().any(|f| !f.placed && f.reserved_by.is_none()));
        let ladders = world.standalone_ladders.iter().any(|l| l.reserved_by.is_none() && (l.teardown || l.built.contains(&false)));
        let egress = world.unfinished_buildings().any(|b| b.needs_rescue());
        Self { offers: None, haul, mine, build, build_search, place, ladders, egress }
    }

    //工人等候前一层完工或货物解锁时，先短暂等待再闲逛。
    pub fn busy(&self) -> bool {
        self.mine || self.build || self.place || self.ladders || self.egress
    }

    //只对选中的任务写入预约。优先项受阻时继续尝试同一居民有资格做的其他工作。
    pub fn assign(&mut self, world: &mut GameWorld, i: usize, caps: JobCapabilities, choices: &crate::harvest::HarvestChoices)
        -> Option<PendingAssignment> {
        let _timing = sh_assets::profile::function(concat!(module_path!(), "::assign"));
        let worker = &world.citizens[i];
        let (start, pos, who, owner) = (worker.cell_pos(), worker.pos, worker.id, worker.work_player());
        let build = |(kind, target_pos, goals)| PendingAssignment::BuildWork {
            citizen_idx: i, kind, target_pos, start, goals,
        };
        if self.egress && caps.build && let Some(job) = pick_egress(world, i) { return Some(build(job)); }
        let rules = *world.resources.labor_rules();
        let harvest = if (caps.harvest || caps.clear) && !choices.is_empty() {
            pick_harvest_node(world, start, pos, caps, false, choices)
        } else { None };
        let gathering = harvest.as_ref().map(|entry| entry.2);
        //已确定有更高分的采集任务时，省去整趟箱柜和货位的搜索。
        let mut delivery = if caps.haul && self.haul && gathering.is_none_or(|s| s < rules.restock.priority.score(1.0)) {
            let offers = self.offers.get_or_insert_with(|| HaulOffers::new(world));
            offers.plan(world, i).map(|plan| (&*offers, plan))
        } else { None };
        let hauling = delivery.as_ref().map(|(_, plan)| rules.restock.priority.score(plan.rating));
        let mut harvest = harvest;
        for choice in rank([
            (Chore::Harvest, gathering),
            (Chore::Deliver, hauling),
            (Chore::Install, (caps.place && self.place).then(|| rules.placement.priority.score(0.0))),
            (Chore::Construct, (caps.build && self.build).then(|| rules.build.priority.score(0.0))),
            (Chore::Excavate, (caps.mine && self.mine).then(|| rules.mining.priority.score(0.0))),
            (Chore::Ladder, (caps.common && self.ladders).then(|| rules.common_tasks.priority.score(0.0))),
        ]) {
            let job = match choice {
                Chore::Harvest => {
                    let (idx, goals, _) = harvest.take().unwrap();
                    let node = &mut world.harvest_nodes[idx];
                    node.reserved_by = Some(who);
                    return Some(PendingAssignment::Harvest { citizen_idx: i, node_id: node.id, start, goals });
                }
                Chore::Deliver => {
                    let (offers, plan) = delivery.take().unwrap();
                    let (source, slot_idx, goals) = offers.reserve(world, i, plan);
                    return Some(PendingAssignment::HaulPickup { citizen_idx: i, source, slot_idx, start, goals });
                }
                Chore::Install => pick_placement(world, i, caps.build, &mut self.build_search),
                Chore::Construct => pick_next_build_job(world, i, &mut self.build_search),
                Chore::Excavate => {
                    let Some((zone_id, cell, goals)) = pick_nearest_mine_cell(world, owner, start, pos, who) else { continue };
                    return Some(PendingAssignment::MineWork { citizen_idx: i, zone_id, cell, start, goals });
                }
                Chore::Ladder => world.next_ladder_job(owner, who, pos),
            };
            if let Some(job) = job { return Some(build(job)); }
        }
        None
    }
}

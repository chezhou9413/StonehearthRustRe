use super::{GameWorld, HaulOffers, JobCapabilities, PendingAssignment, mining, pick_harvest_node};
use crate::animal_work::HerdWork;
use crate::build_scheduler::{BuildSearch, pick_egress, pick_next_build_job, pick_placement};
use crate::building::ConstructionPhase;
use sh_assets::vanilla::labor::LaborRules;

//各城共享本轮的候选目录，每个居民再按所属城镇、开关和可达范围做选择。
pub(super) struct Labor {
    offers: Option<HaulOffers>,
    pub haul: bool,
    hauling: [bool; crate::MAX_TOWNS],
    mine: bool,
    mine_search: mining::MineSearch,
    build: bool,
    pub(super) build_search: BuildSearch,
    place: bool,
    ladders: bool,
    egress: bool,
}

//召回和日常派工共用的工作层级。普通劳作在本层只有一个入口。
#[derive(Clone, Copy)]
pub(super) enum Work {
    Equipment,
    Fire,
    Heal,
    Craft,
    Mod,
    Patrol,
    Field,
    Herd(HerdWork),
    Site(SiteWork),
    Trap,
    Refill,
    Repair,
    Simple,
}

//工地援救、摆放和建造都走施工预约。
#[derive(Clone, Copy)]
pub(super) enum SiteWork {
    Egress,
    Install,
    Construct,
    Ladder,
}

//普通劳作按任务组分数选择具体工种。
#[derive(Clone, Copy)]
enum Chore {
    Harvest,
    ClearItem,
    Deliver,
    Excavate,
}

//栈上只排列居民可做的工作，同分保留原有先后。
fn rank<T, const N: usize>(mut choices: [(T, Option<f32>); N]) -> impl Iterator<Item = T> {
    let mut count = 0;
    for i in 0..N {
        if choices[i].1.is_none() { continue; }
        choices.swap(count, i);
        let mut j = count;
        while j > 0 && choices[j - 1].1 < choices[j].1 {
            choices.swap(j - 1, j);
            j -= 1;
        }
        count += 1;
    }
    choices.into_iter().take(count).map(|(work, _)| work)
}

impl Labor {
    //尚未查询搬运的城镇会在首次建表时直接读到最新预约。
    pub fn invalidate_boxes(&mut self, owner: u8) {
        if let Some(offers) = &mut self.offers { offers.invalidate_boxes(owner); }
    }

    //空城、无物资或没有在建项目时跳过相应的候选查询。
    pub fn collect(world: &GameWorld, haul: bool, mut build_search: BuildSearch) -> Self {
        let mine = world.mining_zones.iter().any(|z| !z.paused
            && z.active.len() < z.worker_limit(world.resources.construction_rules())
            && z.exposed_indices.iter().any(|&i| z.column_free(z.cells[i].cell)));
        let mut hauling = [false; crate::MAX_TOWNS];
        if haul && mine {
            for c in &world.citizens {
                if matches!(c.task, crate::CitizenTask::HaulPickup { .. } | crate::CitizenTask::PickingUp { .. }
                    | crate::CitizenTask::HaulDeliver { .. } | crate::CitizenTask::PuttingDown { .. }) {
                    hauling[c.work_player() as usize] = true;
                }
            }
        }
        let build = world.unfinished_buildings().any(|b| matches!(b.phase, ConstructionPhase::Clearing | ConstructionPhase::Building)
            || b.phase == ConstructionPhase::PlacingFixtures && !b.unreachable_cells.is_empty());
        build_search.installations.extend(world.furniture.iter().enumerate()
            .filter_map(|(i, f)| (!f.built && f.reserved_by.is_none()).then_some(i)));
        let place = !build_search.installations.is_empty()
            || world.unfinished_buildings().any(|b| matches!(b.phase, ConstructionPhase::Building | ConstructionPhase::PlacingFixtures)
                && b.fixtures.iter().any(|f| !f.placed && f.reserved_by.is_none()));
        let ladders = world.standalone_ladders.iter().any(|l| l.reserved_by.is_none() && (l.teardown || l.built.contains(&false)));
        let egress = world.unfinished_buildings().any(|b| b.needs_rescue());
        Self { offers: None, haul, hauling, mine, mine_search: Default::default(), build, build_search, place, ladders, egress }
    }

    //工人等候前一层完工或货物解锁时，先短暂等待再闲逛。
    pub fn busy(&self, caps: JobCapabilities) -> bool {
        self.mine && caps.mine || (self.build || self.egress) && caps.build || self.place && caps.place
            || self.ladders && caps.common || self.haul && caps.haul
    }

    //先排工作组，再按需寻找材料和工位。不能开工时继续尝试下一组。
    pub fn order(&self, rules: &LaborRules, caps: JobCapabilities, equipment: bool, fire: bool,
                 field: Option<f32>, trap: Option<f32>) -> impl Iterator<Item = Work> + use<> {
        let simple = caps.harvest || caps.clear || caps.haul && self.haul || caps.mine && self.mine;
        let farming = if caps.farm { rules.farming } else { rules.farming_harvest.priority };
        rank([
            (Work::Site(SiteWork::Egress), (self.egress && caps.build).then_some(1.0)),
            (Work::Equipment, equipment.then(|| rules.equipment.score(0.0))),
            (Work::Fire, (fire && caps.light_fire).then(|| rules.placement.priority.score(1.0))),
            (Work::Heal, caps.heal.then(|| rules.healing.score(0.0))),
            (Work::Herd(HerdWork::Feed), caps.herd.then(|| rules.feeding.score(0.0))),
            (Work::Craft, caps.craft.then(|| rules.crafting.score(0.0))),
            (Work::Mod, caps.mod_work.then(|| rules.crafting.score(0.0))),
            (Work::Patrol, caps.patrol.then(|| rules.patrolling.score(0.0))),
            (Work::Field, field.map(|s| farming.score(s))),
            (Work::Herd(HerdWork::Butcher), caps.herd.then(|| rules.herding.score(1.0))),
            (Work::Site(SiteWork::Install), (caps.place && self.place).then(|| rules.placement.priority.score(0.0))),
            (Work::Site(SiteWork::Construct), (caps.build && self.build).then(|| rules.build.priority.score(0.0))),
            (Work::Herd(HerdWork::ReturnStrays), caps.herd.then(|| rules.herding.score(0.5))),
            (Work::Herd(HerdWork::ShearAndStock), caps.herd.then(|| rules.herding.score(0.0))),
            (Work::Trap, trap.map(|s| rules.trapping.score(s))),
            (Work::Refill, caps.repair.then(|| rules.repairing.score(1.0))),
            (Work::Site(SiteWork::Ladder), (caps.common && self.ladders).then(|| rules.common_tasks.priority.score(0.0))),
            (Work::Repair, caps.repair.then(|| rules.repairing.score(0.0))),
            (Work::Simple, simple.then(|| rules.simple_labor.score(0.0))),
        ])
    }

    //只有获得可达工作目标才预约建材、工位或梯段。
    pub fn site(&mut self, world: &mut GameWorld, i: usize, can_build: bool, work: SiteWork) -> Option<PendingAssignment> {
        let worker = &world.citizens[i];
        let start = worker.cell_pos();
        let (kind, target_pos, goals) = match work {
            SiteWork::Egress => pick_egress(world, i),
            SiteWork::Install => pick_placement(world, i, can_build, &mut self.build_search),
            SiteWork::Construct => pick_next_build_job(world, i, &mut self.build_search),
            SiteWork::Ladder => world.next_ladder_job(worker.work_player(), worker.id, worker.pos),
        }?;
        Some(PendingAssignment::BuildWork { citizen_idx: i, kind, target_pos, start, goals })
    }

    //采集、搬运和挖掘共用一个普通劳作入口，高分任务无路时再试下一项。
    pub fn simple(&mut self, world: &mut GameWorld, i: usize, caps: JobCapabilities, choices: &crate::harvest::HarvestChoices)
        -> Option<PendingAssignment> {
        let _timing = sh_assets::profile::function(concat!(module_path!(), "::simple"));
        let worker = &world.citizens[i];
        let (start, pos, who, owner) = (worker.cell_pos(), worker.pos, worker.id, worker.work_player());
        let rules = *world.resources.labor_rules();
        let harvest = if (caps.harvest || caps.clear) && !choices.is_empty() {
            pick_harvest_node(world, start, pos, caps, false, choices)
        } else { None };
        let gathering = harvest.as_ref().map(|entry| entry.2);
        let mut clearing = if caps.clear { crate::hauling::clearing::pick(world, owner, start) } else { None };
        let clear_score = clearing.as_ref().map(|_| {
            let group = if caps.regular_harvest { rules.harvest } else { rules.clearing };
            group.priority.score(rules.clear_item.score(0.0))
        });
        let mut mining = (caps.mine && self.mine).then(|| rules.mining.priority.score(0.0));
        let mut excavate = |world: &mut GameWorld| {
            let (zone_id, cell, goals) = self.mine_search.pick(world, owner, start, who)?;
            Some(PendingAssignment::MineWork { citizen_idx: i, zone_id, cell, start, goals })
        };
        //已有工人在运货而本城无人开挖，先让一名兼岗闲工接可达矿位，其他人照常评分。
        if mining.is_some() && caps.haul && self.hauling[owner as usize] && gathering.is_none() && clearing.is_none()
            && !world.mining_zones.iter().any(|z| z.owner == owner && !z.active.is_empty())
        {
            if let Some(job) = excavate(world) { return Some(job); }
            mining = None;
        }
        //已确定有更高分的采集任务时，省去整趟箱柜和货位的搜索。
        let mut delivery = if caps.haul && self.haul && [gathering, clear_score].into_iter().flatten()
            .all(|s| s < rules.restock.priority.score(1.0)) {
            //大城空转时最多每四步重查一次，成功出单或有新货就立即恢复逐步派工。
            if self.offers.is_none() && world.tick_count >= world.next_haul_review {
                self.offers = Some(HaulOffers::new(world));
                if world.citizens.len() >= 200 { world.next_haul_review = world.tick_count + 4; }
            }
            self.offers.as_mut().and_then(|offers| offers.plan(world, i).map(|plan| (offers, plan)))
        } else { None };
        let hauling = delivery.as_ref().map(|(_, plan)| rules.restock.priority.score(plan.rating));
        let mut harvest = harvest;
        for choice in rank([
            (Chore::Harvest, gathering),
            (Chore::ClearItem, clear_score),
            (Chore::Deliver, hauling),
            (Chore::Excavate, mining),
        ]) {
            match choice {
                Chore::Harvest => {
                    let (idx, goals, _) = harvest.take().unwrap();
                    let node = &mut world.harvest_nodes[idx];
                    node.reserved_by = Some(who);
                    return Some(PendingAssignment::Harvest { citizen_idx: i, node_id: node.id, start, goals });
                }
                Chore::ClearItem => {
                    let (index, goals) = clearing.take().unwrap();
                    let item = &mut world.dropped_items[index];
                    item.reserved_by = Some(who);
                    return Some(PendingAssignment::ClearItem { citizen_idx: i, item_id: item.id, start, goals });
                }
                Chore::Deliver => {
                    let (offers, plan) = delivery.take().unwrap();
                    let (source, slot_idx, goals) = offers.reserve(world, i, plan);
                    world.next_haul_review = 0;
                    self.hauling[owner as usize] = true;
                    return Some(PendingAssignment::HaulPickup { citizen_idx: i, source, slot_idx, start, goals });
                }
                Chore::Excavate => if let Some(job) = excavate(world) { return Some(job); },
            }
        }
        None
    }
}

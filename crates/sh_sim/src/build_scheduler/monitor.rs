use sh_assets::i18n as lang;
use glam::IVec3;
use crate::GameWorld;
use super::pickup::{Access, Need, Pickups};

impl GameWorld {
    //按工人的受雇城镇和实际建造权限判断。坐卧中的工人从起身位置出发。
    pub fn builder_starts(&self, owner: u8) -> impl Iterator<Item = IVec3> + '_ {
        self.site_worker_starts(owner, false)
    }

    //安装工与砌筑工可以来自不同职业，分别检查他们能否从同一片区域领取物资。
    pub fn site_worker_starts(&self, owner: u8, placing: bool) -> impl Iterator<Item = IVec3> + '_ {
        self.citizens.iter().enumerate().filter(move |(_, c)| c.work_player() == owner
            && !c.is_incapacitated() && !self.town(c.owner).town_alert
            && {
                let caps = crate::ai::JobCapabilities::for_citizen(self, c);
                if placing { caps.place } else { caps.build }
            }
            && self.current_order(c).0 == crate::PartyOrder::None)
            .filter_map(|(i, _)| self.departure_cell(i))
    }
}

//一轮派工内居民尚未移动，各工地按雇主和工种共享能到达的区域。
pub(super) type WorkerRegions = crate::pathfinder::FastMap<(u8, bool), Vec<u32>>;

//当前工人够不到的目标仍可尝试接梯。全城无人能到达时才报告断路。
pub(super) struct AccessCheck<'a> {
    pub blocked: Vec<usize>,
    owner: u8,
    placing: bool,
    reachable: bool,
    regions: &'a mut WorkerRegions,
    pickup: Option<(Need, IVec3)>,
}

impl<'a> AccessCheck<'a> {
    //货源和受阻目标只属于当前工地，送装家具和主体施工分别核对人员。
    pub fn new(regions: &'a mut WorkerRegions, owner: u8, placing: bool) -> Self {
        Self { owner, placing, regions, blocked: Vec::new(), reachable: false, pickup: None }
    }

    //确有断路候选时才统计本城工人，按可达区域去重。
    fn builders(&mut self, world: &GameWorld) -> &[u32] {
        self.regions.entry((self.owner, self.placing)).or_insert_with(|| {
            let mut ids = Vec::new();
            for cell in world.site_worker_starts(self.owner, self.placing) {
                let id = world.topology.region_of(cell);
                if id != 0 && ids.last() != Some(&id) { ids.push(id); }
            }
            ids.sort_unstable();
            ids.dedup();
            ids
        })
    }

    //全城都取不到的货物暂不逐格搜索施工站位，保留一个实际货源便于定位。
    pub fn stocked(&mut self, world: &GameWorld, feet: IVec3, stock: &mut Pickups, need: Need) -> Access {
        let region = world.topology.region_of(feet);
        match stock.access(world, region, need) {
            Access::Ready => Access::Ready,
            Access::Empty => Access::Empty,
            Access::Blocked(cell) => {
                if self.builders(world).iter().any(|&other|
                    other != region && stock.access(world, other, need) == Access::Ready) {
                    return Access::Ready;
                }
                self.pickup.get_or_insert((need, cell));
                Access::Blocked(cell)
            }
        }
    }

    //同一工人必须能取货并抵达操作面。其他区域已有合适人选时留给对方。
    pub fn filter(&mut self, world: &GameWorld, feet: IVec3, idx: usize,
                  goals: &mut Vec<IVec3>, mut supply: Option<(&mut Pickups, Need)>) {
        let region = world.topology.region_of(feet);
        let mut station = false;
        goals.retain(|&p| {
            let target = world.topology.region_of(p);
            if target == 0 { return false; }
            if target != region && self.builders(world).binary_search(&target).is_err() {
                return false;
            }
            station = true;
            if let Some((stock, need)) = &mut supply {
                match stock.access(world, target, *need) {
                    Access::Ready => {}
                    Access::Empty => return false,
                    Access::Blocked(cell) => {
                        self.pickup.get_or_insert((*need, cell));
                        return false;
                    }
                }
            }
            self.reachable = true;
            target == region
        });
        //只有工位本身无人可达时才考虑搭梯，仓柜断路不在工地重复架梯。
        if !station { self.blocked.push(idx); }
    }

    //货源位置与施工目标可能相距很远，给定位按钮提供实际取件处。
    pub fn pickup_issue(&self, world: &GameWorld) -> Option<(IVec3, String)> {
        if self.reachable || !self.blocked.is_empty() { return None; }
        let (need, cell) = self.pickup?;
        Some((cell, lang::trf("sim.build_scheduler.stocks_workers_delivered_source_site", &[format_args!("{}", need.label(world))])))
    }

    //还有工作面可用时，不给整栋建筑挂上受阻标记。
    pub fn unreachable(&self) -> &[usize] {
        if self.reachable { &[] } else { &self.blocked }
    }
}

//受阻位置和原因同时更新，通路恢复后也通知客机撤掉标记。
pub(super) fn set_issue(world: &mut GameWorld, index: usize, cells: Vec<IVec3>, reason: Option<String>) {
    let site = &mut world.buildings[index];
    if site.unreachable_cells != cells || site.missing_reason != reason {
        site.unreachable_cells = cells;
        site.missing_reason = reason;
        world.rev_world_state = world.rev_world_state.wrapping_add(1);
    }
}

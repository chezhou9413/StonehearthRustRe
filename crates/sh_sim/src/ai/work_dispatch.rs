use sh_assets::vanilla::TaskGroupMask;
use sh_assets::vanilla::labor::WorkOrderTag;
use crate::building::BuildWorkKind;
use crate::WorkOrderFlags;

use crate::entity::Citizen;
use crate::world::GameWorld;

//职业任务组和名册开关共同决定可执行的工作。
#[derive(Debug, Clone, Copy, Default)]
pub struct JobCapabilities {
    pub haul: bool,
    pub mine: bool,
    pub build: bool,
    pub place: bool,
    pub common: bool,
    pub light_fire: bool,
    pub harvest: bool,
    pub clear: bool,
    pub regular_harvest: bool,
    pub farm: bool,
    pub harvest_field: bool,
    pub trap: bool,
    pub herd: bool,
    pub craft: bool,
    pub mod_work: bool,
    pub combat: bool,
    pub patrol: bool,
    pub rescue: bool,
    pub repair: bool,
    pub heal: bool,
}

impl WorkOrderFlags {
    //取出任务组对应的名册开关。
    pub(crate) fn allows(self, tag: WorkOrderTag) -> bool {
        match tag {
            WorkOrderTag::Haul => self.haul,
            WorkOrderTag::Mine => self.mine,
            WorkOrderTag::Build => self.build,
            WorkOrderTag::Job => self.job,
        }
    }

    //多个任务组共用一个开关时，任一可用就允许居民勾选这一列。
    pub(crate) fn enable(&mut self, tag: WorkOrderTag) {
        match tag {
            WorkOrderTag::Haul => self.haul = true,
            WorkOrderTag::Mine => self.mine = true,
            WorkOrderTag::Build => self.build = true,
            WorkOrderTag::Job => self.job = true,
        }
    }
}

impl JobCapabilities {
    //建筑配件和独立家具走安装组，工地支架与玩家单独放置的梯子分开。
    pub(crate) fn allows_build(self, kind: BuildWorkKind) -> bool {
        match kind {
            BuildWorkKind::BuildStandaloneFurniture { .. } | BuildWorkKind::PlaceSiteFixture { .. } => self.place,
            BuildWorkKind::BuildStandaloneLadder { .. } | BuildWorkKind::TeardownStandaloneLadder { .. } => self.common,
            _ => self.build,
        }
    }

    //普通采集和永久清障分别授权，农夫另可在较小半径内处理田间障碍。
    pub(crate) fn can_gather(self, clear: bool) -> bool {
        if clear { self.clear } else { self.harvest }
    }

    //所有任务组先经过城镇和个人开关，再分配具体任务。
    pub fn for_citizen(world: &GameWorld, c: &Citizen) -> Self {
        if world.on_expedition(c) || world.is_child(c) { return Self::default(); }
        let town = c.town_work_orders(world);
        let wo = crate::WorkOrderFlags {
            haul: town.haul && c.work_orders.haul,
            mine: town.mine && c.work_orders.mine,
            build: town.build && c.work_orders.build,
            job: town.job && c.work_orders.job && (c.working_for.is_none() || c.job.is_combat()),
        };
        let mut mask = c.work_groups(world);
        for (group, order) in world.resources.labor_rules().orders() {
            if !wo.allows(order) { mask.0 &= !group; }
        }
        Self {
            haul: mask.has(TaskGroupMask::RESTOCK),
            mine: mask.has(TaskGroupMask::MINING),
            build: mask.has(TaskGroupMask::BUILD),
            common: mask.has(TaskGroupMask::COMMON_TASKS),
            place: mask.has(TaskGroupMask::PLACEMENT),
            light_fire: mask.has(TaskGroupMask::LIGHT_FIRE),
            harvest: mask.has(TaskGroupMask::HARVEST | TaskGroupMask::FARMING_HARVEST),
            clear: mask.has(TaskGroupMask::HARVEST | TaskGroupMask::CLEAR_ITEM),
            regular_harvest: mask.has(TaskGroupMask::HARVEST),
            farm: wo.job && mask.has(TaskGroupMask::FARMING),
            harvest_field: (wo.job && mask.has(TaskGroupMask::FARMING)) || mask.has(TaskGroupMask::FARMING_HARVEST),
            trap: wo.job && mask.has(TaskGroupMask::TRAPPING),
            herd: wo.job && mask.has(TaskGroupMask::HERDING),
            craft: wo.job && mask.has(TaskGroupMask::CRAFTING),
            mod_work: wo.job && c.working_for.is_none(),
            combat: mask.has(TaskGroupMask::COMBAT),
            patrol: wo.job && mask.has(TaskGroupMask::PATROL),
            rescue: mask.has(TaskGroupMask::RESCUE),
            repair: wo.job && mask.has(TaskGroupMask::REPAIRING),
            heal: wo.job && mask.has(TaskGroupMask::HEALING),
        }
    }
}

impl Citizen {
    //通用劳作跟随受雇城镇，饮食、休息和救援仍归本城。
    pub fn work_player(&self) -> u8 { self.working_for.unwrap_or(self.owner) }

    //借调的通用工种同时受本城和雇主的暂停指令约束，不改写个人勾选项。
    pub fn town_work_orders(&self, world: &GameWorld) -> crate::WorkOrderFlags {
        let mut enabled = world.town(self.owner).work_enabled;
        if let Some(employer) = self.working_for {
            let work = world.town(employer).work_enabled;
            enabled.build &= work.build;
            enabled.mine &= work.mine;
            enabled.haul &= work.haul;
        }
        enabled
    }

    //魔像有独立的职业描述，不继承居民工人的整套任务。
    fn work_groups(&self, world: &GameWorld) -> TaskGroupMask {
        self.golem_spec(world).map_or_else(|| world.job_work(self).groups, |spec| spec.groups)
    }

    //傀儡与响应警戒的居民一起撤回安全点。
    pub(crate) fn responds_to_alert(&self, world: &GameWorld) -> bool {
        self.golem.is_some() || self.work_groups(world).has(TaskGroupMask::TOWN_ALERT)
    }

    //职业能力决定哪些分工可以勾选，不因全镇暂停而清空个人选择。
    pub fn work_options(&self, world: &GameWorld) -> crate::WorkOrderFlags {
        if world.on_expedition(self) || world.is_child(self) {
            return crate::WorkOrderFlags { haul: false, mine: false, build: false, job: false };
        }
        let groups = self.work_groups(world);
        let mut options = WorkOrderFlags {
            haul: false, mine: false, build: false,
            job: self.job.is_combat() || (self.working_for.is_none()
                && groups.has(TaskGroupMask::HERDING | TaskGroupMask::FARMING | TaskGroupMask::TRAPPING
                    | TaskGroupMask::CRAFTING | TaskGroupMask::REPAIRING | TaskGroupMask::HEALING)),
        };
        for (group, order) in world.resources.labor_rules().orders() {
            if groups.has(group) && (self.working_for.is_none() || !matches!(order, WorkOrderTag::Job)) {
                options.enable(order);
            }
        }
        if !options.job && self.working_for.is_none() {
            options.job = world.resources.native.hooks(sh_assets::native::Point::Work).iter().any(|h|
                h.def.subject.is_empty() || h.def.subject == self.job.alias(&world.resources));
        }
        options
    }

    //领料途中与抵达现场使用相同的任务组，停工只释放被关掉的工作。
    fn work_disabled(&self, world: &GameWorld, caps: JobCapabilities) -> bool {
        use crate::CitizenTask::*;
        match self.task {
            HaulPickup { .. } | PickingUp { .. } | HaulDeliver { .. } | PuttingDown { .. } | HaulLoose { .. } => !caps.haul,
            LightFire(_) => !caps.light_fire,
            MineWork { .. } => !caps.mine,
            BuildWork { kind, .. } => !caps.allows_build(kind),
            WorkSupply(trip) => match trip.build_stand() {
                Some((kind, _)) => !caps.allows_build(kind),
                None => !caps.craft,
            },
            ClearItem { .. } => !caps.clear,
            Harvest { node_id, .. } => world.harvest_node(node_id).is_none_or(|node| {
                !caps.can_gather(node.clear_permanently) && !(caps.farm && node.clear_permanently)
            }),
            CraftWork { .. } | CraftHandling(_) | CraftDelivery(_) => !caps.craft,
            ModWork { .. } | Activity(_) => !caps.mod_work,
            FarmWork { .. } | DropHarvest { .. } => !caps.harvest_field && !caps.farm,
            TrapPatrol { .. } => !caps.trap,
            TendPasture { .. } | AnimalWork(_) => !caps.herd,
            RepairSiege { .. } => !caps.repair,
            HealPatient { patient_id, .. } => patient_id != self.id && !caps.heal,
            ClericCare { .. } => !caps.heal,
            PatrolDuty { .. } => !caps.patrol,
            _ => false,
        }
    }
}

impl GameWorld {
    //暂时停工时只归还随身物资与预约，台面的去留等到实际离岗再判断。
    pub(crate) fn stop_work(&mut self, i: usize) {
        crate::scheduler::interrupt_citizen_task(self, i, false);
        crate::survival_tasks::drop_held_item_now(self, i);
    }

    //停掉本职时，即使正在用餐或休息，也要把工匠包内的成品交回本城。
    pub(crate) fn interrupt_disabled_work(&mut self, i: usize) {
        let c = &self.citizens[i];
        let caps = JobCapabilities::for_citizen(self, c);
        if matches!(c.task, crate::CitizenTask::Idle) {
            self.citizens[i].idle_timer = 0.0;
        } else if c.work_disabled(self, caps) {
            self.stop_work(i);
        }
        if !caps.craft && !self.citizens[i].craft_pack.is_empty() {
            crate::work_supplies::drop_craft_pack(self, i);
        }
    }

    //服务端只接受居民所属玩家发出的借调，并保留每个雇主的上次分工。
    pub(crate) fn change_working_for(&mut self, sender: u8, citizen: Option<u32>, employer: u8) {
        if !self.players.iter().any(|p| p.player_id == employer && p.is_camp_placed) { return; }
        for i in 0..self.citizens.len() {
            let c = &self.citizens[i];
            if c.owner != sender || c.race == crate::CitizenRace::Construct || citizen.is_some_and(|id| c.id != id)
                || c.work_player() == employer || self.on_expedition(c) { continue; }
            self.assign_employer(i, employer);
        }
    }

    //借调时保留本人取餐和自疗，解除原雇主的预约，先卸下本城成品。
    fn assign_employer(&mut self, i: usize, employer: u8) {
        let c = &self.citizens[i];
        let old = c.work_player() as usize;
        if c.work_disabled(self, JobCapabilities::default())
            || !c.backpack.is_empty() || c.carrying_reserve.is_some()
            || (c.carrying.is_some() && !c.task.personal_cargo())
        {
            self.stop_work(i);
        }
        crate::work_supplies::drop_craft_pack(self, i);
        let c = &mut self.citizens[i];
        if c.saved_work_orders.len() <= old { c.saved_work_orders.resize(old + 1, None); }
        c.saved_work_orders[old] = Some(c.work_orders);
        c.working_for = (employer != c.owner).then_some(employer);
        if let Some(&Some(saved)) = c.saved_work_orders.get(employer as usize) { c.work_orders = saved; }
        if matches!(c.task, crate::CitizenTask::Idle) { c.idle_timer = 0.0; }
        let (owner, job) = (c.owner, c.job);
        if employer == owner { self.reconsider_zone_work(owner, job); }
        if job.is_crafter(&self.resources) {
            self.reconsider_workshop(owner, job);
            if employer != owner { self.release_unstaffed_batches(owner, job); }
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //城镇被删除或合并才清理历史。玩家临时离线期间仍保留受雇关系。
    pub(crate) fn remove_working_town(&mut self, target: u8) {
        for i in 0..self.citizens.len() {
            let owner = self.citizens[i].owner;
            if self.citizens[i].working_for == Some(target) || (owner == target && self.citizens[i].working_for.is_some()) {
                self.assign_employer(i, owner);
            }
            if let Some(saved) = self.citizens[i].saved_work_orders.get_mut(target as usize) { *saved = None; }
        }
    }
}

use sh_assets::i18n::{self as lang, ExpectText as _};
use crate::entity::{AnimState, Citizen, CitizenRace, CitizenTask};
use crate::pathfinder::find_path_to_any;
use crate::scheduler::interrupt_citizen_task;
use crate::{CitizenGender, GameWorld, PlacedFurniture};
use glam::IVec3;
use sh_assets::vanilla::jobs::EngineerRules;

impl GameWorld {
    //受损、脱战或预约中断时唤起本城空闲工程师，忙碌的工匠继续当前工作。
    pub(crate) fn request_repair(&mut self, index: usize) {
        let f = &self.furniture[index];
        if f.reserved_by.is_none() && !f.gizmo_in_action() && f.needs_engineer_service(rules(self).threshold) {
            self.request_job(f.owner, crate::JobId::Engineer);
        }
    }

    //选中待修设施时，沿用派工的职业开关、门槛和操作位置。
    pub fn engineer_status(&self, f: &PlacedFurniture) -> &'static str {
        if self.fixture_relocating(f.id) { return lang::tr("sim.survival_tasks.waiting_relocation"); }
        if self.dismantling_fixture(f) { return lang::tr("sim.survival_tasks.waiting_demolition"); }
        if f.gizmo_in_action() { return lang::tr("sim.survival_tasks.war"); }
        if !f.needs_engineer_service(rules(self).threshold) { return lang::tr("sim.survival_tasks.ready"); }
        if self.town(f.owner).town_alert { return lang::tr("sim.survival_tasks.town_alert"); }
        let goals = self.installation_stands(f);
        let mut staffed = false;
        let mut available = false;
        for (i, c) in self.citizens.iter().enumerate() {
            if c.owner != f.owner || c.working_for.is_some() || self.on_expedition(c)
                || !self.job_work(c).groups.has(sh_assets::vanilla::TaskGroupMask::REPAIRING) { continue; }
            staffed = true;
            if c.is_incapacitated() || !crate::ai::JobCapabilities::for_citizen(self, c).repair { continue; }
            available = true;
            if self.departure_cell(i).is_some_and(|start| self.topology.any_connected(start, &goals)) {
                return lang::tr("sim.survival_tasks.wait_engineer");
            }
        }
        if available { lang::tr("sim.survival_tasks.engineers_t_get") }
        else if staffed { lang::tr("sim.survival_tasks.engineers_temporarily_unable_work") }
        else { lang::tr("sim.survival_tasks.engineers_town") }
    }
}

impl Citizen {
    //只计算当前轮次，途中不显示虚假的工作进度。
    pub fn engineer_progress(&self, world: &GameWorld, f: &PlacedFurniture) -> Option<f32> {
        let CitizenTask::RepairSiege { furniture_id, remaining } = self.task else { return None };
        if furniture_id != f.id || self.anim_state != AnimState::Wrench || !self.path.is_empty() { return None; }
        Some((1.0 - remaining / round_duration(world, self, f)).clamp(0.0, 1.0))
    }

    //与人物模型顺序一致，兽人使用对应性别的人形骨架。
    pub fn wrench_rig(&self) -> usize {
        match self.race {
            CitizenRace::Rabbit => 2,
            CitizenRace::Goblin => 3,
            _ => usize::from(self.gender == CitizenGender::Female),
        }
    }
}

//工匠与显示层从同一职业表取工作时长和经验结算参数。
fn rules(world: &GameWorld) -> &EngineerRules {
    &world.resources.vanilla.as_ref().expect_text("sim.survival_tasks.engineer_s_job_requires_career").constants.engineer
}

//只在开工和下一轮开始时查询一次物品定义。
fn round_duration(world: &GameWorld, c: &Citizen, f: &PlacedFurniture) -> f32 {
    let units = f.barrier_work_units.unwrap_or_else(|| {
        if let Some(ward) = f.titan_ward {
            return world.resources.get(ward.kind).meta.titan_ward.as_ref().expect_text("sim.survival_tasks.lack_definition_items_deployed_boundary").durability.work_units;
        }
        let kind = f.gizmo.expect_text("sim.survival_tasks.maintenance_target_must_repairable_facility").kind;
        world.resources.get(kind).meta.siege_gizmo.as_ref().expect_text("sim.survival_tasks.lack_definition_items_deployed_authorities").work_units
    });
    rules(world).actions[c.wrench_rig()].duration() * units as f32
}

//沿已确认可达的最后一段同层路径倒推停步位置，拐角后和楼梯下方不能隔墙维修。
fn trim_approach(world: &GameWorld, start: IVec3, path: &mut Vec<IVec3>, f: &PlacedFurniture) {
    let Some(&end) = path.last() else { return };
    let limit = rules(world).stop_distance;
    let mut distance = (end - f.cell).as_vec3().length();
    let from_start = (start - f.cell).as_vec3().length();
    if from_start < limit && distance > from_start { return; }
    let mut next = end;
    let mut keep = path.len();
    while keep > 0 {
        let cell = if keep == 1 { start } else { path[keep - 2] };
        distance += (next - cell).as_vec3().length();
        if cell.y != end.y || distance > limit || !visible_from(world, cell, f) { break; }
        keep -= 1;
        next = cell;
    }
    path.truncate(keep);
}

//派工和动手前都用同一条视线核对，途中建成的新墙也会阻挡维修。
fn visible_from(world: &GameWorld, cell: IVec3, f: &PlacedFurniture) -> bool {
    let pos = cell.as_vec3() + glam::vec3(0.5, 0.0, 0.5);
    crate::world_gameplay::combat_sight(&world.terrain, pos, f.pos)
}

//一次派工只检查一遍设施与工位。兼有损伤和弹药缺口的机关只登记在补给组。
#[derive(Default)]
pub(crate) struct EngineerJobs {
    repair: Vec<(usize, Vec<IVec3>)>,
    refill: Vec<(usize, Vec<IVec3>)>,
}

impl EngineerJobs {
    //仅在有工程师尝试接单时收集，交战、待拆和待搬迁的设施不参与。
    pub(crate) fn collect(world: &GameWorld) -> Self {
        let mut jobs = Self::default();
        let threshold = rules(world).threshold;
        for (index, f) in world.furniture.iter().enumerate() {
            if f.reserved_by.is_some() || f.gizmo_in_action() || !f.needs_engineer_service(threshold)
                || world.fixture_relocating(f.id) || world.dismantling_fixture(f) { continue; }
            let list = if f.needs_refill(threshold) { &mut jobs.refill } else { &mut jobs.repair };
            list.push((index, world.installation_stands(f)));
        }
        jobs
    }

    //同优先级的设施共用一次寻路，前一名工程师领取的任务立即排除。
    pub(crate) fn dispatch(&self, world: &mut GameWorld, i: usize, refill: bool, budget: &mut usize) -> bool {
        let list = if refill { &self.refill } else { &self.repair };
        if list.is_empty() || *budget == 0 { return false; }
        let c = &world.citizens[i];
        let Some(start) = world.departure_cell(i) else { return false };
        let region = world.topology.region_of(start);
        if region == 0 { return false; }
        let mut goals = Vec::new();
        let mut targets = Vec::new();
        for (index, stands) in list {
            let f = &world.furniture[*index];
            if f.owner != c.owner || f.reserved_by.is_some() { continue; }
            for &cell in stands {
                if world.topology.region_of(cell) != region { continue; }
                goals.push(cell);
                targets.push(*index);
            }
        }
        if goals.is_empty() { return false; }
        *budget -= 1;
        let Some(mut path) = find_path_to_any(&world.terrain, start, &goals) else { return false };
        let end = path.last().copied().unwrap_or(start);
        let at = goals.iter().position(|p| *p == end).expect_text("sim.survival_tasks.end_assignment_route_must_candidate");
        let index = targets[at];
        let f = &world.furniture[index];
        trim_approach(world, start, &mut path, f);
        let remaining = round_duration(world, c, f);
        let furniture_id = f.id;
        world.furniture[index].reserved_by = Some(c.id);
        let c = &mut world.citizens[i];
        c.path = path.into();
        c.held_tool = None;
        c.task = CitizenTask::RepairSiege { furniture_id, remaining };
        world.rev_world_state = world.rev_world_state.wrapping_add(1);
        true
    }
}

//每轮先恢复耐久，满耐久后才补充次数。只给实际完成的那一轮发放对应经验。
pub(crate) fn step_engineer_repair_siege(world: &mut GameWorld, i: usize, dt: f32) {
    let c = &world.citizens[i];
    let CitizenTask::RepairSiege { furniture_id, mut remaining } = c.task else { return };
    let Some(index) = world.furniture.iter().position(|f| f.id == furniture_id && f.owner == c.owner
        && f.reserved_by == Some(c.id) && f.built && !f.should_restock && !f.gizmo_in_action() && f.hp > 0.0)
    else {
        interrupt_citizen_task(world, i, false);
        return;
    };
    let f = &world.furniture[index];
    if f.hp >= f.max_hp && f.ammo_serviced() {
        interrupt_citizen_task(world, i, false);
        return;
    }
    let starting = c.anim_state != AnimState::Wrench;
    if starting {
        let cell = c.cell_pos();
        let stands = world.installation_stands(f);
        let reached = stands.contains(&cell) || (stands.iter().any(|s| s.y == cell.y)
            && (cell - f.cell).as_vec3().length() <= rules(world).stop_distance && visible_from(world, cell, f));
        if !reached || world.dismantling_fixture(f) || world.fixture_relocating(furniture_id) {
            interrupt_citizen_task(world, i, true);
            return;
        }
    }
    let speed = rules(world).actions[c.wrench_rig()].speed;
    let c = &mut world.citizens[i];
    if starting {
        crate::work_supplies::face(c, f.pos);
        c.held_tool = Some(crate::HeldTool::Wrench);
        c.set_anim(AnimState::Wrench, true);
        c.anim_time = dt * speed;
    } else {
        //通用调度已经推进了一次模拟步，只补上该骨架的速度差。
        c.anim_time += dt * (speed - 1.0);
    }
    remaining -= dt;
    if remaining <= 0.0 {
        let rules = rules(world);
        let action = if world.furniture[index].hp < world.furniture[index].max_hp {
            let amount = (rules.base + world.citizens[i].diligence(world) * rules.diligence).round();
            let f = &mut world.furniture[index];
            f.hp = (f.hp + amount).min(f.max_hp);
            "repair_entity"
        } else {
            let refill = rules.refill;
            let f = &mut world.furniture[index];
            f.ammo = f.ammo.saturating_add(refill).min(f.max_ammo);
            "refill_ammo"
        };
        world.award_job_action(i, action);
        world.rev_world_state = world.rev_world_state.wrapping_add(1);
        let f = &world.furniture[index];
        if f.hp >= f.max_hp && f.ammo_serviced() {
            world.furniture[index].reserved_by = None;
            let c = &mut world.citizens[i];
            c.task = CitizenTask::Idle;
            c.held_tool = None;
            c.set_anim(AnimState::Idle, true);
            c.idle_timer = 0.3;
            return;
        }
        remaining += round_duration(world, &world.citizens[i], f);
    }
    world.citizens[i].task = CitizenTask::RepairSiege { furniture_id, remaining };
}

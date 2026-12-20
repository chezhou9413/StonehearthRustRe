use sh_assets::i18n::{self as lang, ExpectText as _};
use super::{FireState, Pit};
use crate::embark::CitizenGender;
use crate::pathfinder::find_path_to_any;
use crate::scheduler::interrupt_citizen_task;
use crate::storage::ItemQuality;
use crate::work_supplies::{self, Source, TRANSFER_TIME, face};
use crate::{AnimState, CitizenTask, GameWorld, ResourceId};
use serde::{Deserialize, Serialize};

//放好木料后换人，只需重新点火。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lighting {
    pub(super) pit: u32,
    phase: Phase,
}

//预约、拿在手里和投入炉内的木料分开结算。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
enum Phase {
    Collect(Source, ResourceId),
    Lift,
    Deliver,
    PutDown,
    Ignite,
}

//同城工人优先照管已经放好燃料的火塘，其余火塘从地面或容器取一份木料。
pub(crate) fn dispatch(world: &mut GameWorld, i: usize, targets: &mut Vec<Pit>) -> bool {
    let c = &world.citizens[i];
    if c.golem.is_some() || !c.backpack.is_empty() || c.carrying.is_some() || c.carrying_reserve.is_some() {
        return false;
    }
    let (start, owner) = (c.cell_pos(), c.work_player());
    let Some((index, &pit)) = targets.iter().enumerate().filter(|(_, p)| {
        p.owner == owner && world.topology.any_connected(start, &p.stands(world))
    }).min_by_key(|(_, p)| (p.state != FireState::Fueled, (p.pos.floor().as_ivec3() - start).length_squared())) else {
        return false;
    };
    let (phase, path) = if pit.state == FireState::Fueled {
        let Some(path) = find_path_to_any(&world.terrain, start, &pit.stands(world)) else { return false; };
        (Phase::Deliver, path)
    } else {
        let rules = world.resources.vanilla.clone().expect_text("sim.firepit.ignition_requires_definition_fire_pond");
        let Some((source, kind, _, _, path)) = work_supplies::route_with_quality(
            world, i, owner, None, false, |id| rules.firepit.fuels[id.0 as usize],
        ) else {
            //这一轮没有找到燃料，避免同城每个工人都遍历一次库存。
            targets.retain(|p| p.owner != owner || p.state != FireState::Cold);
            return false;
        };
        (Phase::Collect(source, kind), path)
    };
    targets.swap_remove(index);
    let c = &mut world.citizens[i];
    c.task = CitizenTask::LightFire(Lighting { pit: pit.id, phase });
    c.path = path.into();
    c.held_tool = None;
    true
}

impl Lighting {
    //居民详情显示实际的点火进度。
    pub(crate) fn label(self) -> &'static str {
        match self.phase {
            Phase::Collect(..) | Phase::Lift => lang::tr("sim.firepit.get_some_wood_fire"),
            Phase::Deliver | Phase::PutDown => lang::tr("sim.firepit.go_pond_get_wood"),
            Phase::Ignite => lang::tr("sim.firepit.ignition_s"),
        }
    }

    //已预约的箱中燃料不再分给其他工人。
    pub(crate) fn box_pickup(self) -> Option<(u32, ResourceId, ItemQuality)> {
        match self.phase {
            Phase::Collect(Source::Container(id, quality), kind) => Some((id, kind, quality)),
            _ => None,
        }
    }

    //中断取料归还预约，运输中断按原品质放回地面。
    pub(crate) fn release(self, world: &mut GameWorld, i: usize) {
        if let Phase::Collect(source, kind) = self.phase {
            work_supplies::release_source(world, Some((source, kind)), world.citizens[i].id);
        }
        crate::survival_tasks::drop_held_item_now(world, i);
    }

    //途中道路封闭、火塘搬迁或货物失效时统一释放任务。
    pub(crate) fn step(mut self, world: &mut GameWorld, i: usize, budget: &mut usize) {
        if self.advance(world, i, budget).is_none() { interrupt_citizen_task(world, i, false); }
    }

    //抵达货源和火塘后按实际动作交接，点火结束前不提供光照。
    fn advance(&mut self, world: &mut GameWorld, i: usize, budget: &mut usize) -> Option<()> {
        let c = &world.citizens[i];
        let (feet, owner, elapsed) = (c.cell_pos(), c.work_player(), c.anim_time);
        if !world.wants_fire(self.pit) { return None; }
        let pit = world.firepits().find(|p| p.id == self.pit && p.owner == owner && !p.state.is_lit())?;
        self.phase = match self.phase {
            Phase::Collect(source, kind) => {
                let pos = source.contact(world, owner, feet)?;
                let item = work_supplies::take_unit(world, source, kind, c.id)?;
                world.citizens[i].pick_up_item(item, pos);
                world.rev_world_state = world.rev_world_state.wrapping_add(1);
                Phase::Lift
            }
            Phase::Lift => {
                if elapsed < TRANSFER_TIME || *budget == 0 { return Some(()); }
                *budget -= 1;
                let path = find_path_to_any(&world.terrain, feet, &pit.stands(world))?;
                world.citizens[i].path = path.into();
                Phase::Deliver
            }
            Phase::Deliver => {
                if !pit.stands(world).contains(&feet) { return None; }
                let c = &mut world.citizens[i];
                face(c, pit.pos);
                if pit.state == FireState::Fueled {
                    c.set_anim(AnimState::LightFire, true);
                    Phase::Ignite
                } else {
                    c.carrying?;
                    c.set_anim(AnimState::CarryPutdown, true);
                    Phase::PutDown
                }
            }
            Phase::PutDown => {
                if elapsed < TRANSFER_TIME { return Some(()); }
                if pit.state != FireState::Cold || !pit.stands(world).contains(&feet) { return None; }
                world.citizens[i].take_hand_cargo()?;
                world.ledger.mark_dirty();
                pit.set(world, FireState::Fueled);
                world.citizens[i].set_anim(AnimState::LightFire, true);
                Phase::Ignite
            }
            Phase::Ignite => {
                let gender = usize::from(c.gender == CitizenGender::Female);
                let rules = &world.resources.vanilla.as_ref().expect_text("sim.firepit.ignition_requires_definition_fire_pond").firepit;
                if elapsed < rules.lighting[gender] { return Some(()); }
                if pit.state != FireState::Fueled || !pit.stands(world).contains(&feet) { return None; }
                pit.set(world, FireState::Lit);
                let c = &mut world.citizens[i];
                c.task = CitizenTask::Idle;
                c.idle_timer = 0.0;
                c.set_anim(AnimState::Idle, true);
                return Some(());
            }
        };
        world.citizens[i].task = CitizenTask::LightFire(*self);
        Some(())
    }
}

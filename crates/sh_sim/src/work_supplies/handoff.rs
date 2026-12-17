use crate::{CitizenTask, GameWorld, entity::Citizen};
use glam::{IVec3, Vec3};

impl Citizen {
    //放下动作期间配件仍属于工人，动作结束后才转到工地。
    pub fn placing_fixture(&self) -> bool {
        use crate::AnimState;
        if !matches!(self.anim_state, AnimState::CarryPutdown | AnimState::CarryPutdownMid | AnimState::CarryPutdownHigh) {
            return false;
        }
        match self.task {
            CitizenTask::WorkSupply(trip) => trip.fixture_job().is_some(),
            CitizenTask::BuildWork { kind: crate::BuildWorkKind::BuildStandaloneFurniture { .. }, .. } => true,
            _ => false,
        }
    }

    //面向当前可触及的位置放置。切换交接高度才重新开始动作。
    pub(crate) fn fixture_putdown_done(&mut self, pos: Vec3) -> bool {
        let anim = super::carry_animation(pos.y.floor() as i32 - self.cell_pos().y, false);
        if self.anim_state == anim { return self.anim_time >= super::TRANSFER_TIME; }
        super::face(self, pos);
        self.held_tool = None;
        self.set_anim(anim, true);
        false
    }
}

//只在放下动作的起止帧检查支撑、配件和品质，交付前打断仍可退回原物。
pub(super) fn put_down(
    world: &mut GameWorld,
    i: usize,
    site: usize,
    idx: usize,
    edge: IVec3,
) -> bool {
    let check_ready = |world: &GameWorld| {
        let fixture = &world.buildings[site].fixtures[idx];
        let worker = &world.citizens[i];
        if fixture.delivered_to_site()
            || worker.carrying_food.expired(world.tick_count)
            || !world.fixture_supported(fixture)
        {
            return None;
        }
        let id = world.resources.find(&fixture.uri)?;
        let valid = match (worker.carrying, worker.carrying_reserve.as_deref()) {
            (Some(kind), None) => {
                kind == id
                    && worker.carrying_voxels == 0
                    && fixture
                        .requested_quality()
                        .is_none_or(|q| worker.carrying_quality == q)
            }
            (None, Some(key)) => {
                fixture.requested_quality().is_none()
                    && world.reserve_resource(key) == Some(id)
            }
            _ => false,
        };
        valid.then_some(id)
    };

    let Some(id) = check_ready(world) else {
        crate::scheduler::interrupt_citizen_task(world, i, true);
        return false;
    };

    let pos = edge.as_vec3() + Vec3::splat(0.5);
    let worker = &mut world.citizens[i];
    if !worker.fixture_putdown_done(pos) { return false; }
    let fixture = &mut world.buildings[site].fixtures[idx];
    fixture.delivered = worker.take_hand_cargo();
    fixture.delivered_reserve = worker.carrying_reserve.take();
    world.workshop_item_used(world.buildings[site].owner, id);
    world.events.push(crate::resources::SimEvent::ItemDelivered {
        pos,
        kind: id,
        animated: true,
    });
    world.ledger.mark_dirty();
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    true
}

use super::ModRuntime;
use sh_assets::native::Point;
use sh_mod_api::Call;
use sh_sim::{Citizen, CitizenTask, GameWorld};
use std::collections::HashMap;

//只记录活动切换，移动中的坐标变化不产生脚本调用。
#[derive(Clone, Copy, PartialEq, Eq)]
struct State {
    name: &'static str,
    other: u32,
    owner: u8,
}

#[derive(Default)]
pub(super) struct History {
    //记录上次实际可见性，隐藏期间的变化不补发给玩家。
    last: HashMap<u32, (State, bool)>,
    changes: Vec<(Point, u32, State, [f32; 3], bool)>,
}

impl History {
    //先结束旧活动再开始新活动，换目标也会有一对通知。
    fn observe(&mut self, point: Point, actor: u32, now: State, pos: [f32; 3]) {
        //目标切换到另一座城镇时，新位置只属于当前观察者。
        if let Some((old, true)) = self.last.insert(actor, (now, true)) && old.owner == now.owner {
            if old == now { return; }
            self.changes.push((point, actor, old, pos, false));
            if old.name == "downed" {
                self.changes.push((point, actor, State { name: "rescued", ..now }, pos, true));
            }
        }
        self.changes.push((point, actor, now, pos, true));
    }
}

//细分阶段共享一个活动名，取货、搬运和入库不会连续发三句台词。
fn resident(c: &Citizen) -> State {
    use CitizenTask::*;
    let mut other = 0;
    let name = if c.is_incapacitated() { "downed" }
    else if let Some(talk) = c.conversation {
        other = talk.partner_id;
        if talk.speaking { "chat" } else { "listen" }
    } else {
        match c.task {
            Idle => "idle",
            MoveTo | Manual { .. } | DepartTown { .. } | AwaitExit { .. } | Teleport { .. } => "move",
            Fight { .. } => { other = c.fighting_monster().unwrap_or(0); "fight" }
            Panic { threat, .. } => { other = threat; "flee" }
            Rescue { target_citizen_id, .. } => { other = target_citizen_id; "rescue" }
            HealPatient { patient_id, .. } | ClericCare { patient_id, .. } => { other = patient_id; "heal" }
            PetChat { pet_id } => { other = pet_id; "pet_chat" }
            Pray { .. } => "pray",
            Sleep { .. } => "sleep", SeekBed { .. } => "seek_bed",
            SeekFood { .. } => "seek_food", Eat { .. } => "eat",
            Harvest { .. } | DropHarvest { .. } => "harvest",
            FarmWork { .. } | Fertilize(_) | Planter(_) => "farm",
            MineWork { .. } => "mine", BuildWork { .. } => "build",
            AnimalWork(_) | TendPasture { .. } => "herd",
            TrapPatrol { .. } => "trap", PatrolDuty { .. } => "patrol",
            ModWork { .. } => "mod_work",
            CraftWork { .. } | CraftHandling(_) | WorkSupply(_) | CraftDelivery(_) => "craft",
            HaulPickup { .. } | HaulDeliver { .. } | HaulLoose { .. } | ClearItem { .. }
                | PickingUp { .. } | PuttingDown { .. } => "haul",
            CollectGear(_) | CollectTool(_) | Promoting { .. } => "equip",
            VictoryParty { .. } | Dance { .. } | Celebrate { .. } | Farewell { .. } => "celebrate",
            LightFire(_) | AdmireFire { .. } => "fire",
            RepairSiege { .. } => "repair", Activity(_) => "activity",
            ConsumeNeed(_) => "consume", Alter(_) => "alter",
        }
    };
    State { name, other, owner: c.owner }
}

impl ModRuntime {
    //模拟步结束后统一分发。怪物通知只对有视野的交战城镇开放。
    pub(super) fn activities(&mut self, world: &mut GameWorld, citizens: bool, enemies: bool) {
        let history = &mut self.history;
        if citizens {
            for c in &world.citizens {
                history.observe(Point::CitizenActivity, c.id, resident(c), c.pos.to_array());
            }
        }
        if enemies {
            for m in &world.hostiles {
                let target = m.target_citizen.and_then(|id| world.citizens.by_id(id));
                let owner = target.map(|c| c.owner).or(m.target_town).unwrap_or(0);
                let name = if m.panic.is_some() { "flee" }
                    else if m.attack_anim_timer > 0.0 { "attack" }
                    else if target.is_some() { "pursue" }
                    else if m.moving { "search" } else { "idle" };
                let state = State { name, owner, other: target.map_or(0, |c| c.id) };
                //状态不变时分散视野检查，避免所有敌人每个模拟步都扫描居民。
                if history.last.get(&m.id).is_some_and(|(old, _)| *old == state)
                    && !world.tick_count.wrapping_add(u64::from(m.id)).is_multiple_of(20) { continue; }
                if world.mod_enemy_visible(owner, m) {
                    history.observe(Point::HostileActivity, m.id, state, m.pos);
                } else { history.last.insert(m.id, (state, false)); }
            }
        }
        if world.tick_count.is_multiple_of(40) {
            history.last.retain(|id, _| world.citizens.by_id(*id).is_some() || world.hostiles.by_id(*id).is_some());
        }
        if history.changes.is_empty() { return; }
        let mut changes = std::mem::take(&mut history.changes);
        for (point, actor, state, pos, start) in changes.drain(..) {
            let mut call = Call::new(state.name, if start { 1.0 } else { 0.0 });
            call.actor = actor;
            call.owner = state.owner.into();
            call.pos = pos;
            call.args[0] = state.other.into();
            self.emit(world, point, state.name, call);
        }
        self.history.changes = changes;
    }
}

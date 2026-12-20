use sh_assets::i18n as lang;
use glam::IVec3;
use sh_assets::native::Point;
use sh_mod_api::{Call, WORK_ABORT, WORK_GOTO, WORK_MOVE};
use sh_sim::{CitizenTask, GameWorld, ModActivity};
use super::ModRuntime;

//每次步骤回调只影响当前居民的本项工作，默认按定义顺序执行。
pub(super) struct Transition {
    actor: u32,
    slot: usize,
    next: usize,
    point: Option<IVec3>,
    moved: bool,
    abort: bool,
}

impl Transition {
    //只允许在已经送达原料且本步骤倒计时结束的回调中选择分支。
    pub fn new(w: &GameWorld, owner: u8, actor: u32, ns: &str) -> Option<Self> {
        let c = w.citizens.iter().find(|c| c.id == actor && c.owner == owner)?;
        let CitizenTask::ModWork { slot, remaining: 0, activity } = c.task else { return None };
        if w.resources.native.hooks(Point::Work)[slot].namespace != ns { return None; }
        Some(Self { actor, slot, next: activity.step_index + 1, point: activity.waypoint, moved: false, abort: false })
    }

    //坐标使用世界格。返回工位时清除临时站位，继续保留原台面的预约。
    pub fn command(&mut self, w: &GameWorld, op: u32, a: &str, b: &str, n: i64) -> Option<i64> {
        let steps = &w.resources.mod_work[self.slot].steps;
        match op {
            WORK_ABORT => self.abort = true,
            WORK_GOTO => self.next = if a == "finish" { steps.len() } else { steps.iter().position(|s| s.id == a)? },
            WORK_MOVE => {
                self.point = if a == "station" { None } else {
                    let cell = IVec3::new(a.parse().ok()?, n.try_into().ok()?, b.parse().ok()?);
                    if !w.mod_work_destination(self.actor, cell) { return Some(0); }
                    Some(cell)
                };
                self.moved = true;
            }
            _ => return None,
        }
        Some(1)
    }

    //没有下一步时不能接受行走指令，避免无声丢弃移动目标。
    pub fn accepts(&self, w: &GameWorld) -> bool {
        if self.abort { return false; }
        if self.moved && self.next == w.resources.mod_work[self.slot].steps.len() {
            log::error!("{}", lang::trf("mods.steps.work_s_over_move_will", &[format_args!("{}", w.resources.native.hooks(Point::Work)[self.slot].def.id)]));
            return false;
        }
        true
    }

    //最终步骤保留待结算状态，由主工作回调统一发放产物。
    pub fn commit(self, w: &mut GameWorld, owner: u8) {
        if self.next < w.resources.mod_work[self.slot].steps.len() {
            w.continue_mod_work(owner, self.actor, self.slot, self.next, self.point);
        }
    }
}

impl ModRuntime {
    //每一步最多调用一个作者指定的处理器。无处理器的中间步骤直接转到下一步。
    pub(super) fn work_progress(&mut self, world: &mut GameWorld, slot: usize, activity: ModActivity, mut call: Call<'_>) {
        let native = self.native.clone();
        let hook = &native.hooks(Point::Work)[slot];
        let def = hook.def.work.as_ref().unwrap();
        let (owner, actor) = (call.owner as u8, call.actor);
        call.args = [activity.station.unwrap_or(0).into(), activity.delivered.into(),
            u8::from(activity.automatic).into(), activity.step_index as f64];
        if let Some(step) = def.steps.get(activity.step_index) {
            if let Some(handler) = world.resources.mod_work[slot].handlers[activity.step_index] {
                let mut frame = Call::new(&step.id, activity.ticks(def).into());
                frame.actor = actor;
                frame.owner = call.owner;
                frame.level = call.level;
                frame.pos = call.pos;
                frame.args = call.args;
                if !self.run(world, &native.hooks(Point::WorkStep)[handler], frame) {
                    world.finish_mod_work(owner, actor, slot, false);
                    return;
                }
                if world.pending_mod_work(owner, actor, slot).is_none() { return; }
            } else if activity.step_index + 1 < def.steps.len() {
                world.continue_mod_work(owner, actor, slot, activity.step_index + 1, activity.waypoint);
                return;
            }
        }
        call.input = def.ticks.get().into();
        call.result = call.input;
        let success = self.run(world, hook, call);
        world.finish_mod_work(owner, actor, slot, success);
    }
}

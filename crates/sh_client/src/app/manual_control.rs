use super::{RunningState, dispatch_player_command};
use crate::ui::{SelectedTarget, ToolMode};
use glam::Vec3;
use sh_sim::{CitizenTask, PlayerCommand, multiplayer::CitizenControl};

//方向变化立即提交，持续按住时按模拟时钟续期。
#[derive(Clone, Copy)]
pub(super) struct Control {
    id: u32,
    direction: [i8; 3],
    sent: u64,
    confirmed: bool,
}

impl RunningState {
    //使用当前镜头接管选中的居民，保留镜头朝向和玩家缩放。
    pub(super) fn toggle_control(&mut self, id: u32) {
        if self.control.is_some_and(|c| c.id == id) {
            self.stop_control();
            return;
        }
        self.stop_control();
        let Some(c) = self.world.citizens.by_id(id) else { return };
        if !self.world.can_control_citizen(self.world.viewer, c) { return; }
        self.camera.focus_on(c.pos + Vec3::Y);
        self.tool = ToolMode::Select;
        self.keys_down.clear();
        self.control = Some(Control { id, direction: [0; 3], sent: self.world.tick_count, confirmed: false });
        dispatch_player_command(self, PlayerCommand::ControlCitizen { citizen_id: id, input: CitizenControl::Begin });
    }

    //退回自动工作时清掉方向键，避免沿用按住的键平移地图。
    pub(super) fn stop_control(&mut self) {
        let Some(c) = self.control.take() else { return };
        self.keys_down.clear();
        dispatch_player_command(self, PlayerCommand::ControlCitizen { citizen_id: c.id, input: CitizenControl::End });
    }

    //相对镜头选择八个相邻方向，竖直方向只允许沿梯子移动。
    pub(super) fn update_control(&mut self, forward: f32, right: f32, up: f32) {
        let Some(control) = &mut self.control else { return };
        let id = control.id;
        let now = self.world.tick_count;
        let Some(c) = self.world.citizens.by_id(id) else { self.stop_control(); return };
        if self.selected != Some(SelectedTarget::Citizen(id)) || self.tool != ToolMode::Select
            || !self.world.can_control_citizen(self.world.viewer, c) {
            self.stop_control();
            return;
        }
        if matches!(c.task, CitizenTask::Manual { .. }) {
            control.confirmed = true;
        } else if control.confirmed || now >= control.sent + 40 {
            self.stop_control();
            return;
        } else { return; }
        self.camera.follow_citizen(c.pos);
        let d = (self.camera.flat_forward() * forward + self.camera.flat_right() * right).normalize_or_zero();
        let axis = |v: f32| if v.abs() < std::f32::consts::FRAC_PI_8.sin() { 0 } else { v.signum() as i8 };
        let direction = if up != 0.0 { [0, up as i8, 0] } else { [axis(d.x), 0, axis(d.z)] };
        if direction != control.direction || now >= control.sent + 10 {
            control.direction = direction;
            control.sent = now;
            dispatch_player_command(self, PlayerCommand::ControlCitizen { citizen_id: id, input: CitizenControl::Move(direction) });
        }
    }
}

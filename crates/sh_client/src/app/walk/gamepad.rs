use glam::Vec2;
use super::interaction::Action;

//摇杆保留模拟量，跳跃、切换视角和互动只取按下的那一帧。
#[derive(Default)]
pub(super) struct Input {
    pub movement: Vec2,
    pub look: Vec2,
    pub sprint: bool,
    pub jump: bool,
    pub ride_view: bool,
    pub flapping: bool,
    pub fire: bool,
    pub drake_attack: bool,
    pub toggle: bool,
    pub exit: bool,
    pub action: Option<Action>,
}

//只轮询已连接的手柄。没有手柄时降低设备探测频率。
#[derive(Default)]
pub(in crate::app) struct Gamepad {
    #[cfg(target_os = "windows")]
    slot: Option<u32>,
    #[cfg(target_os = "windows")]
    scan_at: f32,
    #[cfg(target_os = "windows")]
    buttons: u16,
}

#[cfg(target_os = "windows")]
use windows_sys::Win32::UI::Input::XboxController::*;

//径向死区外重新映射到整个速度范围，斜推摇杆也不超速。
#[cfg(target_os = "windows")]
fn stick(x: i16, y: i16, deadzone: u16) -> Vec2 {
    let v = Vec2::new(f32::from(x), f32::from(y));
    let start = f32::from(deadzone);
    let speed = ((v.length() - start) / (32767.0 - start)).clamp(0.0, 1.0);
    v.normalize_or_zero() * speed
}

//读取系统分配给当前手柄的按键与摇杆。
#[cfg(target_os = "windows")]
fn read(slot: u32) -> Option<XINPUT_GAMEPAD> {
    let mut state = std::mem::MaybeUninit::<XINPUT_STATE>::uninit();
    //成功时系统保证写入整个结构，未连接的端口不读输出。
    unsafe {
        if XInputGetState(slot, state.as_mut_ptr()) != 0 { return None; }
        Some(state.assume_init().Gamepad)
    }
}

impl Gamepad {
    //平台没有 XInput 时仍使用键鼠。
    #[cfg(not(target_os = "windows"))]
    pub(super) fn poll(&mut self, _: f32) -> Input { Input::default() }

    //重新连接时记住已按住的键，避免误触切换或互动。
    #[cfg(target_os = "windows")]
    pub(super) fn poll(&mut self, now: f32) -> Input {
        let pad = if let Some(slot) = self.slot {
            let Some(pad) = read(slot) else {
                self.slot = None;
                return Input::default();
            };
            pad
        } else {
            if now < self.scan_at { return Input::default(); }
            self.scan_at = now + 1.0;
            let Some((slot, pad)) = (0..4).find_map(|slot| read(slot).map(|p| (slot, p))) else {
                return Input::default();
            };
            self.slot = Some(slot);
            self.buttons = pad.wButtons;
            pad
        };
        let pressed = pad.wButtons & !self.buttons;
        self.buttons = pad.wButtons;
        Input {
            movement: stick(pad.sThumbLX, pad.sThumbLY, XINPUT_GAMEPAD_LEFT_THUMB_DEADZONE),
            look: stick(pad.sThumbRX, pad.sThumbRY, XINPUT_GAMEPAD_RIGHT_THUMB_DEADZONE),
            sprint: pad.wButtons & XINPUT_GAMEPAD_LEFT_THUMB != 0
                || u16::from(pad.bLeftTrigger) > XINPUT_GAMEPAD_TRIGGER_THRESHOLD,
            jump: pressed & XINPUT_GAMEPAD_A != 0,
            ride_view: pressed & XINPUT_GAMEPAD_RIGHT_THUMB != 0,
            flapping: pad.wButtons & XINPUT_GAMEPAD_A != 0,
            fire: u16::from(pad.bRightTrigger) > XINPUT_GAMEPAD_TRIGGER_THRESHOLD,
            drake_attack: pressed & XINPUT_GAMEPAD_LEFT_SHOULDER != 0,
            toggle: pressed & XINPUT_GAMEPAD_BACK != 0,
            exit: pressed & XINPUT_GAMEPAD_B != 0,
            action: if pressed & XINPUT_GAMEPAD_X != 0 { Some(Action::Use) }
                else if pressed & XINPUT_GAMEPAD_Y != 0 { Some(Action::Ask) }
                else if pressed & XINPUT_GAMEPAD_RIGHT_SHOULDER != 0 { Some(Action::Pat) }
                else { None },
        }
    }
}

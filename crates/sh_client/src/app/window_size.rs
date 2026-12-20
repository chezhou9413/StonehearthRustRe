use sh_assets::i18n as lang;
use std::mem::size_of;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFO};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::platform::windows::MonitorHandleExtWindows;
use winit::window::Window;

//按实际显示器和窗口边框限制初始客户区，任务栏位于任一侧都能显示完整窗口。
pub(super) fn fit_work_area(window: &Window) {
    let Some(monitor) = window.current_monitor() else {
        return;
    };
    let empty = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        rcMonitor: empty,
        rcWork: empty,
        dwFlags: 0,
    };
    //句柄来自窗口当前显示器，系统写入的结构长度由 cbSize 指定。
    if unsafe { GetMonitorInfoW(monitor.hmonitor(), &mut info) } == 0 {
        log::warn!("{}", lang::trf("client.app.failed_read_monitor_workspace", &[format_args!("{}", std::io::Error::last_os_error())]));
        return;
    }
    let work = info.rcWork;
    let inner = window.inner_size();
    let outer = window.outer_size();
    let border_w = outer.width.saturating_sub(inner.width);
    let border_h = outer.height.saturating_sub(inner.height);
    let width = (work.right - work.left) as u32;
    let height = (work.bottom - work.top) as u32;
    let fitted = PhysicalSize::new(
        inner.width.min(width.saturating_sub(border_w)).max(1),
        inner.height.min(height.saturating_sub(border_h)).max(1),
    );
    if fitted != inner {
        let _ = window.request_inner_size(fitted);
    }
    if let Ok(pos) = window.outer_position() {
        let right = (work.right - (fitted.width + border_w) as i32).max(work.left);
        let bottom = (work.bottom - (fitted.height + border_h) as i32).max(work.top);
        let visible = PhysicalPosition::new(pos.x.clamp(work.left, right), pos.y.clamp(work.top, bottom));
        if visible != pos {
            window.set_outer_position(visible);
        }
    }
}

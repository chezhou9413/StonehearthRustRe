use std::{cell::RefCell, num::NonZeroIsize, process::Command, sync::OnceLock, time::Instant};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindow, GetWindowTextW, GetWindowThreadProcessId, PostMessageW, SetWindowPos,
    GW_CHILD, GW_HWNDNEXT, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOZORDER, WM_CLOSE,
};
use winit::{dpi::{PhysicalPosition, PhysicalSize}, raw_window_handle::{HasWindowHandle, RawWindowHandle, Win32WindowHandle},
    window::{Window, WindowAttributes}};

const HOST: &str = "IRONVOXEL_PLAY_HOST";
static EMBEDDED: OnceLock<bool> = OnceLock::new();

//子进程使用独立的渲染设备，客户区由编辑器保留，父窗口在游戏退出前不销毁。
pub struct Host {
    parent: isize,
    pid: u32,
    rect: [i32; 4],
}

impl Host {
    //窗口句柄只传给此次播放启动的客户端。
    pub fn start(window: &Window, cmd: &mut Command, rect: [i32; 4]) -> Result<(Self, std::process::Child), String> {
        let RawWindowHandle::Win32(handle) = window.window_handle().map_err(|e| e.to_string())?.as_raw()
            else { return Err("编辑器没有 Win32 窗口".into()); };
        let parent = handle.hwnd.get();
        let [x,y,w,h] = rect;
        cmd.env(HOST, format!("{parent} {} {x} {y} {w} {h}", std::process::id()));
        let child = cmd.spawn().map_err(|e| format!("启动游戏失败 {e}"))?;
        Ok((Self { parent, pid: child.id(), rect: [0; 4] }, child))
    }

    //只操作当前播放进程在本编辑器下创建的直接子窗口。
    fn child(&self) -> Option<isize> {
        let mut handle = unsafe { GetWindow(self.parent, GW_CHILD) };
        while handle != 0 {
            let mut owner = 0;
            unsafe { GetWindowThreadProcessId(handle, &mut owner); }
            if owner == self.pid { return Some(handle); }
            handle = unsafe { GetWindow(handle, GW_HWNDNEXT) };
        }
        None
    }

    //位置以父窗口客户区的物理像素表示。异步调整避免两个事件循环互等。
    pub fn layout(&mut self, rect: [i32; 4]) -> Result<Option<String>, String> {
        let Some(child) = self.child() else { return Ok(None) };
        if self.rect != rect {
            let [x,y,w,h] = rect;
            let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
            if unsafe { SetWindowPos(child, 0, x, y, w, h, flags) } == 0 {
                return Err(format!("调整游戏视口失败 {}", std::io::Error::last_os_error()));
            }
            self.rect = rect;
        }
        let mut buf = [0u16; 192];
        let n = unsafe { GetWindowTextW(child, buf.as_mut_ptr(), buf.len() as i32) };
        Ok(Some(String::from_utf16_lossy(&buf[..n as usize])))
    }

    //交给游戏的正常退出流程，城镇中仍有保存和取消选项。
    pub fn stop(&self) -> Result<(), String> {
        let child = self.child().ok_or("游戏还在创建窗口")?;
        if unsafe { PostMessageW(child, WM_CLOSE, 0, 0) } == 0 {
            return Err(format!("发送退出请求失败 {}", std::io::Error::last_os_error()));
        }
        Ok(())
    }
}

//客户端创建窗口前检查宿主和尺寸，不显示独立顶层窗口。
pub fn client(attrs: WindowAttributes) -> Result<WindowAttributes, String> {
    let Some(info) = std::env::var_os(HOST) else { return Ok(attrs) };
    let info = info.into_string().map_err(|_| "编辑器窗口参数无效")?;
    let mut args = info.split_ascii_whitespace();
    let mut next = || args.next().ok_or("编辑器窗口参数缺失");
    let hwnd = next()?.parse::<NonZeroIsize>().map_err(|_| "编辑器句柄无效")?;
    let pid = next()?.parse::<u32>().map_err(|_| "编辑器进程无效")?;
    let mut owner = 0;
    unsafe { GetWindowThreadProcessId(hwnd.get(), &mut owner); }
    if owner == 0 || owner != pid { return Err("编辑器窗口已关闭".into()); }
    let mut coord = || next()?.parse::<i32>().map_err(|_| "编辑器视口尺寸无效");
    let (x, y, w, h) = (coord()?, coord()?, coord()?, coord()?);
    if w <= 0 || h <= 0 { return Err("编辑器视口为空".into()); }
    let parent = RawWindowHandle::Win32(Win32WindowHandle::new(hwnd));
    //句柄已核对进程，宿主保持窗口存活至子进程结束。
    let attrs = unsafe { attrs.with_parent_window(Some(parent)) };
    EMBEDDED.set(true).map_err(|_| "重复连接编辑器")?;
    Ok(attrs.with_decorations(false).with_resizable(false)
        .with_position(PhysicalPosition::new(x,y)).with_inner_size(PhysicalSize::new(w as u32,h as u32)))
}

//全屏与最大化由父窗口控制，普通游戏沿用玩家设置。
pub fn embedded() -> bool { EMBEDDED.get().is_some() }

//每半秒把真实游戏帧数据写入无边框子窗口标题，编辑器不采集后台地形页的耗时。
pub fn frame(window: &Window, draws: usize, gpu_ms: Option<f32>) {
    if !embedded() { return; }
    thread_local! {
        static TIMES: RefCell<(Instant, u32)> = RefCell::new((Instant::now(), 0));
    }
    TIMES.with_borrow_mut(|(start, count)| {
        *count += 1;
        let seconds = start.elapsed().as_secs_f32();
        if seconds < 0.5 { return; }
        let fps = *count as f32 / seconds;
        let mut label = format!("{fps:.1} FPS    {:.2} ms", 1000.0 / fps);
        if draws > 0 { label.push_str(&format!("    绘制 {draws} 批")); }
        if let Some(ms) = gpu_ms { label.push_str(&format!("    GPU {ms:.2} ms")); }
        window.set_title(&label);
        *count = 0;
        *start = Instant::now();
    });
}

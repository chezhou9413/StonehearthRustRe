use sh_assets::i18n as lang;
use std::collections::HashMap;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use object::{Object, ObjectSection, ObjectSymbol, SectionKind};
use windows_sys::Win32::{Foundation::DuplicateHandle, System::{
    Diagnostics::Debug::{CONTEXT, CONTEXT_CONTROL_AMD64, GetThreadContext},
    LibraryLoader::GetModuleHandleW,
    Threading::{GetCurrentProcess, GetCurrentThread, ResumeThread, SuspendThread, THREAD_GET_CONTEXT, THREAD_SUSPEND_RESUME},
}};
use sh_assets::profile::Stat;

type Samples = HashMap<Arc<str>, Stat>;

//只对本进程创建窗口的线程采样，符号读取、解析和统计均在分析线程完成。
pub(super) struct Sampler {
    stop: mpsc::Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
    samples: Arc<Mutex<Samples>>,
    failure: mpsc::Receiver<String>,
}

impl Sampler {
    //复制当前游戏主线程的句柄，无需调试权限。
    pub fn start() -> Result<Self, String> {
        let mut handle = 0;
        let process = unsafe { GetCurrentProcess() };
        let ok = unsafe { DuplicateHandle(process, GetCurrentThread(), process, &mut handle,
            THREAD_GET_CONTEXT | THREAD_SUSPEND_RESUME, 0, 0) };
        if ok == 0 { return Err(std::io::Error::last_os_error().to_string()); }
        let main = unsafe { OwnedHandle::from_raw_handle(handle as _) };
        let samples = Arc::new(Mutex::new(Samples::new()));
        let shared = samples.clone();
        let (stop, rx) = mpsc::channel();
        let (error, failure) = mpsc::channel();
        let thread = std::thread::Builder::new().name("sh-profile-sampler".into()).spawn(move || {
            if let Err(e) = sample(main, rx, shared) {
                log::error!("{}", lang::trf("client.profiler.failed_sample_main_thread_range", &[format_args!("{e}")]));
                let _ = error.send(e.to_string());
            }
        }).map_err(|e| e.to_string())?;
        Ok(Self { stop, thread: Some(thread), samples, failure })
    }

    //只交换汇总表，主线程无需等待符号解析。
    pub fn take(&self) -> (Samples, Option<String>) {
        (std::mem::take(&mut *self.samples.lock().unwrap()), self.failure.try_recv().ok())
    }

    //采集结束后先停止采样线程，再取走尾段数据。
    pub fn stop(&mut self) {
        if let Some(worker) = self.thread.take() {
            let _ = self.stop.send(());
            if worker.join().is_err() { log::error!("{}", lang::tr("client.profiler.function_sample_liner_abnormally_exit")); }
        }
    }
}

impl Drop for Sampler {
    fn drop(&mut self) { self.stop(); }
}

//系统读取控制寄存器要求上下文按十六字节对齐。
#[repr(align(16))]
struct Aligned(CONTEXT);

//暂停与恢复之间只读取指令位置，不分配、不加锁、不访问游戏数据。
fn position(main: &OwnedHandle) -> std::io::Result<u64> {
    let handle = main.as_raw_handle() as isize;
    let mut context = Aligned(unsafe { std::mem::zeroed() });
    context.0.ContextFlags = CONTEXT_CONTROL_AMD64;
    unsafe {
        if SuspendThread(handle) == u32::MAX { return Err(std::io::Error::last_os_error()); }
        let ok = GetThreadContext(handle, &mut context.0);
        let error = windows_sys::Win32::Foundation::GetLastError();
        if ResumeThread(handle) == u32::MAX { return Err(std::io::Error::last_os_error()); }
        if ok == 0 { return Err(std::io::Error::from_raw_os_error(error as i32)); }
    }
    Ok(context.0.Rip)
}

//读取本次运行的可执行文件自带的 COFF 符号，按实际装载基址定位机器函数。
fn sample(main: OwnedHandle, stop: mpsc::Receiver<()>, shared: Arc<Mutex<Samples>>) -> Result<(), Box<dyn std::error::Error>> {
    let bytes = std::fs::read(std::env::current_exe()?)?;
    let exe = object::read::pe::PeFile64::parse(&*bytes)?;
    let base = unsafe { GetModuleHandleW(std::ptr::null()) } as u64;
    let range = exe.sections().find(|s| s.kind() == SectionKind::Text)
        .map(|s| s.address()..s.address() + s.size()).ok_or(lang::tr("client.profiler.missing_code_segment"))?;
    let mut names: Vec<_> = exe.symbols().filter_map(|symbol| {
        let addr = symbol.address();
        let name = symbol.name().ok()?;
        (range.contains(&addr) && !name.starts_with('.') && !name.is_empty()).then_some((addr, name))
    }).collect();
    if names.is_empty() { return Err(lang::tr("client.profiler.construction_does_keep_function_symbol").into()); }
    names.sort_unstable_by_key(|s| s.0);
    let mut resolved = HashMap::<usize, Arc<str>>::new();
    let other: Arc<str> = lang::tr("client.profiler.external_mod_system_waiting").into();
    let mut last = Instant::now();
    while let Err(mpsc::RecvTimeoutError::Timeout) = stop.recv_timeout(Duration::from_millis(3)) {
        let address = position(&main)?.wrapping_sub(base).wrapping_add(exe.relative_address_base());
        let now = Instant::now();
        let ns = (now - last).as_nanos() as u64;
        last = now;
        let i = names.partition_point(|s| s.0 <= address);
        let name = if !range.contains(&address) || i == 0 { &other } else {
            resolved.entry(i).or_insert_with(|| format!("{:#}", rustc_demangle::demangle(names[i-1].1)).into())
        };
        shared.lock().unwrap().entry(name.clone()).or_default().merge(Stat {
            calls: 1, total_ns: ns, self_ns: ns, max_ns: ns,
        });
    }
    Ok(())
}

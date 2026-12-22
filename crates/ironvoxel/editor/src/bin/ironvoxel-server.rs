use ironvoxel_editor::map::Project;
use ironvoxel_io::replication::serve;
use std::{net::TcpListener, path::PathBuf, sync::{Arc, Mutex}, time::{Duration, Instant}};

//只读场景服务端不创建窗口、图形设备和音频设备，也不覆盖源工程。
fn main() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let path = PathBuf::from(args.next().ok_or("请指定已有的 .ivworld 工程")?);
    if !path.is_file() { return Err(format!("未找到场景 {}", path.display())); }
    let address = args.next().map(|v| v.to_string_lossy().into_owned()).unwrap_or_else(|| "127.0.0.1:41730".into());
    let listener = TcpListener::bind(&address).map_err(|e| format!("监听 {address} 失败 {e}"))?;
    let world = Arc::new(Mutex::new(Project::open(&path)?));
    let source = world.clone();
    let network = std::thread::spawn(move || {
        serve(listener, move |wanted| source.lock().map_err(|_| "场景已停止")?.capture(wanted))
    });
    println!("IronVoxel {}  {}  {address}", ironvoxel::VERSION, path.display());
    let mut last = Instant::now();
    while !network.is_finished() {
        let now = Instant::now();
        world.lock().map_err(|_| "场景已停止")?.advance_server((now - last).as_secs_f32())?;
        last = now;
        std::thread::sleep(Duration::from_millis(25));
    }
    network.join().map_err(|_| "观察服务异常停止")?
}

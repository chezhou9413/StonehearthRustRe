use crate::network::{encode_packet, read_packet};
use ironvoxel::{MapId, VERSION, stream::RegionKey};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{collections::{BTreeMap, BTreeSet}, io::Write, net::{TcpListener, TcpStream}, sync::Arc, time::Duration};

//区域地址必须携带地图编号，两张地图相同坐标的数据永不互相覆盖。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Address {
    pub map: MapId,
    pub key: RegionKey,
}

#[derive(Serialize, Deserialize)]
struct Request {
    engine: String,
    regions: BTreeSet<Address>,
}

//一批更新包含后续帧的有序地址，未变化的区域保留上一轮快照。
#[derive(Serialize, Deserialize)]
struct Batch {
    engine: String,
    changed: Vec<Address>,
}

const MAX_WATCH: usize = 128;

//在分配区域内容之前拒绝越界和过大的订阅。
fn check(regions: &BTreeSet<Address>) -> Result<(), String> {
    if regions.len() > MAX_WATCH || regions.iter().any(|r| r.key.cell(0).is_none()) {
        return Err("区域订阅数量或坐标越界".into());
    }
    Ok(())
}

//单条连接持续保存已知状态，断开后重连从完整快照开始。
pub struct Client<T> {
    socket: TcpStream,
    visible: BTreeMap<Address, T>,
}

impl<T: DeserializeOwned> Client<T> {
    //适用于本机工具和受信任的局域网。
    pub fn connect(endpoint: &str) -> Result<Self, String> {
        let socket = TcpStream::connect(endpoint).map_err(|e| e.to_string())?;
        configure(&socket)?;
        Ok(Self { socket, visible: BTreeMap::new() })
    }

    //完整读完一批再替换客户端可见集合。连接错误后丢弃此客户端。
    pub fn sync(&mut self, regions: BTreeSet<Address>) -> Result<&BTreeMap<Address, T>, String> {
        check(&regions)?;
        let request = Request { engine: VERSION.into(), regions };
        let frame = encode_packet(&request).map_err(|e| format!("{e:?}"))?;
        self.socket.write_all(&frame).map_err(|e| e.to_string())?;
        let batch: Batch = read_packet(&mut self.socket).map_err(|e| format!("{e:?}"))?;
        if batch.engine != VERSION || batch.changed.len() > request.regions.len()
            || !batch.changed.windows(2).all(|w| w[0] < w[1]) {
            return Err("引擎或分区批次不匹配".into());
        }
        let mut updates = BTreeMap::<Address, T>::new();
        for address in batch.changed {
            if !request.regions.contains(&address) { return Err("服务端发送了未订阅的区域".into()); }
            let value = read_packet(&mut self.socket).map_err(|e| format!("{e:?}"))?;
            updates.insert(address, value);
        }
        if request.regions.iter().any(|key| !updates.contains_key(key) && !self.visible.contains_key(key)) {
            return Err("初始区域不完整".into());
        }
        self.visible.retain(|key, _| request.regions.contains(key));
        self.visible.append(&mut updates);
        Ok(&self.visible)
    }
}

//防止断开的客户端长期占用观察席位。
fn configure(socket: &TcpStream) -> Result<(), String> {
    let timeout = Some(Duration::from_secs(30));
    socket.set_read_timeout(timeout).and_then(|_| socket.set_write_timeout(timeout))
        .and_then(|_| socket.set_nodelay(true)).map_err(|e| e.to_string())
}

//由宿主一次捕获同一模拟步中所有订阅的区域，每个观察者只接收自己落后的部分。
fn observe<T: Serialize + PartialEq>(mut socket: TcpStream,
    capture: &impl Fn(&BTreeSet<Address>) -> Result<BTreeMap<Address, T>, String>) -> Result<(), String> {
    configure(&socket)?;
    let mut prior = BTreeMap::new();
    loop {
        let req: Request = read_packet(&mut socket).map_err(|e| format!("{e:?}"))?;
        if req.engine != VERSION { return Err(format!("引擎版本不匹配 {}", req.engine)); }
        check(&req.regions)?;
        let next = capture(&req.regions)?;
        if next.keys().ne(req.regions.iter()) { return Err("宿主返回的区域与订阅不一致".into()); }
        let changed = next.iter().filter_map(|(k, v)| (prior.get(k) != Some(v)).then_some(*k)).collect();
        let header = Batch { engine: VERSION.into(), changed };
        let bytes = encode_packet(&header).map_err(|e| format!("{e:?}"))?;
        socket.write_all(&bytes).map_err(|e| e.to_string())?;
        for key in header.changed {
            let bytes = encode_packet(&next[&key]).map_err(|e| format!("{e:?}"))?;
            socket.write_all(&bytes).map_err(|e| e.to_string())?;
        }
        prior = next;
    }
}

//只提供观察权限。网络写入不持有宿主锁，慢连接互不阻塞。
pub fn serve<T: Serialize + PartialEq>(listener: TcpListener,
    capture: impl Fn(&BTreeSet<Address>) -> Result<BTreeMap<Address, T>, String> + Send + Sync + 'static)
    -> Result<(), String> {
    let capture = Arc::new(capture);
    for next in listener.incoming() {
        let stream = next.map_err(|e| e.to_string())?;
        if Arc::strong_count(&capture) > 16 { continue; }
        let source = capture.clone();
        std::thread::Builder::new().name("iv-observer".into()).spawn(move || {
            if let Err(reason) = observe(stream, &*source) { eprintln!("观察连接已断开 {reason}"); }
        }).map_err(|e| e.to_string())?;
    }
    Ok(())
}

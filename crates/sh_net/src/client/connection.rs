use std::net::{TcpStream, ToSocketAddrs};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

//在后台解析域名并建立连接，取消加入时直接丢弃结果。
pub struct PendingConnection {
    task: JoinHandle<Result<(String, TcpStream), String>>,
}

impl PendingConnection {
    //域名和 IP 共用同一入口，端口使用穿透服务分配的公网端口。
    pub fn start(host: &str, port: &str) -> Result<Self, String> {
        let host = host.trim();
        let host = host.strip_prefix('[').and_then(|s| s.strip_suffix(']')).unwrap_or(host);
        if host.is_empty() || host.contains(['/', '\\']) || host.contains(char::is_whitespace)
            || host.contains(':') && host.parse::<std::net::Ipv6Addr>().is_err()
        {
            return Err("请填写域名或 IP 地址，无需协议前缀和路径".into());
        }
        let port = port.trim().parse::<u16>().ok().filter(|p| *p != 0)
            .ok_or("端口应为 1 到 65535 之间的整数")?;
        let host = host.to_owned();
        Ok(Self { task: thread::spawn(move || dial(&host, port)) })
    }

    //每帧只查看状态，避免解析域名期间阻塞菜单。
    pub fn ready(&self) -> bool { self.task.is_finished() }

    //取出已完成的连接和玩家填写的地址。
    pub(super) fn finish(self) -> Result<(String, TcpStream), String> {
        self.task.join().map_err(|_| "联机连接线程异常退出")?
    }
}

//按系统返回的地址顺序连接，IPv4 和 IPv6 共享四秒建连时间。
fn dial(host: &str, port: u16) -> Result<(String, TcpStream), String> {
    let addresses = (host, port).to_socket_addrs().map_err(|e| format!("无法解析 {host}，{e}"))?;
    let server = if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") };
    let deadline = Instant::now() + Duration::from_secs(4);
    let mut error = None;
    let mut addresses = addresses.peekable();
    while let Some(address) = addresses.next() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() { break; }
        let timeout = if addresses.peek().is_some() { remaining.min(Duration::from_secs(1)) } else { remaining };
        match TcpStream::connect_timeout(&address, timeout) {
            Ok(stream) => return Ok((server, stream)),
            Err(e) => error = Some(e),
        }
    }
    match error {
        Some(e) => Err(format!("连接 {server} 失败，{e}")),
        None => Err(format!("{host} 没有可用的 IP 地址")),
    }
}

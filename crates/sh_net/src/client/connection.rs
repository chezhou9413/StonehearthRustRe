use sh_assets::i18n as lang;
use std::net::{TcpStream, ToSocketAddrs};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

//在后台解析域名并建立连接，取消加入时直接丢弃结果。
pub struct PendingConnection {
    task: JoinHandle<Result<ReadyConnection, String>>,
}

//收到目录后仍未入房，客户端可以先按需重编本地物品表。
pub struct ReadyConnection {
    pub(super) server: String,
    pub(super) stream: TcpStream,
    pub order: Vec<String>,
}

impl PendingConnection {
    //域名和 IP 共用同一入口，端口使用穿透服务分配的公网端口。
    pub fn start(host: &str, port: &str, resources: std::sync::Arc<sh_assets::defs::ResourceCatalog>) -> Result<Self, String> {
        let host = host.trim();
        let host = host.strip_prefix('[').and_then(|s| s.strip_suffix(']')).unwrap_or(host);
        if host.is_empty() || host.contains(['/', '\\']) || host.contains(char::is_whitespace)
            || host.contains(':') && host.parse::<std::net::Ipv6Addr>().is_err()
        {
            return Err(lang::tr("net.client.please_fill_domain_name_ip").into());
        }
        let port = port.trim().parse::<u16>().ok().filter(|p| *p != 0)
            .ok_or(lang::tr("net.client.port_should_integer_number_between"))?;
        let host = host.to_owned();
        Ok(Self { task: thread::spawn(move || {
            use crate::protocol::{ClientPacket, NET_PROTOCOL_VERSION, read_packet, write_packet};
            let (server, mut stream) = dial(&host, port)?;
            stream.set_read_timeout(Some(Duration::from_secs(15))).map_err(|e| e.to_string())?;
            write_packet(&mut stream, &ClientPacket::ItemOrder {
                protocol_version: NET_PROTOCOL_VERSION, definition_stamp: resources.definition_stamp,
            }).map_err(|e| format!("发送联机目录请求失败，{e}"))?;
            let mut order = read_packet::<Result<Vec<String>, String>>(&mut stream)
                .map_err(|e| format!("接收物品目录失败，请核对联机协议 {NET_PROTOCOL_VERSION}，{e}"))??;
            stream.set_read_timeout(None).map_err(|e| e.to_string())?;
            if !order.is_empty() {
                resources.verify_peer_order(&order)?;
                if order.iter().eq(resources.items.iter().map(|item| &item.uri)) { order.clear(); }
            }
            Ok(ReadyConnection { server, stream, order })
        }) })
    }

    //每帧只查看状态，避免解析域名期间阻塞菜单。
    pub fn ready(&self) -> bool { self.task.is_finished() }

    //取出已完成的连接和玩家填写的地址。
    pub fn finish(self) -> Result<ReadyConnection, String> {
        self.task.join().map_err(|_| lang::tr("net.client.online_connection_route_exited_abnormally"))?
    }
}

//按系统返回的地址顺序连接，IPv4 和 IPv6 共享四秒建连时间。
fn dial(host: &str, port: u16) -> Result<(String, TcpStream), String> {
    let addresses = (host, port).to_socket_addrs().map_err(|e| lang::trf("net.client.could_initialise_bonobo", &[format_args!("{host}"), format_args!("{e}")]))?;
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
        Some(e) if e.kind() == std::io::ErrorKind::ConnectionRefused =>
            Err(lang::trf("net.client.connection_refused", &[format_args!("{server}")])),
        Some(e) => Err(lang::trf("net.client.connect_failed", &[format_args!("{server}"), format_args!("{e}")])),
        None => Err(lang::trf("net.client.ip_address_available", &[format_args!("{host}")])),
    }
}

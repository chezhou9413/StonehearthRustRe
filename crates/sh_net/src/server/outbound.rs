use std::io::{self, Write};
use std::net::TcpStream;
use std::sync::mpsc::{self, Sender, SyncSender, TrySendError};
use std::sync::{Arc, OnceLock};
use std::thread;

use sh_sim::PlayerId;
use crate::protocol::{ServerPacket, encode_packet, write_packet};

//首个出队的写线程负责压缩，其余连接复用字节。模拟线程不等待序列化或网络发送。
pub(super) struct Broadcast {
    packet: ServerPacket,
    frame: OnceLock<io::Result<Vec<u8>>>,
}

impl Broadcast {
    //同一批城镇更新在所有连接之间共享。
    pub(super) fn new(packet: ServerPacket) -> Arc<Self> {
        Arc::new(Self { packet, frame: OnceLock::new() })
    }

    //编码失败也只处理一次，所有依赖该批数据的连接都停止发送后续增量。
    fn write(&self, stream: &mut TcpStream) -> io::Result<()> {
        match self.frame.get_or_init(|| encode_packet(&self.packet)) {
            Ok(frame) => stream.write_all(frame),
            Err(err) => Err(io::Error::new(err.kind(), err.to_string())),
        }
    }
}

//每个连接只有一个出口，保证全量快照、姿态和增量的先后次序。
enum Outgoing {
    Single(ServerPacket),
    Shared(Arc<Broadcast>),
}

const OUTBOX_CAPACITY: usize = 64;

pub(super) struct Outbox(SyncSender<Outgoing>);

impl Outbox {
    // 写线程使用有界通道，防止慢速客机无限积压内存导致服务端 OOM
    pub(super) fn start(mut stream: TcpStream, assigned: Sender<PlayerId>) -> Self {
        let (tx, rx) = mpsc::sync_channel(OUTBOX_CAPACITY);
        thread::spawn(move || {
            while let Ok(msg) = rx.recv() {
                let result = match msg {
                    Outgoing::Single(packet) => {
                        let write = write_packet(&mut stream, &packet);
                        if write.is_ok() && let ServerPacket::Welcome { assigned_player_id, .. } = packet {
                            let _ = assigned.send(assigned_player_id);
                        }
                        write.map(|_| ())
                    }
                    Outgoing::Shared(payload) => payload.write(&mut stream),
                };
                if let Err(err) = result {
                    log::warn!("发送联机数据失败，{err}");
                    let _ = stream.shutdown(std::net::Shutdown::Both);
                    break;
                }
            }
        });
        Self(tx)
    }

    // 发送关键控制/快照包；通道满或断开时返回失败以切断异常慢连接
    pub(super) fn send(&self, packet: ServerPacket) -> Result<(), ()> {
        self.0.try_send(Outgoing::Single(packet)).map_err(|_| ())
    }

    // 发送可丢弃的高频姿态增量（满队列时丢弃本帧而非断连或爆内存）
    pub(super) fn send_delta(&self, packet: ServerPacket) -> Result<(), ()> {
        match self.0.try_send(Outgoing::Single(packet)) {
            Ok(()) | Err(TrySendError::Full(_)) => Ok(()),
            Err(TrySendError::Disconnected(_)) => Err(()),
        }
    }

    // 共用一次压缩后的经营增量
    pub(super) fn broadcast(&self, payload: &Arc<Broadcast>) -> Result<(), ()> {
        self.0.try_send(Outgoing::Shared(Arc::clone(payload))).map_err(|_| ())
    }
}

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
    //写线程限制待发包数量，避免慢速客机积压过多内存。
    pub(super) fn start(mut stream: TcpStream, assigned: Sender<PlayerId>) -> Self {
        let (tx, rx) = mpsc::sync_channel(OUTBOX_CAPACITY);
        thread::spawn(move || {
            while let Ok(msg) = rx.recv() {
                let result = match msg {
                    Outgoing::Single(packet) => {
                        //只有尚未写出帧头时才能另发错误包，半途断开的帧不能续写。
                        let frame = match encode_packet(&packet) {
                            Ok(frame) => frame,
                            Err(err) => {
                                let kind = if matches!(packet, ServerPacket::WorldSnapshot(_)) { "初始地图" } else { "联机数据" };
                                let reason = format!("房主无法生成{kind}，{err}");
                                log::warn!("{reason}");
                                if let Err(err) = write_packet(&mut stream, &ServerPacket::Kicked(reason)) {
                                    log::warn!("发送联机错误提示失败，{err}");
                                }
                                break;
                            }
                        };
                        let write = stream.write_all(&frame);
                        if write.is_ok() {
                            match packet {
                                ServerPacket::Welcome { assigned_player_id, .. } => {
                                    let _ = assigned.send(assigned_player_id);
                                }
                                ServerPacket::Kicked(_) => break,
                                _ => {}
                            }
                        }
                        write
                    }
                    Outgoing::Shared(payload) => payload.write(&mut stream),
                };
                if let Err(err) = result {
                    log::warn!("发送联机数据失败，{err}");
                    break;
                }
            }
            let _ = stream.shutdown(std::net::Shutdown::Both);
        });
        Self(tx)
    }

    //发送关键控制和快照包，房主日志保留每次拒绝入房的原因。
    pub(super) fn send(&self, packet: ServerPacket) -> Result<(), ()> {
        if let ServerPacket::Kicked(reason) = &packet {
            log::warn!("房主拒绝入房或断开联机，{reason}");
        }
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

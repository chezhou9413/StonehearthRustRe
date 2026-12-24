use sh_assets::i18n as lang;
use std::io::{self, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Sender, SyncSender};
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

//记录已排队的最新画面，写线程在压缩之前跳过过时的姿态。
pub(super) struct Outbox {
    tx: SyncSender<Outgoing>,
    latest_tick: Arc<AtomicU32>,
    snapshot_sent: Arc<AtomicBool>,
}

impl Outbox {
    //写线程限制待发包数量，避免慢速客机积压过多内存。
    pub(super) fn start(mut stream: TcpStream, assigned: Sender<PlayerId>) -> Self {
        let (tx, rx) = mpsc::sync_channel(OUTBOX_CAPACITY);
        let latest_tick = Arc::new(AtomicU32::new(0));
        let latest = latest_tick.clone();
        let snapshot_sent = Arc::new(AtomicBool::new(false));
        let sent = snapshot_sent.clone();
        thread::spawn(move || {
            while let Ok(msg) = rx.recv() {
                let result = match msg {
                    Outgoing::Single(packet) => {
                        let Some(packet) = packet.for_latest_tick(latest.load(Ordering::Relaxed)) else { continue };
                        //只有尚未写出帧头时才能另发错误包，半途断开的帧不能续写。
                        let frame = match encode_packet(&packet) {
                            Ok(frame) => frame,
                            Err(err) => {
                                let kind = if matches!(packet, ServerPacket::WorldSnapshot(_)) { lang::tr("net.server.initial_map") } else { lang::tr("net.server.online_data") };
                                let reason = lang::trf("net.server.owner_t_generate", &[format_args!("{kind}"), format_args!("{err}")]);
                                log::warn!("{reason}");
                                if let Err(err) = write_packet(&mut stream, &ServerPacket::Kicked(reason)) {
                                    log::warn!("{}", lang::trf("net.server.failed_send_online_error_alerts", &[format_args!("{err}")]));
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
                                ServerPacket::WorldSnapshot(_) => sent.store(true, Ordering::Release),
                                ServerPacket::Kicked(_) => break,
                                _ => {}
                            }
                        }
                        write
                    }
                    Outgoing::Shared(payload) => payload.write(&mut stream),
                };
                if let Err(err) = result {
                    log::warn!("{}", lang::trf("net.server.failed_send_online_data", &[format_args!("{err}")]));
                    break;
                }
            }
            let _ = stream.shutdown(std::net::Shutdown::Both);
        });
        Self { tx, latest_tick, snapshot_sent }
    }

    //快照全部写出后才开始计算首个画面的确认时间。
    pub(super) fn snapshot_sent(&self) -> bool {
        self.snapshot_sent.load(Ordering::Acquire)
    }

    //发送关键控制和快照包，房主日志保留每次拒绝入房的原因。
    pub(super) fn send(&self, packet: ServerPacket) -> Result<(), ()> {
        if let ServerPacket::Kicked(reason) = &packet {
            log::warn!("{}", lang::trf("net.server.owner_refuses_enter_offline", &[format_args!("{reason}")]));
        }
        if let ServerPacket::TickDelta(delta) = &packet {
            self.latest_tick.store(delta.server_tick, Ordering::Relaxed);
        }
        self.enqueue(Outgoing::Single(packet))
    }

    //共用一次压缩后的经营增量。
    pub(super) fn broadcast(&self, payload: &Arc<Broadcast>) -> Result<(), ()> {
        self.enqueue(Outgoing::Shared(Arc::clone(payload)))
    }

    //可靠更新已无法入队时终止同步，不能让客机带着缺失的地图变更继续运行。
    fn enqueue(&self, msg: Outgoing) -> Result<(), ()> {
        self.tx.try_send(msg).map_err(|error| log::warn!("{}", lang::trf("net.server.could_close_temporary_folder_s", &[format_args!("{error}")])))
    }
}

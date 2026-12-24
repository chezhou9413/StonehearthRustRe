use flate2::{Compression, read::DeflateDecoder, write::DeflateEncoder};
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};

const MAX_PACKET_BYTES: usize = 8 * 1024 * 1024;
const MAX_DECOMPRESSED_BYTES: usize = 16 * 1024 * 1024;
//房主下发的大消息按原文切开，最坏情况下压缩后的单段也能放进一帧。
const BLOCK_BYTES: usize = 4 * 1024 * 1024;
const MAX_MESSAGE_BYTES: usize = 256 * 1024 * 1024;
const MORE: u8 = 2;
const LAST: u8 = 3;

//长度错误和解压上限由宿主转成对应语言的诊断。
#[derive(Debug)]
pub enum FrameError {
    Io(io::Error),
    Oversize(usize),
    InvalidLength(usize),
    DecompressedLimit,
    InvalidSegment,
    MessageLimit,
}

impl From<io::Error> for FrameError {
    //保留连接中断、超时等具体错误。
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

//客户端请求和普通引擎消息只接受单帧，发送前也检查解压上限。
pub fn encode_packet<T: Serialize>(pkt: &T) -> Result<Vec<u8>, FrameError> {
    let raw = serde_json::to_vec(pkt).map_err(std::io::Error::other)?;
    if raw.len() > MAX_DECOMPRESSED_BYTES { return Err(FrameError::DecompressedLimit); }
    let mut frame = Vec::new();
    append_frame(&mut frame, &raw, u8::from(raw.len() > 256))?;
    Ok(frame)
}

//写线程一次提交完整消息，所有分段相邻，广播连接复用同一份压缩字节。
pub fn encode_message<T: Serialize>(pkt: &T) -> Result<(Vec<u8>, usize), FrameError> {
    let raw = serde_json::to_vec(pkt).map_err(io::Error::other)?;
    if raw.len() > MAX_MESSAGE_BYTES { return Err(FrameError::MessageLimit); }
    let mut frames = Vec::new();
    let mut blocks = raw.chunks(BLOCK_BYTES);
    while let Some(block) = blocks.next() {
        let flag = if raw.len() <= BLOCK_BYTES { u8::from(raw.len() > 256) }
            else if blocks.len() == 0 { LAST } else { MORE };
        append_frame(&mut frames, block, flag)?;
    }
    Ok((frames, raw.len()))
}

//每段单独压缩并写入长度，压缩字典和解压额度不跨帧。
fn append_frame(frames: &mut Vec<u8>, raw: &[u8], flag: u8) -> Result<(), FrameError> {
    let start = frames.len();
    frames.extend_from_slice(&[0, 0, 0, 0, flag]);
    if flag != 0 {
        let mut enc = DeflateEncoder::new(&mut *frames, Compression::fast());
        enc.write_all(raw)?;
        enc.finish()?;
    } else {
        frames.extend_from_slice(raw);
    }
    let len = frames.len() - start - 4;
    if len > MAX_PACKET_BYTES {
        return Err(FrameError::Oversize(len));
    }
    frames[start..start + 4].copy_from_slice(&(len as u32).to_le_bytes());
    Ok(())
}

//普通请求不能借分段扩大发给房主的数据量。
pub fn read_packet<T: for<'de> Deserialize<'de>>(stream: &mut impl Read) -> Result<T, FrameError> {
    read_json(stream, false)
}

//只在接收房主同步时启用分段，全部到齐后才交给上层应用。
pub fn read_message<T: for<'de> Deserialize<'de>>(stream: &mut impl Read) -> Result<T, FrameError> {
    read_json(stream, true)
}

//非尾段必须恰好填满一块，限制累计长度的同时也限制段数。
fn read_json<T: for<'de> Deserialize<'de>>(stream: &mut impl Read, segmented: bool) -> Result<T, FrameError> {
    let mut decoded = Vec::new();
    loop {
        let buf = read_frame(stream)?;
        let flag = buf[0];
        let start = decoded.len();
        let limit = match flag {
            0 if start == 0 => return serde_json::from_slice(&buf[1..]).map_err(|e| io::Error::other(e).into()),
            1 if start == 0 => MAX_DECOMPRESSED_BYTES,
            MORE if segmented && start + BLOCK_BYTES >= MAX_MESSAGE_BYTES => return Err(FrameError::MessageLimit),
            MORE if segmented => BLOCK_BYTES,
            LAST if segmented && start > 0 => BLOCK_BYTES,
            _ => return Err(FrameError::InvalidSegment),
        };
        let mut dec = DeflateDecoder::new(&buf[1..]);
        dec.by_ref().take(limit as u64).read_to_end(&mut decoded)?;
        if dec.read(&mut [0])? != 0 { return Err(FrameError::DecompressedLimit); }
        let n = decoded.len() - start;
        if n == 0 || (flag == MORE && n != BLOCK_BYTES) { return Err(FrameError::InvalidSegment); }
        if flag != MORE { break; }
    }
    Ok(serde_json::from_slice(&decoded).map_err(io::Error::other)?)
}

//检查长度后才按帧分配内存。
fn read_frame(stream: &mut impl Read) -> Result<Vec<u8>, FrameError> {
    let mut len_buf = [0u8; 4];
    stream.read_exact(&mut len_buf)?;
    let total_len = u32::from_le_bytes(len_buf) as usize;
    if total_len == 0 || total_len > MAX_PACKET_BYTES {
        return Err(FrameError::InvalidLength(total_len));
    }
    let mut buf = vec![0u8; total_len];
    stream.read_exact(&mut buf)?;
    Ok(buf)
}

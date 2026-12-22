use flate2::{Compression, read::DeflateDecoder, write::DeflateEncoder};
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};

const MAX_PACKET_BYTES: usize = 8 * 1024 * 1024;
const MAX_DECOMPRESSED_BYTES: u64 = 16 * 1024 * 1024;

//长度错误和解压上限由宿主转成对应语言的诊断。
#[derive(Debug)]
pub enum FrameError {
    Io(io::Error),
    Oversize(usize),
    InvalidLength(usize),
    DecompressedLimit,
}

impl From<io::Error> for FrameError {
    //保留连接中断、超时等具体错误。
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

//统一编码完整网络帧，同一份更新可由多条连接直接写出。
pub fn encode_packet<T: Serialize>(pkt: &T) -> Result<Vec<u8>, FrameError> {
    let raw = serde_json::to_vec(pkt).map_err(std::io::Error::other)?;
    let mut frame = vec![0; 5];
    if raw.len() > 256 {
        frame[4] = 1;
        let mut enc = DeflateEncoder::new(frame, Compression::fast());
        enc.write_all(&raw)?;
        frame = enc.finish()?;
    } else {
        frame.extend_from_slice(&raw);
    }
    let len = frame.len() - 4;
    if len > MAX_PACKET_BYTES {
        return Err(FrameError::Oversize(len));
    }
    frame[..4].copy_from_slice(&(len as u32).to_le_bytes());
    Ok(frame)
}

//读取长度前缀和压缩标记，限制解压后数据量。
pub fn read_packet<T: for<'de> Deserialize<'de>>(stream: &mut impl Read) -> Result<T, FrameError> {
    let mut len_buf = [0u8; 4];
    stream.read_exact(&mut len_buf)?;
    let total_len = u32::from_le_bytes(len_buf) as usize;
    if total_len == 0 || total_len > MAX_PACKET_BYTES {
        return Err(FrameError::InvalidLength(total_len));
    }
    let mut buf = vec![0u8; total_len];
    stream.read_exact(&mut buf)?;
    let flag = buf[0];
    let body = &buf[1..];
    let decoded = if flag == 1 {
        let mut dec = DeflateDecoder::new(body).take(MAX_DECOMPRESSED_BYTES + 1);
        let mut out = Vec::new();
        dec.read_to_end(&mut out)?;
        if out.len() as u64 > MAX_DECOMPRESSED_BYTES {
            return Err(FrameError::DecompressedLimit);
        }
        out
    } else {
        body.to_vec()
    };
    Ok(serde_json::from_slice(&decoded).map_err(io::Error::other)?)
}

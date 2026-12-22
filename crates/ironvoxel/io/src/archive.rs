use flate2::{Compression, Crc, read::DeflateDecoder, write::DeflateEncoder};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    fs,
    io::{BufWriter, Read, Write},
    path::Path,
};

const MAX_META_BYTES: usize = 256 * 1024;
const MAX_DECOMPRESSED_SAVE_BYTES: u64 = 256 * 1024 * 1024;

//压缩和读取共用 flate2 的 IEEE CRC32 实现。
fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = Crc::new();
    crc.update(bytes);
    crc.sum()
}

//不同游戏分别指定文件标识和格式版本。
pub struct Archive {
    pub magic: [u8; 4],
    pub version: u32,
}

//区分格式、校验及各读写步骤，宿主可按失败阶段显示诊断。
#[derive(Debug)]
pub enum ArchiveError {
    Magic,
    Version(u32),
    MetaLength,
    MetaLimit,
    Empty,
    Checksum(u32, u32),
    PayloadLimit,
    Open(String),
    ReadHeader(String),
    ReadMeta(String),
    ParseMeta(String),
    EncodeMeta(String),
    EncodeBody(String),
    FlushEncoder(String),
    Compress(String),
    Create(String),
    WriteMagic(String),
    WriteVersion(String),
    WriteLength(String),
    WriteChecksum(String),
    WriteMeta(String),
    WriteBody(String),
    Sync(String),
    Commit(String),
    ReadBody(String),
    Decompress(String),
    ParseBody(String),
}

impl Archive {
    //列表只读文件头，读档时从同一文件的当前位置继续读取压缩数据。
    pub fn read_header<M: DeserializeOwned>(&self, path: &Path) -> Result<(M, u32, fs::File), ArchiveError> {
        let mut file = fs::File::open(path).map_err(|e| ArchiveError::Open(e.to_string()))?;
        let mut hdr = [0u8; 16];
        file.read_exact(&mut hdr).map_err(|e| ArchiveError::ReadHeader(e.to_string()))?;
        if hdr[0..4] != self.magic {
            return Err(ArchiveError::Magic);
        }
        let ver = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
        if ver != self.version {
            return Err(ArchiveError::Version(ver));
        }
        let meta_len = u32::from_le_bytes([hdr[8], hdr[9], hdr[10], hdr[11]]) as usize;
        let payload_crc = u32::from_le_bytes([hdr[12], hdr[13], hdr[14], hdr[15]]);
        if meta_len == 0 || meta_len > MAX_META_BYTES {
            return Err(ArchiveError::MetaLength);
        }
        let mut meta_bytes = vec![0u8; meta_len];
        file.read_exact(&mut meta_bytes).map_err(|e| ArchiveError::ReadMeta(e.to_string()))?;
        let meta = serde_json::from_slice(&meta_bytes).map_err(|e| ArchiveError::ParseMeta(e.to_string()))?;
        Ok((meta, payload_crc, file))
    }

    //先在内存中完成压缩，临时文件刷盘后再替换正式存档。
    pub fn write_atomic(&self, path: &Path, meta: &impl Serialize, blob: &impl Serialize) -> Result<(), ArchiveError> {
        let meta_bytes = serde_json::to_vec(meta).map_err(|e| ArchiveError::EncodeMeta(e.to_string()))?;
        if meta_bytes.len() > MAX_META_BYTES {
            return Err(ArchiveError::MetaLimit);
        }
        let mut writer = BufWriter::new(DeflateEncoder::new(Vec::with_capacity(64 * 1024), Compression::fast()));
        serde_json::to_writer(&mut writer, blob).map_err(|e| ArchiveError::EncodeBody(e.to_string()))?;
        let enc = writer.into_inner().map_err(|e| ArchiveError::FlushEncoder(e.to_string()))?;
        let payload_compressed = enc.finish().map_err(|e| ArchiveError::Compress(e.to_string()))?;
        let payload_crc = crc32_ieee(&payload_compressed);

        let sav_tmp = path.with_added_extension("tmp");
        let mut file = fs::File::create(&sav_tmp).map_err(|e| ArchiveError::Create(e.to_string()))?;
        file.write_all(&self.magic).map_err(|e| ArchiveError::WriteMagic(e.to_string()))?;
        file.write_all(&self.version.to_le_bytes()).map_err(|e| ArchiveError::WriteVersion(e.to_string()))?;
        file.write_all(&(meta_bytes.len() as u32).to_le_bytes())
            .map_err(|e| ArchiveError::WriteLength(e.to_string()))?;
        file.write_all(&payload_crc.to_le_bytes()).map_err(|e| ArchiveError::WriteChecksum(e.to_string()))?;
        file.write_all(&meta_bytes).map_err(|e| ArchiveError::WriteMeta(e.to_string()))?;
        file.write_all(&payload_compressed).map_err(|e| ArchiveError::WriteBody(e.to_string()))?;
        file.sync_all().map_err(|e| ArchiveError::Sync(e.to_string()))?;
        drop(file);
        fs::rename(&sav_tmp, path).map_err(|e| ArchiveError::Commit(e.to_string()))?;
        Ok(())
    }

    //校验压缩载荷后限量解压，完整解析世界数据。
    pub fn read_payload<T: DeserializeOwned>(&self, mut file: fs::File, expected_crc: u32) -> Result<T, ArchiveError> {
        let mut payload = Vec::new();
        file.read_to_end(&mut payload).map_err(|e| ArchiveError::ReadBody(e.to_string()))?;
        drop(file);
        if payload.is_empty() {
            return Err(ArchiveError::Empty);
        }
        let actual_crc = crc32_ieee(&payload);
        if actual_crc != expected_crc {
            return Err(ArchiveError::Checksum(actual_crc, expected_crc));
        }
        let mut raw = Vec::new();
        DeflateDecoder::new(payload.as_slice())
            .take(MAX_DECOMPRESSED_SAVE_BYTES + 1)
            .read_to_end(&mut raw)
            .map_err(|e| ArchiveError::Decompress(e.to_string()))?;
        drop(payload);
        if raw.len() as u64 > MAX_DECOMPRESSED_SAVE_BYTES {
            return Err(ArchiveError::PayloadLimit);
        }
        let blob = serde_json::from_slice(&raw).map_err(|e| ArchiveError::ParseBody(e.to_string()))?;

        Ok(blob)
    }
}

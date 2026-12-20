use crate::i18n::{self as lang, ExpectText as _};
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::sync::{Arc, Mutex};

//同一个只读资源包共享文件句柄和顺序预读缓冲。
struct Source {
    reader: BufReader<File>,
    position: u64,
}

//每个压缩条目有独立的逻辑游标。只在读取压缩字节时持锁，解压、校验都留在调用线程。
#[derive(Clone)]
pub(super) struct ArchiveCursor {
    source: Arc<Mutex<Source>>,
    position: u64,
    length: u64,
}

impl ArchiveCursor {
    //挂载时固定包大小，读取目录和各条目使用同一个已打开文件。
    pub(super) fn new(file: File) -> io::Result<Self> {
        let length = file.metadata()?.len();
        let source = Source { reader: BufReader::new(file), position: 0 };
        Ok(Self { source: Arc::new(Mutex::new(source)), position: 0, length })
    }
}

impl Seek for ArchiveCursor {
    //只移动本次读取的游标，下一次实际读盘时再同步物理位置。
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        self.position = match from {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.position.checked_add_signed(n),
            SeekFrom::End(n) => self.length.checked_add_signed(n),
        }.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, lang::tr("assets.vfs.resource_package_reading_position_crossed")))?;
        Ok(self.position)
    }
}

impl Read for ArchiveCursor {
    //顺序读取直接沿用缓冲，其他条目读过文件后才重新定位。
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut source = self.source.lock().expect_text("assets.vfs.resource_pack_file_lock_abnormal");
        if source.position != self.position {
            source.reader.seek(SeekFrom::Start(self.position))?;
            source.position = self.position;
        }
        let read = source.reader.read(buf)?;
        self.position += read as u64;
        source.position = self.position;
        Ok(read)
    }
}

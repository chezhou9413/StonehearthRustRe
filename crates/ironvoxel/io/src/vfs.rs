mod cursor;

use cursor::ArchiveCursor;
use std::{borrow::Cow, collections::HashMap, fs::File, io::Read, path::Path};
use zip::ZipArchive;

//区分磁盘读写和资源包格式错误，路径由调用者附加。
#[derive(Debug)]
pub enum PackError {
    Io(std::io::Error),
    Zip(zip::result::ZipError),
}

//只保存资源索引与只读句柄，多个线程独立解压，无需展开到磁盘。
pub struct ZipPack {
    archive: ZipArchive<ArchiveCursor>,
    entries: HashMap<String, usize>,
}

impl ZipPack {
    //按虚拟路径建立索引，宿主按包的用途限制可见条目。
    pub fn open(path: &Path, namespace: &str, include: impl Fn(&str) -> bool) -> Result<Self, PackError> {
        let file = File::open(path).and_then(ArchiveCursor::new).map_err(PackError::Io)?;
        let archive = ZipArchive::new(file).map_err(PackError::Zip)?;
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
        let prefix = format!("{namespace}/");
        let named = format!("{stem}/");
        let mut entries = HashMap::with_capacity(archive.len());
        for (i, name) in archive.file_names().enumerate() {
            let name = name.map_err(PackError::Zip)?;
            let mut normalized = name.replace('\\', "/");
            normalized.make_ascii_lowercase();
            let rel =
                normalized.strip_prefix(&prefix).or_else(|| normalized.strip_prefix(&named)).unwrap_or(&normalized);
            if !rel.ends_with('/') && valid_relative_path(rel) && include(rel) {
                entries.insert(rel.to_owned(), i);
            }
        }
        Ok(Self { archive, entries })
    }

    //列出规范化的包内相对路径。
    pub fn files(&self) -> impl ExactSizeIterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }

    //资源索引忽略 ASCII 大小写。
    pub fn contains(&self, rel: &str) -> bool {
        self.entries.contains_key(lowercase(rel).as_ref())
    }

    //保留包内文件名原有的大小写，挂载时已检验过该条目。
    pub fn original_name(&self, rel: &str) -> Option<Cow<'_, str>> {
        let &index = self.entries.get(lowercase(rel).as_ref())?;
        Some(self.archive.name_for_index(index)?.expect("已挂载的文件名应有效"))
    }

    //索引共享同一份目录，克隆只复制逻辑游标。
    pub fn read(&self, rel: &str) -> Result<Option<Vec<u8>>, PackError> {
        let Some(&index) = self.entries.get(lowercase(rel).as_ref()) else { return Ok(None) };
        let mut zip = self.archive.clone();
        let mut file = zip.by_index(index).map_err(PackError::Zip)?;
        let mut bytes = Vec::with_capacity(file.size() as usize);
        file.read_to_end(&mut bytes).map_err(PackError::Io)?;
        Ok(Some(bytes))
    }
}

//正常的 UTF-8 直接复用读取缓冲区，非标准文本沿用替换字符。
pub fn decode_text(bytes: Vec<u8>) -> String {
    let mut text = String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
    let bom = text.len() - text.trim_start_matches('\u{feff}').len();
    if bom != 0 {
        text.drain(..bom);
    }
    text
}

//标准虚拟路径直接借用，只有 Windows 分隔符需要分配新字符串。
pub fn normalized_path(path: &str) -> Cow<'_, str> {
    let path = path.trim_start_matches('/');
    if path.contains('\\') { Cow::Owned(path.replace('\\', "/")) } else { Cow::Borrowed(path) }
}

//归档索引忽略 ASCII 大小写，常见小写路径直接查表。
pub fn lowercase(path: &str) -> Cow<'_, str> {
    if path.bytes().any(|b| b.is_ascii_uppercase()) {
        Cow::Owned(path.to_ascii_lowercase())
    } else {
        Cow::Borrowed(path)
    }
}

//目录和归档共用路径约束，禁止盘符、父目录和 Windows 数据流。
pub fn valid_relative_path(path: &str) -> bool {
    !path.is_empty() && !path.contains([':', '\0', '\\']) && !path.split('/').any(|s| s == ".." || s.is_empty())
}

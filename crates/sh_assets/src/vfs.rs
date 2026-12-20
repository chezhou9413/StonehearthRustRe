use crate::i18n::{self as lang, ExpectText as _};
use std::borrow::Cow;
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

mod archive;
use archive::ArchiveCursor;

use zip::ZipArchive;

use crate::error::{AssetError, Result};
use crate::mod_manager::DiscoveredMod;
use crate::paths::AssetPaths;

//原版挂载提供表现资源、词典、建筑蓝图和署名声明，玩法定义仍由核心模组提供。
fn external_asset(rel: &str) -> bool {
    match rel.rsplit_once('.').map(|(_, ext)| ext) {
        Some("html") => rel == "ui/shell/about/attributions.html",
        Some("json") => ["locales/", "data/saved_objects/", "data/rigs/", "data/effects/",
            "data/horde/", "data/materials/", "data/models/", "data/sounds/", "data/debug_shapes/",
            "renderers/"].iter().any(|prefix| rel.starts_with(prefix)),
        Some("qb" | "png" | "jpg" | "gif" | "svg" | "tga" | "dds" | "raw" | "obj" | "mtl"
            | "ogg" | "wav" | "ttf" | "woff" | "woff2" | "eot" | "fnt" | "cur" | "swatch"
            | "glsl" | "shader" | "state") => true,
        _ => false,
    }
}

//归档只保存文件索引和只读句柄，不向磁盘展开内容。
enum AssetSource {
    Smod {
        archive: ZipArchive<ArchiveCursor>,
        entries: HashMap<String, usize>,
    },
    Directory,
}

//实际挂载的单个包，供清单、语言和资源管理器共用。
pub struct MountedPack {
    pub namespace: String,
    pub source_path: PathBuf,
    pub is_core: bool,
    pub is_smod: bool,
    source: AssetSource,
    definitions: Option<(PathBuf, AssetSource)>,
}

impl AssetSource {
    //按虚拟路径建立索引，外部资源、核心定义和玩家模组使用各自的可见范围。
    fn archive(path: &Path, namespace: &str, include: fn(&str) -> bool) -> Result<Self> {
        let file = File::open(path).and_then(ArchiveCursor::new)
            .map_err(|source| AssetError::Io { path: path.to_owned(), source })?;
        let archive = ZipArchive::new(file).map_err(|source| AssetError::Zip { archive: path.to_owned(), source })?;
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
        let prefix = format!("{namespace}/");
        let named = format!("{stem}/");
        let mut entries = HashMap::with_capacity(archive.len());
        for (i, name) in archive.file_names().enumerate() {
            let name = name.map_err(|source| AssetError::Zip { archive: path.to_owned(), source })?;
            let mut normalized = name.replace('\\', "/");
            normalized.make_ascii_lowercase();
            let rel = normalized.strip_prefix(&prefix)
                .or_else(|| normalized.strip_prefix(&named)).unwrap_or(&normalized);
            if !rel.ends_with('/') && valid_relative_path(rel) && include(rel) {
                entries.insert(rel.to_owned(), i);
            }
        }
        log::info!("{}", lang::trf("assets.vfs.read_only_mounting_item", &[format_args!("{namespace}"),
                    format_args!("{}", entries.len()),
                    format_args!("{}", path.display())]));
        Ok(Self::Smod { archive, entries })
    }
}

impl MountedPack {
    //保留原命名空间与相对引用，两个归档的条目在建索引时分开。
    pub(crate) fn open(m: &DiscoveredMod) -> Result<Self> {
        let definitions = if let Some(path) = &m.definitions {
            let data = AssetSource::archive(path, &m.namespace, |rel| rel.ends_with(".json") && !external_asset(rel))?;
            Some((path.clone(), data))
        } else {
            None
        };
        let source = if m.is_smod {
            let include: fn(&str) -> bool = if definitions.is_some() { external_asset } else { |_| true };
            let source = AssetSource::archive(&m.source_path, &m.namespace, include)?;
            if definitions.is_none() && let AssetSource::Smod { entries, .. } = &source
                && !entries.contains_key("manifest.json") {
                return Err(AssetError::Mount(lang::trf("assets.vfs.missing_json", &[format_args!("{}", m.source_path.display())])));
            }
            source
        } else {
            AssetSource::Directory
        };
        Ok(Self {
            namespace: m.namespace.clone(), source_path: m.source_path.clone(),
            is_core: m.is_core, is_smod: m.is_smod, source, definitions,
        })
    }

    //查询与读取使用同一来源，缺失的核心定义直接报错。
    fn source_for(&self, rel: &str) -> (&Path, &AssetSource) {
        if let Some((path, data)) = &self.definitions && !external_asset(rel) {
            return (path, data);
        }
        (&self.source_path, &self.source)
    }

    //仅允许在当前包的根目录内按相对路径查询。
    pub fn read_rel_bytes(&self, rel: &str) -> Result<Vec<u8>> {
        let rel = normalized_path(rel);
        let missing = || AssetError::NotFound(format!("{}/{rel}", self.namespace));
        if !valid_relative_path(&rel) { return Err(missing()); }
        let key = lowercase(&rel);
        let (path, source) = self.source_for(&key);
        match source {
            AssetSource::Directory => {
                let path = path.join(rel.as_ref());
                std::fs::read(&path).map_err(|source| {
                    if source.kind() == std::io::ErrorKind::NotFound {
                        missing()
                    } else {
                        AssetError::Io { path, source }
                    }
                })
            }
            AssetSource::Smod { archive, entries } => {
                let &index = entries.get(key.as_ref()).ok_or_else(missing)?;
                //ZipArchive 的目录由 Arc 共享，克隆只复制游标。
                let mut zip = archive.clone();
                let mut file = zip.by_index(index).map_err(|source| AssetError::Zip {
                    archive: path.to_owned(), source,
                })?;
                let mut bytes = Vec::with_capacity(file.size() as usize);
                file.read_to_end(&mut bytes).map_err(|source| AssetError::Io {
                    path: path.to_owned(), source,
                })?;
                Ok(bytes)
            }
        }
    }

    //以文本形式读取当前包的清单或词典。
    pub fn read_rel_string(&self, rel: &str) -> Result<String> {
        self.read_rel_bytes(rel).map(decode_text)
    }

    //复用已经打开的归档，只列出 locales 目录中的词典，并保留语言代码的大小写。
    pub(crate) fn locale_files(&self) -> Vec<String> {
        let AssetSource::Smod { archive, entries } = &self.source else { return Vec::new() };
        let mut files: Vec<_> = entries.iter().filter_map(|(rel, &i)| {
            let name = rel.strip_prefix("locales/")?;
            if name.contains('/') || !name.ends_with(".json") || name == "supported_languages.json" {
                return None;
            }
            //挂载时已逐一校验文件名，索引和只读目录来自同一份归档。
            let full = archive.name_for_index(i)?.expect_text("assets.vfs.filename_mounted_dictionary_should_valid");
            Some(full.rsplit(['/', '\\']).next()?.to_owned())
        }).collect();
        files.sort();
        files
    }

    //统计当前命名空间内可见的资源与定义。
    pub fn archive_len(&self) -> Option<usize> {
        let AssetSource::Smod { entries, .. } = &self.source else { return None };
        let extra = match &self.definitions {
            Some((_, AssetSource::Smod { entries, .. })) => entries.len(),
            _ => 0,
        };
        Some(entries.len() + extra)
    }
}

//正常的 UTF-8 直接复用读取缓冲区，非标准文本沿用替换字符。
fn decode_text(bytes: Vec<u8>) -> String {
    let mut text = String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
    let bom = text.len() - text.trim_start_matches('\u{feff}').len();
    if bom != 0 { text.drain(..bom); }
    text
}

//标准虚拟路径直接借用，只有 Windows 分隔符需要分配新字符串。
fn normalized_path(path: &str) -> Cow<'_, str> {
    let path = path.trim_start_matches('/');
    if path.contains('\\') { Cow::Owned(path.replace('\\', "/")) } else { Cow::Borrowed(path) }
}

//归档索引忽略 ASCII 大小写，常见小写路径直接查表。
fn lowercase(path: &str) -> Cow<'_, str> {
    if path.bytes().any(|b| b.is_ascii_uppercase()) {
        Cow::Owned(path.to_ascii_lowercase())
    } else {
        Cow::Borrowed(path)
    }
}

//目录和归档共用路径约束，禁止盘符、父目录和 Windows 数据流。
fn valid_relative_path(path: &str) -> bool {
    !path.is_empty() && !path.contains([':', '\0']) && !path.split('/').any(|s| s == ".." || s.is_empty())
}

//启用顺序已按命名空间去重，跨包覆盖由清单解析。
pub struct ModVfs {
    packs: Vec<MountedPack>,
    index_by_ns: HashMap<String, usize>,
    external_core: bool,
}

impl ModVfs {
    //各包按配置顺序挂载。核心玩法与社区扩展使用相同的命名空间和文件寻址规则。
    pub(crate) fn open_ordered(paths: &AssetPaths, discovered: &[DiscoveredMod], active_order: &[String],
        base: MountedPack, progress: &mut crate::loading::Progress) -> Result<Self> {
        let mut vfs = Self {
            packs: Vec::with_capacity(active_order.len()),
            index_by_ns: HashMap::with_capacity(active_order.len()),
            external_core: paths.game_pack.is_some(),
        };
        let by_ns: HashMap<_, _> = discovered.iter().map(|m| (m.namespace.as_str(), m)).collect();
        let mut base = Some(base);
        for (i, ns) in active_order.iter().enumerate() {
            let m = by_ns.get(ns.as_str()).ok_or_else(|| AssetError::Mount(lang::trf("assets.vfs.enabled_mod_found", &[format_args!("{ns}")])))?;
            progress.stage(8 + (10 * i / active_order.len()) as u8, lang::trf("assets.vfs.mount", &[format_args!("{}", i + 1),
                format_args!("{}", active_order.len()),
                format_args!("{}", m.display_name),
                format_args!("{ns}")]));
            let pack = if ns == "stonehearth" { base.take().expect_text("assets.vfs.main_package_cannot_mounted_repeatedly") } else { MountedPack::open(m)? };
            vfs.index_by_ns.insert(ns.clone(), vfs.packs.len());
            vfs.packs.push(pack);
        }
        Ok(vfs)
    }

    //按实际加载顺序返回已挂载的包。
    pub fn mounted_packs(&self) -> &[MountedPack] {
        &self.packs
    }

    //跨包枚举可见资源，后缀和目录前缀只需规范化一次。
    pub fn list_files(&self, namespace: &str, dir_prefix: &str, ext: &str) -> Vec<String> {
        let ns = lowercase(namespace);
        let Some(&idx) = self.index_by_ns.get(ns.as_ref()) else { return Vec::new() };
        let pack = &self.packs[idx];
        let dir = dir_prefix.replace('\\', "/").trim_matches('/').to_ascii_lowercase();
        if !dir.is_empty() && !valid_relative_path(&dir) { return Vec::new(); }
        let prefix = if dir.is_empty() { String::new() } else { format!("{dir}/") };
        let suffix = if ext.is_empty() { String::new() } else { format!(".{}", ext.trim_start_matches('.').to_ascii_lowercase()) };
        let mut out = Vec::new();
        let mut add = |rel: &str| {
            if (rel == dir || rel.starts_with(&prefix)) && rel.ends_with(&suffix) {
                out.push(format!("{ns}/{rel}"));
            }
        };
        match &pack.source {
            AssetSource::Smod { entries, .. } => {
                for rel in entries.keys() { add(rel); }
            }
            AssetSource::Directory => {
                let root = &pack.source_path;
                collect_dir_files(root, &root.join(&dir), &mut |rel| {
                    if pack.definitions.is_none() || external_asset(rel) { add(rel); }
                });
            }
        }
        if let Some((_, AssetSource::Smod { entries, .. })) = &pack.definitions {
            for rel in entries.keys() { add(rel); }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    //旧路径中的派系前缀对应独立的命名空间，读取与存在性查询共用这一条规则。
    fn locate<'a>(&self, path: &'a str) -> Option<(&MountedPack, &'a str)> {
        let (mut ns, mut rel) = path.split_once('/')?;
        if self.external_core && ns == "stonehearth"
            && let Some((kingdom, file)) = rel.strip_prefix("data/kingdoms/").and_then(|s| s.split_once('/'))
            && matches!(kingdom, "rayyas_children" | "northern_alliance")
        {
            ns = kingdom;
            rel = file;
        }
        let &idx = self.index_by_ns.get(lowercase(ns).as_ref())?;
        Some((&self.packs[idx], rel))
    }

    //只查目录或归档索引，不为验证模型、图标和缩略图而解压文件。
    pub fn contains_file(&self, vfs_path: &str) -> bool {
        let path = normalized_path(vfs_path);
        let Some((pack, rel)) = self.locate(&path) else { return false };
        if !valid_relative_path(rel) { return false; }
        let key = lowercase(rel);
        let (root, source) = pack.source_for(&key);
        match source {
            AssetSource::Smod { entries, .. } => entries.contains_key(key.as_ref()),
            AssetSource::Directory => root.join(rel).is_file(),
        }
    }

    //直接读取目标包，保留文件缺失、归档损坏和读取错误的区别。
    pub fn read_bytes(&self, vfs_path: &str) -> Result<Vec<u8>> {
        let path = normalized_path(vfs_path);
        let (pack, rel) = self.locate(&path).ok_or_else(|| AssetError::NotFound(vfs_path.to_owned()))?;
        pack.read_rel_bytes(rel)
    }

    //读取 UTF-8 文本，剔除可选字节顺序标记。
    pub fn read_string(&self, vfs_path: &str) -> Result<String> {
        self.read_bytes(vfs_path).map(decode_text)
    }
}

//不递归跟随目录链接，避免枚举离开模组目录。
fn collect_dir_files(root: &Path, dir: &Path, add: &mut impl FnMut(&str)) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        let path = entry.path();
        if kind.is_dir() {
            collect_dir_files(root, &path, add);
        } else if kind.is_file() && let Ok(rel) = path.strip_prefix(root) {
            add(&rel.to_string_lossy().replace('\\', "/").to_ascii_lowercase());
        }
    }
}

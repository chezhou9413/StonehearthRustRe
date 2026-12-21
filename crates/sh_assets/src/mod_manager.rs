use crate::i18n as lang;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use zip::ZipArchive;

use crate::error::AssetError;
use crate::paths::AssetPaths;

//本体的职业、人口和战役会跨王国引用，临时停用玩家模组时也要保留这些定义。
pub const CORE_ORDER: [&str; 4] = ["stonehearth", "sh_core", "rayyas_children", "northern_alliance"];

//清单中的整数版本和文本版本在存档与联机校验中保留原值。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PackageVersion {
    Number(u32),
    Text(String),
}

impl std::fmt::Display for PackageVersion {
    //模组列表与版本差异提示共用清单中的版本号。
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Number(n) => n.fmt(f),
            Self::Text(s) => f.write_str(s),
        }
    }
}

//存档只记录实际挂载的模组和清单版本，路径及脚本留在本机。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModVersion {
    pub namespace: String,
    pub version: PackageVersion,
}

//持久化模组启停与加载顺序。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ModConfig {
    pub active_order: Vec<String>,
    pub disabled: Vec<String>,
    pub trusted_native: Vec<String>,
}

impl ModConfig {
    //客户端和独立服务端使用相同的项目配置。
    pub fn config_path(project_root: &Path) -> PathBuf {
        project_root.join("mods_config.json")
    }

    //只有首次启动没有配置。读取或解析失败时报告路径，避免意外启用已禁用的模组。
    pub fn load(project_root: &Path) -> crate::error::Result<Self> {
        let path = Self::config_path(project_root);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(source) => return Err(AssetError::Io { path, source }),
        };
        serde_json::from_str(&text).map_err(|source| AssetError::Json {
            uri: path.display().to_string(), source,
        })
    }

    //所有资源检查通过后才替换已经生效的配置。
    pub fn save(&self, project_root: &Path) -> Result<(), String> {
        let path = Self::config_path(project_root);
        let temp = path.with_extension("json.tmp");
        let json = serde_json::to_string_pretty(self).map_err(|e| lang::trf("assets.mod_manager.sequenced_mods_config_json_failed", &[format_args!("{e}")]))?;
        fs::write(&temp, json).map_err(|e| lang::trf("assets.mod_manager.writing_failed", &[format_args!("{}", temp.display()), format_args!("{e}")]))?;
        fs::rename(&temp, &path).map_err(|e| lang::trf("assets.mod_manager.submit_failed", &[format_args!("{}", path.display()), format_args!("{e}")]))
    }

    //按挂载顺序建立清单，跳过挂载阶段拒绝的损坏包。
    pub(crate) fn versions(&self, discovered: &[DiscoveredMod]) -> Vec<ModVersion> {
        let available: HashMap<_, _> = discovered.iter().filter(|m| m.parse_error.is_none())
            .map(|m| (m.namespace.as_str(), &m.version)).collect();
        self.active_order.iter().filter_map(|ns| {
            available.get(ns.as_str()).map(|&version| ModVersion { namespace: ns.clone(), version: version.clone() })
        }).collect()
    }
}

//磁盘上扫描到的模组信息，包含已启用和已禁用的模组。
#[derive(Debug, Clone)]
pub struct DiscoveredMod {
    pub namespace: String,
    pub display_name: String,
    pub author: String,
    pub description: String,
    pub version: PackageVersion,
    pub source_path: PathBuf,
    pub(crate) definitions: Option<PathBuf>,
    pub is_core: bool,
    pub is_official_base: bool,
    pub is_smod: bool,
    pub alias_count: usize,
    pub mixinto_count: usize,
    pub override_count: usize,
    pub native: Option<crate::native::NativeManifest>,
    pub source_patches: bool,
    pub dependencies: Vec<String>,
    pub load_after: Vec<String>,
    pub load_before: Vec<String>,
    pub incompatible_with: Vec<String>,
    pub override_targets: Vec<String>,
    pub parse_error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModIssueSeverity {
    Error,
    Warning,
}

#[derive(Debug, Clone)]
pub struct ModIssue {
    pub severity: ModIssueSeverity,
    pub mod_ns: String,
    pub message: String,
}

//启动校验和局内重载按相同顺序列出本轮阻止加载的全部问题。
pub fn check_mod_errors(issues: &[ModIssue]) -> Result<(), String> {
    let errors: Vec<_> = issues.iter().filter(|i| i.severity == ModIssueSeverity::Error)
        .map(|i| format!("[{}] {}", i.mod_ns, i.message)).collect();
    if errors.is_empty() { Ok(()) } else { Err(errors.join("\n")) }
}

#[derive(Debug, Deserialize)]
struct ScanManifest {
    native: Option<crate::native::NativeManifest>,
    info: Option<ScanManifestInfo>,
    #[serde(default)]
    aliases: HashMap<String, String>,
    #[serde(default)]
    mixintos: HashMap<String, Value>,
    #[serde(default)]
    overrides: HashMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct ScanManifestInfo {
    name: Option<String>,
    namespace: Option<String>,
    version: Option<PackageVersion>,
    author: Option<String>,
    description: Option<String>,
    #[serde(default)]
    is_base_mod: Option<bool>,
    #[serde(default)]
    dependencies: Vec<String>,
    #[serde(default)]
    load_after: Vec<String>,
    #[serde(default)]
    load_before: Vec<String>,
    #[serde(default)]
    incompatible_with: Vec<String>,
}

//资源包和核心玩法都走清单解析，扩展包可以独立启停。
pub fn discover_all_mods(paths: &AssetPaths) -> crate::error::Result<Vec<DiscoveredMod>> {
    discover_extensions(paths, discover_base(paths)?)
}

//命名空间沿用既有标识，清单和玩法只从核心模组加载。
fn discover_builtin(paths: &AssetPaths, namespace: &str, media: PathBuf) -> crate::error::Result<DiscoveredMod> {
    let path = paths.root.join("assets/core/definitions").join(format!("{namespace}.zip"));
    let mut pack = scan_smod_file(&path, true);
    if let Some(reason) = pack.parse_error {
        return Err(AssetError::Mount(lang::trf("assets.mod_manager.core_definition_package_cannot_load", &[format_args!("{}", path.display()), format_args!("{reason}")])));
    }
    if pack.namespace != namespace {
        return Err(AssetError::Mount(lang::trf("assets.mod_manager.namespace_should_read", &[format_args!("{}", path.display()), format_args!("{namespace}")])));
    }
    pack.definitions = Some(path);
    pack.is_smod = media.is_file();
    pack.source_path = media;
    Ok(pack)
}

//启动画面与后续加载共用同一个主包。
pub(crate) fn discover_base(paths: &AssetPaths) -> crate::error::Result<DiscoveredMod> {
    let media = paths.game_pack.clone().unwrap_or_else(|| paths.root.join("assets/base"));
    discover_builtin(paths, CORE_ORDER[0], media)
}

//读取本体与玩家扩展，按路径稳定排序。
pub(crate) fn discover_extensions(paths: &AssetPaths, core: DiscoveredMod) -> crate::error::Result<Vec<DiscoveredMod>> {
    let gameplay = scan_dir_mod(&paths.root.join("assets/core"), true);
    if let Some(reason) = &gameplay.parse_error {
        return Err(AssetError::Mount(format!("{}，{reason}", gameplay.source_path.display())));
    }
    if gameplay.namespace != CORE_ORDER[1] {
        return Err(AssetError::Mount(lang::trf("assets.mod_manager.must_declare_naming_space_sh", &[format_args!("{}", gameplay.source_path.display())])));
    }
    let mut seen_ns = HashSet::from(CORE_ORDER.map(str::to_owned));
    let mut out = vec![core, gameplay];
    for &ns in &CORE_ORDER[2..] {
        let media = match &paths.game_pack {
            Some(main) => {
                let path = main.with_file_name(format!("{ns}.smod"));
                if !path.is_file() {
                    return Err(AssetError::Mount(lang::trf("assets.mod_manager.lack_kingdom_resource_pack_check", &[format_args!("{}", path.display())])));
                }
                path
            }
            None => paths.root.join("assets/base/data/kingdoms").join(ns),
        };
        out.push(discover_builtin(paths, ns, media)?);
    }
    let dir = paths.root.join("mods");
    if dir.is_dir() {
        let io = |source| AssetError::Io { path: dir.clone(), source };
        let mut files = fs::read_dir(&dir).map_err(io)?.map(|entry| entry.map(|e| e.path()))
            .collect::<std::io::Result<Vec<_>>>().map_err(io)?;
        files.sort();
        for p in files {
            let m = if p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("smod")) {
                scan_smod_file(&p, false)
            } else if p.is_dir() && p.join("manifest.json").is_file() {
                scan_dir_mod(&p, false)
            } else {
                continue;
            };
            if seen_ns.insert(m.namespace.clone()) {
                out.push(m);
            } else {
                log::warn!("{}", lang::trf("assets.mod_manager.skip_repeated_naming_space_source", &[format_args!("{}", m.namespace), format_args!("{}", p.display())]));
            }
        }
    }

    Ok(out)
}

fn scan_dir_mod(dir: &Path, is_core: bool) -> DiscoveredMod {
    let fallback_ns = if is_core {
        "stonehearth".to_string()
    } else {
        dir.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown_mod")
            .to_ascii_lowercase()
    };
    let mpath = dir.join("manifest.json");
    match fs::read_to_string(&mpath) {
        Ok(raw) => parse_discovered_manifest(&raw, &fallback_ns, dir.to_path_buf(), is_core, false),
        Err(err) => broken_mod(fallback_ns, dir.to_path_buf(), is_core, false, lang::trf("assets.mod_manager.failed_read_climate_json", &[format_args!("{err}")])),
    }
}

//内置定义包和玩家归档都先按文件名定位清单，再读取清单中的命名空间。
fn scan_smod_file(path: &Path, is_core: bool) -> DiscoveredMod {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
    let ns = stem.as_str();
    let invalid = |err| broken_mod(ns.to_owned(), path.to_owned(), is_core, true, err);
    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) => return invalid(lang::trf("assets.mod_manager.failed_open_archive", &[format_args!("{e}")])),
    };
    let mut archive = match ZipArchive::new(file) {
        Ok(a) => a,
        Err(e) => return invalid(lang::trf("assets.mod_manager.parsing_archive_failed", &[format_args!("{e}")])),
    };
    let nested = format!("{ns}/manifest.json");
    let mut index = archive.index_for_name(&nested).or_else(|| archive.index_for_name("manifest.json"));
    if index.is_none() {
        for (i, entry) in archive.file_names().enumerate() {
            let entry = match entry {
                Ok(name) => name,
                Err(e) => return invalid(lang::trf("assets.mod_manager.could_read_filenames_compression_package", &[format_args!("{e}")])),
            };
            let rel = entry.replace('\\', "/");
            if rel.eq_ignore_ascii_case("manifest.json") || rel.eq_ignore_ascii_case(&nested) {
                index = Some(i);
                break;
            }
        }
    }
    let Some(idx) = index else {
        return invalid(lang::tr("assets.mod_manager.shortage_compressed_package").to_string());
    };
    let mut raw = String::new();
    match archive.by_index(idx) {
        Ok(mut f) => match f.read_to_string(&mut raw) {
            Ok(_) => parse_discovered_manifest(&raw, ns, path.to_path_buf(), is_core, true),
            Err(e) => invalid(lang::trf("assets.mod_manager.failed_read_compression_package", &[format_args!("{e}")])),
        },
        Err(e) => invalid(lang::trf("assets.mod_manager.failed_read_compression_package", &[format_args!("{e}")])),
    }
}

//从清单识别命名空间、依赖、内容覆盖和可执行的社区脚本。
fn parse_discovered_manifest(
    raw: &str,
    fallback_ns: &str,
    source_path: PathBuf,
    is_core: bool,
    is_smod: bool,
) -> DiscoveredMod {
    let trimmed = raw.trim_start_matches('\u{feff}');
    let manifest: ScanManifest = match serde_json::from_str(trimmed) {
        Ok(m) => m,
        Err(e) => {
            return broken_mod(
                fallback_ns.to_string(),
                source_path,
                is_core,
                is_smod,
                lang::trf("assets.mod_manager.syntax_error", &[format_args!("{e}")]),
            );
        }
    };
    let info = manifest.info.as_ref();
    let ns = info
        .and_then(|i| i.namespace.clone())
        .unwrap_or_else(|| fallback_ns.to_string())
        .to_ascii_lowercase();
    let display_name = info
        .and_then(|i| i.name.clone())
        .unwrap_or_else(|| ns.clone());
    let author = info
        .and_then(|i| i.author.clone())
        .unwrap_or_else(|| if is_core && is_smod { lang::tr("assets.mod_manager.unspecified").into() } else if is_core { "StonehearthRustRe".into() } else { lang::tr("assets.mod_manager.community_contributor").into() });
    let description = info.and_then(|i| i.description.clone()).unwrap_or_else(|| {
        if is_core && is_smod {
            lang::tr("assets.mod_manager.engine_read_only_operated_needs").into()
        } else if is_core {
            lang::tr("assets.mod_manager.project_fundamental_data_asset_packs").into()
        } else {
            lang::tr("assets.mod_manager.external_mod_package_support_aliases").into()
        }
    });
    let version = info.and_then(|i| i.version.clone()).unwrap_or(PackageVersion::Number(1));

    let is_official_vanilla = is_core
        || info.and_then(|i| i.is_base_mod).unwrap_or(false)
        || matches!(
            ns.as_str(),
            "stonehearth" | "radiant" | "rayyas_children" | "northern_alliance"
        );
    let override_targets = manifest.overrides.keys().cloned().collect();
    DiscoveredMod {
        namespace: ns,
        display_name,
        author,
        description,
        version,
        source_patches: !is_core && !is_smod && source_path.join("data/rust_patches.json").is_file(),
        source_path,
        is_core,
        is_official_base: is_official_vanilla,
        definitions: None,
        is_smod,
        alias_count: manifest.aliases.len(),
        mixinto_count: manifest.mixintos.len(),
        override_count: manifest.overrides.len(),
        native: manifest.native,
        dependencies: info.map(|i| i.dependencies.iter().map(|s| s.to_ascii_lowercase()).collect()).unwrap_or_default(),
        load_after: info.map(|i| i.load_after.iter().map(|s| s.to_ascii_lowercase()).collect()).unwrap_or_default(),
        load_before: info.map(|i| i.load_before.iter().map(|s| s.to_ascii_lowercase()).collect()).unwrap_or_default(),
        incompatible_with: info.map(|i| i.incompatible_with.iter().map(|s| s.to_ascii_lowercase()).collect()).unwrap_or_default(),
        override_targets,
        parse_error: None,
    }
}

fn broken_mod(ns: String, source_path: PathBuf, is_core: bool, is_smod: bool, err: String) -> DiscoveredMod {
    DiscoveredMod {
        display_name: ns.clone(),
        namespace: ns,
        author: lang::tr("assets.mod_manager.unknown").to_string(),
        description: err.clone(),
        version: PackageVersion::Number(0),
        source_path,
        is_core,
        is_official_base: is_core,
        definitions: None,
        is_smod,
        alias_count: 0,
        mixinto_count: 0,
        override_count: 0,
        native: None,
        source_patches: false,
        dependencies: Vec::new(),
        load_after: Vec::new(),
        load_before: Vec::new(),
        incompatible_with: Vec::new(),
        override_targets: Vec::new(),
        parse_error: Some(err),
    }
}

//核心包固定置顶。已有加载顺序时，新发现的包放入未启用列表，保留玩家确认的组合。
pub fn reconcile_config(discovered: &[DiscoveredMod], cfg: &ModConfig) -> ModConfig {
    let valid: HashSet<&str> = discovered.iter().map(|m| m.namespace.as_str()).collect();
    let mut active_order = CORE_ORDER.map(str::to_owned).to_vec();
    let mut disabled = Vec::new();
    let mut seen = active_order.iter().cloned().collect::<HashSet<_>>();

    for ns in &cfg.active_order {
        let low = ns.to_ascii_lowercase();
        if valid.contains(low.as_str()) && seen.insert(low.clone()) {
            active_order.push(low);
        }
    }
    for ns in &cfg.disabled {
        let low = ns.to_ascii_lowercase();
        if valid.contains(low.as_str()) && seen.insert(low.clone()) {
            disabled.push(low);
        }
    }
    for m in discovered {
        if seen.insert(m.namespace.clone()) {
            // 首次无配置时仅默认启用官方基础包，外部社区模组需由玩家显式开启
            if m.parse_error.is_some() || !cfg.active_order.is_empty() || !m.is_official_base || m.native.is_some() || m.source_patches {
                disabled.push(m.namespace.clone());
            } else {
                active_order.push(m.namespace.clone());
            }
        }
    }
    let trusted_native = cfg.trusted_native.iter().filter(|name| active_order.contains(name)).cloned().collect();
    ModConfig { active_order, disabled, trusted_native }
}

// 全面核验当前启用列表中的缺失依赖、加载顺序倒置、互斥冲突、文件覆盖竞争与解析错误
pub fn validate_load_order(discovered: &[DiscoveredMod], active_order: &[String]) -> Vec<ModIssue> {
    let by_ns: HashMap<&str, &DiscoveredMod> = discovered.iter().map(|m| (m.namespace.as_str(), m)).collect();
    let pos_by_ns: HashMap<&str, usize> = active_order
        .iter()
        .enumerate()
        .map(|(i, ns)| (ns.as_str(), i))
        .collect();

    let mut issues = Vec::new();
    let mut override_owner: HashMap<&str, &str> = HashMap::new();

    for (idx, ns) in active_order.iter().enumerate() {
        let Some(m) = by_ns.get(ns.as_str()) else { continue };
        if let Some(err) = &m.parse_error {
            issues.push(ModIssue {
                severity: ModIssueSeverity::Error,
                mod_ns: ns.clone(),
                message: lang::trf("assets.mod_manager.manifest_anomaly", &[format_args!("{}", m.display_name), format_args!("{err}")]),
            });
        }
        for dep in &m.dependencies {
            match pos_by_ns.get(dep.as_str()) {
                None => issues.push(ModIssue {
                    severity: ModIssueSeverity::Error,
                    mod_ns: ns.clone(),
                    message: lang::trf("assets.mod_manager.missing_pre_dependency_mod", &[format_args!("{}", m.display_name), format_args!("{dep}")]),
                }),
                Some(&dep_idx) if dep_idx > idx => issues.push(ModIssue {
                    severity: ModIssueSeverity::Warning,
                    mod_ns: ns.clone(),
                    message: lang::trf("assets.mod_manager.should_front_dependency_after_recommended", &[format_args!("{}", m.display_name), format_args!("{dep}")]),
                }),
                _ => {}
            }
        }
        for after in &m.load_after {
            if let Some(&after_idx) = pos_by_ns.get(after.as_str())
                && after_idx > idx
            {
                issues.push(ModIssue {
                    severity: ModIssueSeverity::Warning,
                    mod_ns: ns.clone(),
                    message: lang::trf("assets.mod_manager.recommendation_load_after", &[format_args!("{}", m.display_name), format_args!("{after}")]),
                });
            }
        }
        for before in &m.load_before {
            if let Some(&before_idx) = pos_by_ns.get(before.as_str())
                && before_idx < idx
            {
                issues.push(ModIssue {
                    severity: ModIssueSeverity::Warning,
                    mod_ns: ns.clone(),
                    message: lang::trf("assets.mod_manager.recommendation_load_before", &[format_args!("{}", m.display_name), format_args!("{before}")]),
                });
            }
        }
        for inc in &m.incompatible_with {
            if pos_by_ns.contains_key(inc.as_str()) {
                issues.push(ModIssue {
                    severity: ModIssueSeverity::Error,
                    mod_ns: ns.clone(),
                    message: lang::trf("assets.mod_manager.enabled_modules_declarations_against_each", &[format_args!("{}", m.display_name), format_args!("{inc}")]),
                });
            }
        }
        for target in &m.override_targets {
            if let Some(&prev_ns) = override_owner.get(target.as_str()) {
                issues.push(ModIssue {
                    severity: ModIssueSeverity::Warning,
                    mod_ns: ns.clone(),
                    message: lang::trf("assets.mod_manager.override_competition_overwrite_later_loaded", &[format_args!("{target}"), format_args!("{prev_ns}"), format_args!("{ns}"), format_args!("{ns}")]),
                });
            }
            override_owner.insert(target.as_str(), ns.as_str());
        }
    }
    issues
}

//先固定本体包的相对顺序，再按依赖和前后置声明排列玩家模组。
pub fn auto_sort_active_order(
    discovered: &[DiscoveredMod],
    active_order: &[String],
) -> (Vec<String>, Vec<String>) {
    let by_ns: HashMap<&str, &DiscoveredMod> = discovered.iter().map(|m| (m.namespace.as_str(), m)).collect();

    let active_set: HashSet<String> = active_order.iter().cloned().collect();
    let mut indeg: HashMap<String, usize> = active_order.iter().map(|s| (s.clone(), 0)).collect();
    let mut adj: HashMap<String, Vec<String>> = active_order.iter().map(|s| (s.clone(), Vec::new())).collect();

    let mut add_edge = |u: &str, v: &str| {
        if !active_set.contains(u) || !active_set.contains(v) {
            return;
        }
        let list = adj.entry(u.to_string()).or_default();
        if !list.iter().any(|x| x == v) {
            list.push(v.to_string());
            *indeg.entry(v.to_string()).or_insert(0) += 1;
        }
    };

    for pair in CORE_ORDER.windows(2) { add_edge(pair[0], pair[1]); }
    for ns in active_order {
        if CORE_ORDER.contains(&ns.as_str()) { continue; }
        add_edge(CORE_ORDER[CORE_ORDER.len() - 1], ns);
        if let Some(m) = by_ns.get(ns.as_str()) {
            for dep in &m.dependencies {
                add_edge(dep, ns);
            }
            for after in &m.load_after {
                add_edge(after, ns);
            }
            for before in &m.load_before {
                add_edge(ns, before);
            }
        }
    }

    //每次选择草稿中最靠前的可用节点，不挪动没有约束的同级模组。
    let mut sorted = Vec::with_capacity(active_order.len());
    while let Some(ns) = active_order.iter().find(|ns| indeg.get(*ns) == Some(&0)) {
        sorted.push(ns.clone());
        indeg.remove(ns);
        for next in &adj[ns] { *indeg.get_mut(next).unwrap() -= 1; }
    }
    if !indeg.is_empty() {
        let names = active_order.iter().filter(|s| indeg.contains_key(*s)).cloned().collect::<Vec<_>>().join(lang::tr("ui.common.list_separator"));
        return (active_order.to_vec(), vec![lang::trf("assets.mod_manager.mod_loading_sequences_circular_affected", &[format_args!("{names}")])]);
    }
    (sorted, Vec::new())
}

//示例清单与游戏里的生成按钮共用同一个目录名。
pub const SAMPLE_MOD: &str = "gunner";

//只复制发布所需的文件，SDK 的工程和开发工具留在原处。
fn copy_sample_files(source: &Path, dest: &Path) -> std::io::Result<()> {
    fs::create_dir(dest)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let target = dest.join(entry.file_name());
        if ty.is_dir() {
            copy_sample_files(&entry.path(), &target)?;
        } else if ty.is_file() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

//预先检查模板，最后写清单，已有的作者副本不会被覆盖。
pub fn create_sample_mod_scaffold(mods_dir: &Path) -> Result<PathBuf, String> {
    let template = mods_dir.parent().ok_or(lang::tr("assets.mod_manager.mod_catalogue_does_have_superior"))?.join("ModSDK").join(SAMPLE_MOD);
    let target = mods_dir.join(SAMPLE_MOD);
    for name in ["manifest.json", "bin/sh_gunner.dll", "data/native.json", "jobs/gunner.json",
        "locales/en.json", "locales/zh-CN.json"] {
        if !template.join(name).is_file() {
            return Err(lang::trf("assets.mod_manager.gunman_example_missing_files", &[format_args!("{}", template.join(name).display())]));
        }
    }
    fs::create_dir_all(mods_dir).map_err(|e| lang::trf("assets.mod_manager.failed_create_mod_directory", &[format_args!("{e}")]))?;
    fs::create_dir(&target).map_err(|e| lang::trf("assets.mod_manager.unable_new", &[format_args!("{}", target.display()), format_args!("{e}")]))?;
    for sub in ["data", "jobs", "entities", "effects", "icons", "locales"] {
        copy_sample_files(&template.join(sub), &target.join(sub))
            .map_err(|e| lang::trf("assets.mod_manager.copy_example_directory_failed", &[format_args!("{sub}"), format_args!("{e}")]))?;
    }
    fs::create_dir(target.join("bin")).map_err(|e| lang::trf("assets.mod_manager.failed_create_example_library_directory", &[format_args!("{e}")]))?;
    for name in ["bin/sh_gunner.dll", "README.md", "manifest.json"] {
        fs::copy(template.join(name), target.join(name)).map_err(|e| lang::trf("assets.mod_manager.copy_example_file_failed", &[format_args!("{name}"), format_args!("{e}")]))?;
    }
    Ok(target)
}

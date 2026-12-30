use crate::i18n as lang;
use std::path::{Component, Path, PathBuf};
use crate::{manifest::ModRegistry, mod_manager::ModConfig, vfs::ModVfs};
use super::{Binding, Hook, NativeMods, Point, Result, abi, invalid};

//可执行入口只允许目录包中的显式相对路径，拒绝跨目录链接与驱动器路径。
pub(crate) fn package_file(root: &Path, name: &str, ext: &str) -> Result<PathBuf> {
    let path = Path::new(name);
    if !path.components().all(|c| matches!(c, Component::Normal(_))) || name.contains(':')
        || !path.extension().is_some_and(|s| s.eq_ignore_ascii_case(ext)) {
        return Err(invalid(lang::trf("assets.native.invalid_mod_file_path", &[format_args!("{name}")])));
    }
    let resolve = |p: &Path| p.canonicalize().map_err(|e| invalid(lang::trf("assets.native.unable_locate", &[format_args!("{}", p.display()), format_args!("{e}")])));
    let full = resolve(&root.join(path))?;
    if !full.starts_with(resolve(root)?) || !full.is_file() {
        return Err(invalid(lang::trf("assets.native.mod_files_out_package_missing", &[format_args!("{name}")])));
    }
    Ok(full)
}

//只从 DLL 所在目录和系统目录解析它的依赖。
#[cfg(windows)]
fn open(path: &Path) -> Result<libloading::Library> {
    use libloading::os::windows::{Library, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32};
    let flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;
    unsafe { Library::load_with_flags(path, flags) }.map(Into::into)
        .map_err(|e| invalid(lang::trf("assets.native.cannot_load", &[format_args!("{}", path.display()), format_args!("{e}")])))
}

#[cfg(not(windows))]
fn open(path: &Path) -> Result<libloading::Library> {
    //调用前已校验信任配置、规范路径和文件类型。
    unsafe { libloading::Library::new(path) }
        .map_err(|e| invalid(lang::trf("assets.native.cannot_load", &[format_args!("{}", path.display()), format_args!("{e}")])))
}

//该摘要用于内容一致性校验，不用于判断模组是否可信。
pub(crate) fn stamp(mut hash: u64, bytes: &[u8]) -> u64 {
    for &byte in bytes { hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3); }
    hash
}

impl NativeMods {
    //先核对包、清单与排序，再执行加载期 Def 生成。素材包永不加载扩展。
    pub(crate) fn load(vfs: &ModVfs, registry: &mut ModRegistry, cfg: &ModConfig,
        progress: &mut crate::loading::Progress) -> Result<Self> {
        let mut out = Self { stamp: 0xcbf29ce484222325, ..Default::default() };
        out.groups.resize_with(Point::FixedStep as usize + 1, Vec::new);
        for summary in registry.summaries() {
            let Some(spec) = &summary.native else { continue };
            let ns = &summary.namespace;
            progress.stage(27, lang::trf("assets.native.validation_binding", &[format_args!("{ns}"), format_args!("{}", spec.library)]));
            if spec.min_api > abi::API_LEVEL {
                return Err(invalid(lang::trf("assets.native.request_mod_api_current_support", &[format_args!("{ns}"), format_args!("{}", spec.min_api), format_args!("{}", abi::API_LEVEL)])));
            }
            let pack = vfs.mounted_packs().iter().find(|p| p.namespace == *ns)
                .ok_or_else(|| invalid(lang::trf("assets.native.original_bag_unmounted", &[format_args!("{ns}")])))?;
            if pack.is_smod || (pack.is_core && ns != "sh_core") {
                return Err(invalid(lang::trf("assets.native.original_dll_must_provided_separate", &[format_args!("{ns}")])));
            }
            if !pack.is_core && !cfg.trusted_native.contains(ns) {
                return Err(invalid(lang::trf("assets.native.please_first_confirm_trust_original", &[format_args!("{ns}")])));
            }
            //清单沿用逻辑库名。不同平台只选择同一路径下对应扩展名的动态库。
            let mut library = PathBuf::from(&spec.library);
            if library.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("dll")) {
                library.set_extension(std::env::consts::DLL_EXTENSION);
            }
            let path = package_file(&pack.source_path, &library.to_string_lossy(), std::env::consts::DLL_EXTENSION)?;
            package_file(&pack.source_path, &spec.defs, "json")?;
            let bytes = std::fs::read(&path).map_err(|e| invalid(lang::trf("assets.native.unable_read_dll", &[format_args!("{ns}"), format_args!("{e}")])))?;
            let hash = stamp(0xcbf29ce484222325, &bytes);
            let file = format!("{ns}/{}", spec.defs);
            let defs: Vec<Binding> = registry.definition(vfs, &file)?;
            if defs.is_empty() { return Err(invalid(lang::trf("assets.native.s_bound_entrance", &[format_args!("{file}")]))); }
            let library = open(&path)?;
            let bind = unsafe { library.get::<abi::Bind>(b"sh_mod_bind_v1\0") }
                .map_err(|e| invalid(lang::trf("assets.native.missing_sh_mod_bind_v1", &[format_args!("{ns}"), format_args!("{e}")])))?;
            for def in defs {
                if !def.id.starts_with(&format!("{ns}:")) || def.id.len() == ns.len()+1
                    || def.method.is_empty() || (def.target == Point::Action && def.label.is_empty())
                    || (def.target == Point::Definition && def.subject.is_empty())
                    || (def.remote && def.target != Point::Action)
                    || (def.target == Point::Ui && (def.label.is_empty()
                        || !matches!(def.panel.as_str(), "window" | "scene" | "hud" | "panel" | "workshop" | "citizen" | "building" | "furniture" | "object" | "hostile" | "inline" | "event"))) {
                    return Err(invalid(lang::trf("assets.native.invalid_def_name_mandatory_parameter", &[format_args!("{file}"), format_args!("{}", def.id)])));
                }
                if def.visibility != super::Visibility::Auto && !def.switchable() {
                    return Err(invalid(format!("{file} 的 {} 只允许对独立窗、场景或关联窗口指定 visibility", def.id)));
                }
                if (def.target == Point::Work) != def.work.is_some()
                    || (def.target == Point::Work && def.label.trim().is_empty()) {
                    return Err(invalid(lang::trf("assets.native.work_used_only_work_entrance", &[format_args!("{}", def.id)])));
                }
                let handler = unsafe { bind(std::mem::size_of::<abi::Call>() as u32, def.method.as_str().into()) }
                    .ok_or_else(|| invalid(lang::trf("assets.native.unable_bind_please_check_abi", &[format_args!("{}", def.id), format_args!("{}", def.method)])))?;
                out.groups[def.target as usize].push(Hook { namespace: ns.clone(), def, handler });
            }
            out.libraries.push(library);
            out.packages.push((ns.clone(), spec.library.clone(), hash));
        }
        progress.stage(30, lang::tr("assets.native.arrange_pre_back_patches"));
        super::order::sort(&mut out.groups)?;
        //排序后建立本包局部名索引，面板刷新和工作指令都无需扫描全部定义。
        for (slot, hook) in out.groups[Point::Work as usize].iter().enumerate() {
            let key = &hook.def.id[hook.namespace.len() + 1..];
            out.work_slots.entry(hook.namespace.clone()).or_default().insert(key.to_owned(), slot);
        }
        //地图系统必须显式指向本包拥有的出发入口，不能接管其他模组的队伍。
        for (slot, hook) in out.groups[Point::MapTick as usize].iter().enumerate() {
            let action = &hook.def.subject;
            if !out.groups[Point::Action as usize].iter().any(|h| h.def.id == *action && h.namespace == hook.namespace) {
                return Err(invalid(lang::trf("assets.native.invalid_def_name_mandatory_parameter",
                    &[format_args!("{}", hook.def.id), format_args!("{action}")])));
            }
            out.map_slots.entry(action.clone()).or_default().push(slot);
        }
        let defs: Vec<_> = out.bindings().map(|h| &h.def).collect();
        let raw = serde_json::to_vec(&(&out.packages, defs)).map_err(|e| invalid(e.to_string()))?;
        out.stamp = stamp(out.stamp, &raw);
        for hook in out.hooks(Point::Definition) {
            progress.stage(32, lang::trf("assets.native.generate_definition", &[format_args!("{}", hook.def.id)]));
            let target = &hook.def.subject;
            let source = registry.load_merged_json(vfs, target)?.to_string();
            let mut host = DefinitionHost { registry, vfs, patch: String::new(), cache: None };
            let mut call = abi::Call::new(&source, 0.0);
            call.context = std::ptr::from_mut(&mut host).cast();
            call.read = Some(read_definition);
            call.service = Some(collect_patch);
            if hook.invoke(&mut call) != abi::CONTINUE {
                return Err(invalid(lang::trf("assets.native.failed_generate_definition", &[format_args!("{}", hook.def.id)])));
            }
            let patch = host.patch;
            if !patch.is_empty() {
                let value = serde_json::from_str(&patch).map_err(|e| invalid(lang::trf("assets.native.patch_invalid", &[format_args!("{}", hook.def.id), format_args!("{e}")])))?;
                registry.patch_definition(vfs, &format!("{}/manifest.json", hook.namespace), target, value)?;
            }
        }
        Ok(out)
    }
}

//加载期可读已合并的数据，写入仍限定为当前绑定指定的目标。
struct DefinitionHost<'a> {
    registry: &'a ModRegistry,
    vfs: &'a ModVfs,
    patch: String,
    cache: Option<(String, String)>,
}

//两次读取共用同一份 JSON，别名按字典序列出，避免依赖散列表的遍历顺序。
unsafe extern "C" fn read_definition(ctx: *mut std::ffi::c_void, key: abi::Text<'_>, dest: *mut u8, cap: usize) -> usize {
    let host = unsafe { &mut *ctx.cast::<DefinitionHost>() };
    let Some(key) = (unsafe { key.read() }) else { return 0 };
    if host.cache.as_ref().is_none_or(|(last, _)| last != key) {
        let value = if key == ":aliases" {
            let mut keys: Vec<_> = host.registry.aliases_iter().map(|(alias, _)| alias).collect();
            keys.sort_unstable();
            serde_json::Value::from(keys)
        } else {
            match host.registry.load_merged_json(host.vfs, key) {
                Ok(value) => value,
                Err(e) => {
                    log::error!("{}", lang::trf("assets.native.native_definition_reading_failed", &[format_args!("{key}"), format_args!("{e}")]));
                    return 0;
                }
            }
        };
        host.cache = Some((key.to_owned(), value.to_string()));
    }
    let s = &host.cache.as_ref().unwrap().1;
    if !dest.is_null() && cap >= s.len() { unsafe { std::ptr::copy_nonoverlapping(s.as_ptr(), dest, s.len()) }; }
    s.len()
}

//每个定义回调只允许提交一次 JSON 对象，宿主在回调成功后统一解析。
unsafe extern "C" fn collect_patch(ctx: *mut std::ffi::c_void, op: u32, text: abi::Text<'_>, _: abi::Text<'_>, _: i64) -> i64 {
    if ctx.is_null() || op != abi::PATCH_DEF { return abi::INVALID; }
    let patch = unsafe { &mut (*ctx.cast::<DefinitionHost>()).patch };
    let Some(text) = (unsafe { text.read() }) else { return abi::INVALID };
    if !patch.is_empty() || text.is_empty() { return abi::INVALID; }
    patch.push_str(text);
    1
}

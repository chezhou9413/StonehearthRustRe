use std::path::{Component, Path, PathBuf};
use crate::{manifest::ModRegistry, mod_manager::ModConfig, vfs::ModVfs};
use super::{Binding, Hook, NativeMods, Point, Result, abi, invalid};

//可执行入口只允许目录包中的显式相对路径，拒绝跨目录链接与驱动器路径。
pub(crate) fn package_file(root: &Path, name: &str, ext: &str) -> Result<PathBuf> {
    let path = Path::new(name);
    if !path.components().all(|c| matches!(c, Component::Normal(_))) || name.contains(':')
        || !path.extension().is_some_and(|s| s.eq_ignore_ascii_case(ext)) {
        return Err(invalid(format!("无效的模组文件路径 {name}")));
    }
    let resolve = |p: &Path| p.canonicalize().map_err(|e| invalid(format!("无法定位 {}，{e}", p.display())));
    let full = resolve(&root.join(path))?;
    if !full.starts_with(resolve(root)?) || !full.is_file() {
        return Err(invalid(format!("模组文件越出本包或缺失 {name}")));
    }
    Ok(full)
}

//只从 DLL 所在目录和系统目录解析它的依赖。
#[cfg(windows)]
fn open(path: &Path) -> Result<libloading::Library> {
    use libloading::os::windows::{Library, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32};
    let flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;
    unsafe { Library::load_with_flags(path, flags) }.map(Into::into)
        .map_err(|e| invalid(format!("无法加载 {}，{e}", path.display())))
}

#[cfg(not(windows))]
fn open(path: &Path) -> Result<libloading::Library> {
    Err(invalid(format!("当前原生包需要 Windows x64，{}", path.display())))
}

//该摘要用于内容一致性校验，不用于判断模组是否可信。
pub(crate) fn stamp(mut hash: u64, bytes: &[u8]) -> u64 {
    for &byte in bytes { hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3); }
    hash
}

impl NativeMods {
    //先核对包、清单与排序，再执行加载期 Def 生成。原版素材包永不加载扩展。
    pub(crate) fn load(vfs: &ModVfs, registry: &mut ModRegistry, cfg: &ModConfig,
        progress: &mut crate::loading::Progress) -> Result<Self> {
        let mut out = Self { stamp: 0xcbf29ce484222325, ..Default::default() };
        out.groups.resize_with(Point::Ui as usize + 1, Vec::new);
        for summary in registry.summaries() {
            let Some(spec) = &summary.native else { continue };
            let ns = &summary.namespace;
            progress.stage(27, format!("校验与绑定 · {ns} / {}", spec.library));
            if spec.min_api > abi::API_LEVEL {
                return Err(invalid(format!("{ns} 要求模组 API {}，当前支持 {}", spec.min_api, abi::API_LEVEL)));
            }
            let pack = vfs.mounted_packs().iter().find(|p| p.namespace == *ns)
                .ok_or_else(|| invalid(format!("原生包 {ns} 未挂载")))?;
            if pack.is_smod || (pack.is_core && ns != "sh_core") {
                return Err(invalid(format!("{ns} 必须在单独的模组文件夹中提供原生 DLL")));
            }
            if !pack.is_core && !cfg.trusted_native.contains(ns) {
                return Err(invalid(format!("请先在 {ns} 模组详情中确认信任原生 DLL")));
            }
            let path = package_file(&pack.source_path, &spec.library, "dll")?;
            package_file(&pack.source_path, &spec.defs, "json")?;
            let bytes = std::fs::read(&path).map_err(|e| invalid(format!("无法读取 {ns} 的 DLL，{e}")))?;
            let hash = stamp(0xcbf29ce484222325, &bytes);
            let file = format!("{ns}/{}", spec.defs);
            let defs: Vec<Binding> = registry.definition(vfs, &file)?;
            if defs.is_empty() { return Err(invalid(format!("{file} 没有绑定入口"))); }
            let library = open(&path)?;
            let bind = unsafe { library.get::<abi::Bind>(b"sh_mod_bind_v1\0") }
                .map_err(|e| invalid(format!("{ns} 缺少 sh_mod_bind_v1，{e}")))?;
            for def in defs {
                if !def.id.starts_with(&format!("{ns}:")) || def.id.len() == ns.len()+1
                    || def.method.is_empty() || (def.target == Point::Action && def.label.is_empty())
                    || (def.target == Point::Definition && def.subject.is_empty())
                    || (def.remote && def.target != Point::Action)
                    || (def.target == Point::Ui && (def.label.is_empty()
                        || !matches!(def.panel.as_str(), "window" | "hud" | "panel" | "workshop" | "citizen" | "building" | "furniture" | "object" | "hostile"))) {
                    return Err(invalid(format!("{file} 中的 Def 名称或必填参数无效，{}", def.id)));
                }
                if (def.target == Point::Work) != def.work.is_some()
                    || (def.target == Point::Work && def.label.trim().is_empty()) {
                    return Err(invalid(format!("{} 的 work 仅用于工作入口，必须指定名称和正数工时", def.id)));
                }
                let handler = unsafe { bind(std::mem::size_of::<abi::Call>() as u32, def.method.as_str().into()) }
                    .ok_or_else(|| invalid(format!("{} 无法绑定 {}，请检查 DLL 的 ABI 和方法名", def.id, def.method)))?;
                out.groups[def.target as usize].push(Hook { namespace: ns.clone(), def, handler });
            }
            out.libraries.push(library);
            out.packages.push((ns.clone(), spec.library.clone(), hash));
        }
        progress.stage(30, "排列前置与后置补丁");
        super::order::sort(&mut out.groups)?;
        //排序后建立本包局部名索引，面板刷新和工作指令都无需扫描全部定义。
        for (slot, hook) in out.groups[Point::Work as usize].iter().enumerate() {
            let key = &hook.def.id[hook.namespace.len() + 1..];
            out.work_slots.entry(hook.namespace.clone()).or_default().insert(key.to_owned(), slot);
        }
        let defs: Vec<_> = out.bindings().map(|h| &h.def).collect();
        let raw = serde_json::to_vec(&(&out.packages, defs)).map_err(|e| invalid(e.to_string()))?;
        out.stamp = stamp(out.stamp, &raw);
        for hook in out.hooks(Point::Definition) {
            progress.stage(32, format!("生成定义 · {}", hook.def.id));
            let target = &hook.def.subject;
            let source = registry.load_merged_json(vfs, target)?.to_string();
            let mut host = DefinitionHost { registry, vfs, patch: String::new(), cache: None };
            let mut call = abi::Call::new(&source, 0.0);
            call.context = std::ptr::from_mut(&mut host).cast();
            call.read = Some(read_definition);
            call.service = Some(collect_patch);
            if hook.invoke(&mut call) != abi::CONTINUE {
                return Err(invalid(format!("{} 生成定义失败", hook.def.id)));
            }
            let patch = host.patch;
            if !patch.is_empty() {
                let value = serde_json::from_str(&patch).map_err(|e| invalid(format!("{} 补丁无效，{e}", hook.def.id)))?;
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
                    log::error!("原生定义读取失败 {key}，{e}");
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

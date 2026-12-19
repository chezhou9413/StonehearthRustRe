use std::{collections::BTreeMap, env, fs, path::{Path, PathBuf}, process::Command};
use sh_assets::{AssetPaths, mod_manager::{self, ModConfig, ModIssueSeverity}, native::source::{self, Patch, Phase}};
mod rewrite;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

//只复制普通目录和文件，不跟随作者目录中的链接。
fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    let kind = from.symlink_metadata()?.file_type();
    if kind.is_dir() {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy_tree(&entry.path(), &to.join(entry.file_name()))?;
        }
    } else if kind.is_file() {
        fs::copy(from, to)?;
    } else {
        return Err(format!("拒绝复制链接或特殊文件 {}", from.display()).into());
    }
    Ok(())
}

//按实际文件路径分组，避免 Windows 文件名大小写差异绕过同目标冲突检查。
fn patch_files(src: &Path, patches: Vec<Patch>) -> Result<()> {
    let root = src.join("crates").canonicalize()?;
    let mut groups: BTreeMap<PathBuf, BTreeMap<String, Vec<Patch>>> = BTreeMap::new();
    for p in patches {
        let path = src.join(&p.file).canonicalize().map_err(|e| format!("{} 找不到 {}，{e}", p.id, p.file))?;
        if !path.starts_with(&root) { return Err(format!("{} 越出源码目录", p.id).into()); }
        syn::parse_str::<syn::Block>(&p.body).map_err(|e| format!("{} 必须是一个 Rust 代码块，{e}", p.id))?;
        groups.entry(path).or_default().entry(p.function.clone()).or_default().push(p);
    }
    for (path, targets) in groups {
        println!("{}", path.display());
        let next = rewrite::apply(&fs::read_to_string(&path)?, targets)?;
        fs::write(path, next)?;
    }
    Ok(())
}

//只读游戏配置，在全新目录内生成源码和可分发给同一联机组的客户端及服务端。
fn build() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() != 2 { return Err("用法  sh_patch.exe <游戏目录> <尚不存在的输出目录>".into()); }
    let root = PathBuf::from(&args[0]).canonicalize()?;
    let paths = AssetPaths::resolve(root.clone(), None)?;
    let pack = paths.game_pack.as_ref().ok_or("定制构建需要在 asset_paths.json 中指定原版资源包")?;
    let all = mod_manager::discover_all_mods(&paths)?;
    let mut config = mod_manager::reconcile_config(&all, &ModConfig::load(&root)?);
    let (order, issues) = mod_manager::auto_sort_active_order(&all, &config.active_order);
    if !issues.is_empty() { return Err(issues.join("，").into()); }
    config.active_order = order;
    for issue in mod_manager::validate_load_order(&all, &config.active_order) {
        if issue.severity == ModIssueSeverity::Error { return Err(issue.message.into()); }
        eprintln!("{}", issue.message);
    }
    let (patches, stamp) = source::collect(&all, &config)?;
    if patches.is_empty() { return Err("没有启用带 data/rust_patches.json 的模组".into()); }
    let template = if root.join("Cargo.toml").is_file() { root.clone() } else { root.join("ModSDK/source") };
    if !template.join("Cargo.lock").is_file() { return Err("游戏目录缺少完整的 SDK 源码".into()); }
    let dest = env::current_dir()?.join(&args[1]);
    let parent = dest.parent().ok_or("输出目录无效")?.canonicalize()?;
    if parent.starts_with(&root) { return Err("请把输出目录放到游戏目录外".into()); }
    let dest = parent.join(dest.file_name().ok_or("缺少输出目录名")?);
    fs::create_dir(&dest).map_err(|e| format!("无法新建 {}，{e}", dest.display()))?;
    let src = dest.join("source");
    fs::create_dir(&src)?;
    for name in ["Cargo.toml", "Cargo.lock", "crates", "LICENSE", "LICENSE.zh-CN.txt"] {
        copy_tree(&template.join(name), &src.join(name))?;
    }
    println!("模组顺序  {}\n补丁校验  {stamp}", config.active_order.join(" → "));
    patch_files(&src, patches)?;
    let cache = dest.join("cache");
    let status = Command::new("cargo").current_dir(&src)
        .env("CARGO_TARGET_DIR", &cache).env("SH_SOURCE_STAMP", &stamp)
        .args(["build", "--locked", "--release", "-p", "sh_client", "-p", "sh_server", "-p", "sh_core"])
        .status().map_err(|e| format!("启动 Cargo 失败，请检查 Rust 工具链，{e}"))?;
    if !status.success() { return Err(format!("编译失败，源码保留在 {}", src.display()).into()); }

    let game = dest.join("game");
    fs::create_dir_all(game.join("mods"))?;
    fs::create_dir_all(game.join("assets/base"))?;
    for name in ["assets/core", "assets/base/locales", "LICENSE", "LICENSE.zh-CN.txt"] {
        copy_tree(&root.join(name), &game.join(name))?;
    }
    for m in &all {
        if m.source_path.parent() == Some(root.join("mods").as_path()) && config.active_order.contains(&m.namespace) {
            copy_tree(&m.source_path, &game.join("mods").join(m.source_path.file_name().unwrap()))?;
        }
    }
    for (name, target) in [("sh_client.exe", "StonehearthRustRe.exe"), ("sh_server.exe", "sh_server.exe"),
                           ("sh_core.dll", "assets/core/bin/sh_core.dll")] {
        fs::copy(cache.join("release").join(name), game.join(target))?;
    }
    let assets = serde_json::json!({"game_assets": pack});
    fs::write(game.join("asset_paths.json"), serde_json::to_vec_pretty(&assets)?)?;
    config.save(&game)?;
    println!("定制版本已生成到 {}", game.display());
    Ok(())
}

//命令行失败时给出具体的目标和原因，保留构建目录便于定位。
fn main() {
    if let Err(e) = build() {
        eprintln!("构建失败，{e}");
        std::process::exit(1);
    }
}

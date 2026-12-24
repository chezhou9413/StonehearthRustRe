use sh_assets::i18n as lang;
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
            //独立工作区的编译目录不属于源码或可分发的模组。
            if entry.file_name() == "target" && from.join("Cargo.toml").is_file() { continue; }
            copy_tree(&entry.path(), &to.join(entry.file_name()))?;
        }
    } else if kind.is_file() {
        fs::copy(from, to)?;
    } else {
        return Err(lang::trf("patch.main.deny_copying_links_special_files", &[format_args!("{}", from.display())]).into());
    }
    Ok(())
}

//补丁工作副本只引用游戏旁的私有引擎，跳过旧安装包留下的引擎目录。
fn copy_workspace(template: &Path, src: &Path, engine: &Path) -> Result<()> {
    let manifest = fs::read_to_string(template.join("Cargo.toml"))?;
    let path = serde_json::to_string(engine)?;
    fs::write(src.join("Cargo.toml"), manifest.replace("\"../IronVoxel", path.trim_end_matches('"')))?;
    for name in ["Cargo.lock", "ModSDK/sh_mod_api/src", "LICENSE", "LICENSE.zh-CN.txt"] {
        copy_tree(&template.join(name), &src.join(name))?;
    }
    for entry in fs::read_dir(template.join("crates"))? {
        let entry = entry?;
        if entry.file_name().eq_ignore_ascii_case("ironvoxel") { continue; }
        copy_tree(&entry.path(), &src.join("crates").join(entry.file_name()))?;
    }
    Ok(())
}

//按实际文件路径分组，避免 Windows 文件名大小写差异绕过同目标冲突检查。
fn patch_files(src: &Path, patches: Vec<Patch>) -> Result<()> {
    let root = src.join("crates").canonicalize()?;
    let mut groups: BTreeMap<PathBuf, BTreeMap<String, Vec<Patch>>> = BTreeMap::new();
    for p in patches {
        let path = src.join(&p.file).canonicalize().map_err(|e| lang::trf("patch.main.found", &[format_args!("{}", p.id), format_args!("{}", p.file), format_args!("{e}")]))?;
        if !path.starts_with(&root) { return Err(lang::trf("patch.main.expire_source_directory", &[format_args!("{}", p.id)]).into()); }
        rewrite::validate_body(&p)?;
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
    let root = match args.first() {
        Some(path) => PathBuf::from(path).canonicalize()?,
        None => env::current_exe()?.parent().unwrap().join("../.."),
    };
    let settings = root.join("settings.json");
    let preferences: serde_json::Value = if settings.try_exists()? {
        serde_json::from_reader(fs::File::open(settings)?)?
    } else {
        serde_json::Value::Null
    };
    lang::bootstrap(&root, preferences["language"].as_str().unwrap_or("zh-CN"));
    if args.len() != 2 { return Err(lang::tr("patch.main.usage_sh_patch_exe_game").into()); }
    let paths = AssetPaths::resolve(root.clone(), None)?;
    let pack = paths.game_pack.as_ref().ok_or(lang::tr("patch.main.custom_build_requires_specifying_original"))?;
    let all = mod_manager::discover_all_mods(&paths)?;
    let mut config = mod_manager::reconcile_config(&all, &ModConfig::load(&root)?);
    let (order, issues) = mod_manager::auto_sort_active_order(&all, &config.active_order);
    if !issues.is_empty() { return Err(issues.join(lang::tr("ui.common.clause_separator")).into()); }
    config.active_order = order;
    for issue in mod_manager::validate_load_order(&all, &config.active_order) {
        if issue.severity == ModIssueSeverity::Error { return Err(issue.message.into()); }
        eprintln!("{}", issue.message);
    }
    let (patches, stamp) = source::collect(&all, &config)?;
    if patches.is_empty() { return Err(lang::tr("patch.main.mod_data_rust_patches_json").into()); }
    let template = if root.join("Cargo.toml").is_file() { root.clone() } else { root.join("ModSDK/source") };
    if !template.join("Cargo.lock").is_file() { return Err(lang::tr("patch.main.game_directory_lacks_full_sdk").into()); }
    let engine = root.with_file_name("IronVoxel");
    if !engine.join("Cargo.toml").is_file() {
        return Err(lang::trf("patch.main.missing_engine", &[format_args!("{}", engine.display())]).into());
    }
    let dest = env::current_dir()?.join(&args[1]);
    let parent = dest.parent().ok_or(lang::tr("patch.main.output_directory_invalid"))?.canonicalize()?;
    if parent.starts_with(&root) { return Err(lang::tr("patch.main.please_place_output_directory_outside").into()); }
    let dest = parent.join(dest.file_name().ok_or(lang::tr("patch.main.missing_output_directory_name"))?);
    fs::create_dir(&dest).map_err(|e| lang::trf("patch.main.unable_new", &[format_args!("{}", dest.display()), format_args!("{e}")]))?;
    let src = dest.join("source");
    fs::create_dir(&src)?;
    copy_workspace(&template, &src, &engine)?;
    println!("{}", lang::trf("patch.main.model_order_patch_verification", &[format_args!("{}", config.active_order.join(" → ")), format_args!("{stamp}")]));
    patch_files(&src, patches)?;
    let cache = dest.join("cache");
    let status = Command::new("cargo").current_dir(&src)
        .env("CARGO_TARGET_DIR", &cache).env("SH_SOURCE_STAMP", &stamp)
        .args(["build", "--locked", "--release", "-p", "sh_client", "-p", "sh_server", "-p", "sh_core"])
        .status().map_err(|e| lang::trf("patch.main.starting_cargo_failed_check_rust", &[format_args!("{e}")]))?;
    if !status.success() { return Err(lang::trf("patch.main.compiled_failed_source_left", &[format_args!("{}", src.display())]).into()); }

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
    println!("{}", lang::trf("patch.main.custom_version_generated", &[format_args!("{}", game.display())]));
    Ok(())
}

//命令行失败时给出具体的目标和原因，保留构建目录便于定位。
fn main() {
    if let Err(e) = build() {
        eprintln!("{}", lang::trf("patch.main.build_failed", &[format_args!("{e}")]));
        std::process::exit(1);
    }
}

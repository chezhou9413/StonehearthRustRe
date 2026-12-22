use crate::vfs::valid_relative_path;
use serde::Deserialize;
use std::{collections::BTreeMap, fs, path::{Path, PathBuf}, process::Command};

mod export;
mod template;

//游戏的构建入口、可编辑目录和随包分发的资源明确分开。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format: u32,
    pub name: String,
    pub title: String,
    pub version: String,
    pub engine: String,
    pub client: String,
    pub server: Option<String>,
    pub scene: Option<String>,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub libraries: BTreeMap<String, String>,
    pub assets: Vec<String>,
    pub sources: Vec<String>,
    pub mods: Option<String>,
}

//工程只使用描述文件所在目录，工作目录变化不会改变资源来源。
pub struct Game {
    pub root: PathBuf,
    pub file: PathBuf,
    pub manifest: Manifest,
}

//面板和命令行使用同一个构建流程。
#[derive(Clone, Copy, Debug)]
pub enum Action { Check, Build, Export }

pub const TARGETS: &[&str] = &[
    "x86_64-pc-windows-msvc", "x86_64-pc-windows-gnullvm", "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu", "aarch64-apple-darwin", "x86_64-apple-darwin",
];

//只允许单个文件名片段，不允许通过二进制名覆盖其他目录。
fn name(s: &str) -> bool {
    !s.is_empty() && !s.starts_with('.') && s.bytes().all(|c| c.is_ascii_alphanumeric() || b"_-.+".contains(&c))
}

//图形编辑器调用工具链时隐藏控制台，无需改变子进程的工作目录。
fn command(program: &str) -> Command {
    let command = Command::new(program);
    #[cfg(windows)]
    let command = {
        use std::os::windows::process::CommandExt;
        let mut cmd = command;
        cmd.creation_flags(0x08000000);
        cmd
    };
    command
}

impl Game {
    //打开工程不会执行 Cargo、游戏或插件代码。
    pub fn open(path: &Path) -> Result<Self, String> {
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ivproject")) { return Err("请选择 .ivproject 工程".into()); }
        let file = path.canonicalize().map_err(|e| format!("{} {e}", path.display()))?;
        let manifest: Manifest = serde_json::from_slice(&fs::read(&file).map_err(|e| e.to_string())?)
            .map_err(|e| format!("{} {e}", file.display()))?;
        if manifest.format != 1 || manifest.engine != ironvoxel::VERSION {
            return Err(format!("工程需要 IronVoxel {}，当前为 {}", manifest.engine, ironvoxel::VERSION));
        }
        let root = file.parent().ok_or("找不到工程根目录")?.to_owned();
        if !root.join("Cargo.toml").is_file() || !root.join("Cargo.lock").is_file() {
            return Err("工程缺少 Cargo.toml 或 Cargo.lock".into());
        }
        for s in [&manifest.name, &manifest.version, &manifest.client].into_iter().chain(&manifest.server)
            .chain(&manifest.tools).chain(manifest.libraries.keys()) {
            if !name(s) { return Err(format!("无效工程标识 {s}")); }
        }
        for rel in manifest.assets.iter().chain(&manifest.sources).chain(&manifest.mods).chain(&manifest.scene).chain(manifest.libraries.values()) {
            if !valid_relative_path(rel) || rel.split('/').any(|c| c == ".") { return Err(format!("工程路径无效 {rel}")); }
        }
        for rel in manifest.assets.iter().chain(&manifest.sources) {
            let resolved = root.join(rel).canonicalize().map_err(|e| format!("{rel} {e}"))?;
            if !resolved.starts_with(&root) { return Err(format!("目录越出工程 {rel}")); }
        }
        Ok(Self { root, file, manifest })
    }

    //非 Windows 宿主和不同 Windows 工具链共用原生目标识别。
    pub fn host() -> Result<String, String> {
        let out = command("rustc").args(["--print", "host-tuple"]).output().map_err(|e| e.to_string())?;
        if !out.status.success() { return Err(String::from_utf8_lossy(&out.stderr).into_owned()); }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    }

    //默认缓存放到项目外，允许宿主使用已有的 Cargo 目标目录。
    pub fn target_dir(&self) -> Result<PathBuf, String> {
        if let Some(dir) = std::env::var_os("CARGO_TARGET_DIR") {
            return std::path::absolute(dir).map_err(|e| e.to_string());
        }
        let cache = if cfg!(windows) {
            PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("缺少 LOCALAPPDATA")?)
        } else {
            PathBuf::from(std::env::var_os("HOME").ok_or("缺少 HOME")?).join(".cache")
        };
        Ok(cache.join(&self.manifest.name).join("target"))
    }

    //工程使用锁文件构建，跨目标交给安装了对应系统 SDK 的工具链。
    pub fn build(&self, action: Action, target: &str, output: Option<&Path>) -> Result<PathBuf, String> {
        let target = if target == "native" { Self::host()? } else { target.to_owned() };
        if !TARGETS.contains(&target.as_str()) { return Err(format!("不支持的目标 {target}")); }
        let dir = self.target_dir()?;
        let sub = if matches!(action, Action::Check) { "check" } else { "build" };
        let result = command("cargo").current_dir(&self.root)
            .args([sub, "--workspace", "--release", "--locked", "--target", &target, "--target-dir"]).arg(&dir)
            .output().map_err(|e| format!("无法运行 Cargo {e}"))?;
        if !result.status.success() { return Err(String::from_utf8_lossy(&result.stderr).into_owned()); }
        let release = dir.join(&target).join("release");
        if !matches!(action, Action::Export) { return Ok(release); }
        let dest = match output {
            Some(path) => std::path::absolute(path).map_err(|e| e.to_string())?,
            None => self.root.parent().ok_or("请指定导出目录")?.join(format!("{}-Release", self.manifest.name)),
        };
        self.export(&target, &release, &dest)
    }
}

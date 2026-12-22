use super::Game;
use std::{fs, path::{Path, PathBuf}};

//游戏与引擎源码可一起移动，构建时不依赖石炉项目或系统里的其他源码。
fn copy_folder(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir(to).map_err(|e| format!("{} {e}", to.display()))?;
    for entry in fs::read_dir(from).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let ty = entry.file_type().map_err(|e| e.to_string())?;
        let name = entry.file_name();
        if name == "target" || name.to_string_lossy().starts_with('.') { continue; }
        let dest = to.join(name);
        if ty.is_dir() { copy_folder(&entry.path(), &dest)?; }
        else if ty.is_file() { fs::copy(entry.path(), dest).map_err(|e| e.to_string())?; }
        else { return Err(format!("模板中存在链接 {}", entry.path().display())); }
    }
    Ok(())
}

impl Game {
    //拒绝覆盖已有目录，模板只复制构建独立游戏所需的引擎模块。
    pub fn create(output: &Path, source: &Path) -> Result<PathBuf, String> {
        let src = source.canonicalize().map_err(|e| format!("{} {e}", source.display()))?;
        let output = std::path::absolute(output).map_err(|e| e.to_string())?;
        let parent = output.parent().ok_or("新工程需位于已有父目录")?.canonicalize().map_err(|e| e.to_string())?;
        if parent.starts_with(&src) { return Err("新工程目录不能位于引擎源码内".into()); }
        let cargo = fs::read_to_string(src.join("Cargo.toml")).map_err(|e| e.to_string())?;
        if !cargo.contains(&format!("version = \"{}\"", ironvoxel::VERSION)) {
            return Err("引擎源码版本与工具不匹配".into());
        }
        copy_folder(&src.join("template"), &output)?;
        let engine = output.join("engine");
        fs::create_dir(&engine).map_err(|e| e.to_string())?;
        for name in ["src", "audio", "io", "render", "editor", "template"] {
            copy_folder(&src.join(name), &engine.join(name))?;
        }
        for name in ["Cargo.toml", "Cargo.lock", "LICENSE", "README.md"] {
            fs::copy(src.join(name), engine.join(name)).map_err(|e| e.to_string())?;
        }
        //模板自带经独立工作区解析的锁文件，不在创建工程时重新挑选依赖。
        let project = output.join("LanternTrail.ivproject");
        Game::open(&project)?;
        Ok(project)
    }
}

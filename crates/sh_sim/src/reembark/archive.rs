use std::{fs, io::Write, path::{Path, PathBuf}};
use sh_assets::defs::ResourceCatalog;
use super::{CARGO_LIMIT, CREW_LIMIT, ReEmbarkCrew};

//远征队档案独立于原城的世界存档。
pub fn reembark_dir(project_root: &Path) -> PathBuf {
    project_root.join("saves").join("reembark")
}

//联机收到的队伍编号只允许本项目生成的时间戳形式，读取与写入共用同一条路径。
fn crew_path(project_root: &Path, crew: &ReEmbarkCrew) -> Result<PathBuf, String> {
    let id = &crew.id;
    if !id.strip_prefix("reembark_").is_some_and(|s| !s.is_empty() && s.len() <= 39 && s.bytes().all(|b| b.is_ascii_digit())) {
        return Err("远征档案编号无效".into());
    }
    Ok(reembark_dir(project_root).join(format!("{id}.json")))
}

//重连时只检查本城队伍。相同档案无需重复保存，同名不同内容仍交给玩家处理。
pub fn crew_saved(project_root: &Path, crew: &ReEmbarkCrew) -> Result<bool, String> {
    let path = crew_path(project_root, crew)?;
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(format!("读取远征档案失败，{e}")),
    };
    if bytes != serde_json::to_vec_pretty(crew).map_err(|e| e.to_string())? {
        return Err(format!("已存在内容不同的 {}.json，请先移走同名文件。", crew.id));
    }
    Ok(true)
}

//仅创建新文件。写入失败时移除本次产生的残缺档案，保留再次保存的机会。
pub fn store_crew(project_root: &Path, crew: &ReEmbarkCrew) -> Result<(), String> {
    let path = crew_path(project_root, crew)?;
    let json = serde_json::to_vec_pretty(crew).map_err(|e| e.to_string())?;
    fs::create_dir_all(reembark_dir(project_root)).map_err(|e| format!("创建再出发目录失败，{e}"))?;
    let mut file = fs::File::create_new(&path).map_err(|e| format!("创建远征档案失败，{e}"))?;
    if let Err(e) = file.write_all(&json).and_then(|_| file.sync_all()) {
        drop(file);
        fs::remove_file(&path).map_err(|cleanup| format!("写入远征档案失败，{e}。清理残缺档案失败，{cleanup}"))?;
        return Err(format!("写入远征档案失败，{e}"));
    }
    Ok(())
}

//队员进入开局名册前解析当前目录，无法使用的队伍在列表中保留原因。
fn load_crew(path: &Path, resources: &ResourceCatalog) -> Result<ReEmbarkCrew, String> {
    let file = fs::File::open(path).map_err(|e| format!("读取失败，{e}"))?;
    let mut crew: ReEmbarkCrew = serde_json::from_reader(std::io::BufReader::new(file))
        .map_err(|e| format!("档案格式错误，{e}"))?;
    if !(1..=CREW_LIMIT).contains(&crew.citizens.len()) { return Err("队伍人数不符合要求".into()); }
    if crew.items.iter().any(|item| item.count == 0)
        || crew.items.iter().map(|item| u64::from(item.count)).sum::<u64>() > u64::from(CARGO_LIMIT) {
        return Err("随行物资数量不符合要求".into());
    }
    if crew.occupations.iter().ne(resources.vanilla.iter().flat_map(|v| &v.jobs.extensions)) {
        return Err("扩展职业目录与出发时不一致".into());
    }
    for veteran in &mut crew.citizens {
        let n = crate::JobId::count(resources);
        if veteran.job_levels_history.len() != n || veteran.protection_ticks.len() != n
            || crate::JobId::from_index(resources, veteran.job().index()) != Some(veteran.job()) {
            return Err(format!("{} 的职业经历与当前目录不一致", veteran.name));
        }
        veteran.preferences.arrive(resources, &veteran.preference_uris)
            .map_err(|reason| format!("{}，{reason}", veteran.name))?;
    }
    Ok(crew)
}

//只在打开开局名册时读盘，先列出最近保存的队伍，再列出无法带入的档案。
pub fn list_reembark_crews(project_root: &Path, resources: &ResourceCatalog) -> Vec<Result<ReEmbarkCrew, String>> {
    let entries = match fs::read_dir(reembark_dir(project_root)) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => return vec![Err(format!("无法打开远征档案目录，{e}"))],
    };
    let mut crews = Vec::new();
    for entry in entries {
        let path = match entry {
            Ok(entry) => entry.path(),
            Err(e) => {
                crews.push(Err(format!("无法读取远征档案目录项，{e}")));
                continue;
            }
        };
        if path.extension().is_none_or(|ext| ext != "json") { continue; }
        crews.push(load_crew(&path, resources).map_err(|reason| format!("{}，{reason}", path.file_name().unwrap().to_string_lossy())));
    }
    crews.sort_by_key(|row| std::cmp::Reverse(row.as_ref().ok().map(|c| c.saved_unix_secs)));
    crews
}

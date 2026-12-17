use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::{SAVE_FORMAT_VERSION, SaveSlotMeta};

//所有存档都放在项目的 saves 目录。
pub fn saves_dir(project_root: &Path) -> PathBuf {
    project_root.join("saves")
}

//存档名也可能来自其他机器的元数据，不能把目录分隔符或盘符拼进文件路径。
pub(super) fn validate_slot(slot: &str) -> Result<(), String> {
    if slot.is_empty() || !slot.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_')) {
        return Err("存档名仅支持文字、数字、下划线和连字符".into());
    }
    Ok(())
}

//新存档不得占用已存在的单文件槽位。
pub fn new_slot_id(project_root: &Path, name: &str) -> Result<String, String> {
    let name = name.trim();
    let slot = if name.is_empty() {
        let millis = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e| e.to_string())?.as_millis();
        format!("save_{millis}")
    } else {
        let slot: String = name.chars().map(|c| if c.is_whitespace() { '_' } else { c }).collect();
        if slot.chars().count() > 40 { return Err("存档名最多 40 个字符".into()); }
        slot
    };
    validate_slot(&slot)?;
    if slot.eq_ignore_ascii_case(&format!("autosave_v{SAVE_FORMAT_VERSION}")) {
        return Err("该名称用于每日自动存档，请换一个名称".into());
    }
    let path = saves_dir(project_root).join(format!("{slot}.shsave"));
    if path.try_exists().map_err(|e| format!("检查存档失败，{e}"))? {
        return Err("存档已存在。如需替换，请选中原存档并点击覆盖".into());
    }
    Ok(slot)
}

//仅从文件名与存档头一致的槽位建立列表，不解压世界。
pub fn list_save_slots(project_root: &Path) -> Vec<SaveSlotMeta> {
    let dir = saves_dir(project_root);
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => {
            log::warn!("读取存档目录失败，{e}");
            return Vec::new();
        }
    };
    let mut out = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => { log::warn!("读取存档目录项失败，{e}"); continue; }
        };
        let path = entry.path();
        let Some(id) = path.file_name().and_then(|s| s.to_str()).and_then(|s| s.strip_suffix(".shsave")) else {
            continue;
        };
        match super::read_save_header(&path) {
            Ok((meta, _, _)) if meta.slot_id == id && validate_slot(id).is_ok() => out.push(meta),
            Ok(_) => log::warn!("存档名与元数据不匹配，{}", path.display()),
            Err(e) => log::warn!("跳过无法读取的存档 {}，{e}", path.display()),
        }
    }
    out.sort_by_key(|m| std::cmp::Reverse(m.saved_unix_secs));
    out
}

//用户确认删除后才移除指定槽位，文件系统拒绝删除时保留具体原因。
pub fn delete_save_slot(project_root: &Path, slot_id: &str) -> Result<(), String> {
    validate_slot(slot_id)?;
    let path = saves_dir(project_root).join(format!("{slot_id}.shsave"));
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("删除 {} 失败，{e}", path.display())),
    }
}

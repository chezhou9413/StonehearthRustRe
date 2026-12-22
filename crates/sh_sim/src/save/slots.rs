use sh_assets::i18n as lang;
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
        return Err(lang::tr("sim.save.archiving_name_only_supports_text").into());
    }
    Ok(())
}

//新存档不得占用已存在的槽位。
pub fn new_slot_id(project_root: &Path, name: &str) -> Result<String, String> {
    let name = name.trim();
    let slot = if name.is_empty() {
        let millis = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e| e.to_string())?.as_millis();
        format!("save_{millis}")
    } else {
        let slot: String = name.chars().map(|c| if c.is_whitespace() { '_' } else { c }).collect();
        if slot.chars().count() > 40 { return Err(lang::tr("sim.save.up_characters_archive_name").into()); }
        slot
    };
    validate_slot(&slot)?;
    if slot.eq_ignore_ascii_case(&format!("autosave_v{SAVE_FORMAT_VERSION}")) {
        return Err(lang::tr("sim.save.name_used_daily_automated_archive").into());
    }
    let path = saves_dir(project_root).join(format!("{slot}.shsave"));
    if path.try_exists().map_err(|e| lang::trf("sim.save.failed_check_archive", &[format_args!("{e}")]))? {
        return Err(lang::tr("sim.save.archiving_already_exists_need_replace").into());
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
            log::warn!("{}", lang::trf("sim.save.failed_read_archive_directory", &[format_args!("{e}")]));
            return Vec::new();
        }
    };
    let mut out = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => { log::warn!("{}", lang::trf("sim.save.failed_read_archive_directory_entries", &[format_args!("{e}")])); continue; }
        };
        let path = entry.path();
        let Some(id) = path.file_name().and_then(|s| s.to_str()).and_then(|s| s.strip_suffix(".shsave")) else {
            continue;
        };
        match super::read_save_header(&path) {
            Ok((meta, _, _)) if meta.slot_id == id && validate_slot(id).is_ok() => out.push(meta),
            Ok(_) => log::warn!("{}", lang::trf("sim.save.archiving_name_does_match_metadata", &[format_args!("{}", path.display())])),
            Err(e) => log::warn!("{}", lang::trf("sim.save.skip_unread_archive", &[format_args!("{}", path.display()), format_args!("{e}")])),
        }
    }
    out.sort_by_key(|m| std::cmp::Reverse(m.saved_unix_secs));
    out
}

//用户确认删除后才移除指定槽位，文件系统拒绝删除时保留具体原因。
pub fn delete_save_slot(project_root: &Path, slot_id: &str) -> Result<(), String> {
    validate_slot(slot_id)?;
    let dir = saves_dir(project_root);
    let path = dir.join(format!("{slot_id}.shsave"));
    match fs::remove_file(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(lang::trf("sim.save.delete_failed", &[format_args!("{}", path.display()), format_args!("{e}")])),
    }
    super::regions::store(&dir, slot_id, 0).retain_snapshots(&[]).map_err(super::regions::diagnostic)
}

use std::collections::HashSet;
use std::fs;
use std::hash::{DefaultHasher, Hasher};
use std::path::{Path, PathBuf};

use serde_json::Value;
use sh_assets::{AssetDatabase, AssetPaths, i18n as lang};
use sh_assets::building_template::{BrushCache, CompiledBlueprint, import_player_template, player_template_name};

//打开时按当前挂载的原版目录定位，确认时只处理本次勾选的图纸。
pub(crate) enum ImportAction {
    Open,
    Save(Box<TemplateImport>),
}

//正处于选择阶段的文件清单，不在界面每帧读取原版目录。
#[derive(Default)]
pub(crate) struct TemplateImport {
    pub source: String,
    pub entries: Vec<Entry>,
    pub error: Option<String>,
}

//文件名仅用于显示和读取，重制版用原图内容区分同名设计。
pub(crate) struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub selected: bool,
    pub status: Option<Result<(), String>>,
    id: String,
}

impl TemplateImport {
    //标准安装的主包在 mods 下，也允许配置直接指向原版目录中的 smod 文件。
    pub fn open(paths: &AssetPaths, saved: &[CompiledBlueprint]) -> Self {
        let mut picker = Self::default();
        if let Some(parent) = paths.game_pack.as_deref().and_then(Path::parent) {
            let root = if parent.ends_with("mods") { parent.parent().unwrap_or(parent) } else { parent };
            picker.source = root.join("saved_objects/stonehearth/building_templates").display().to_string();
            picker.scan(saved);
        }
        picker
    }

    //目录只读取本层 JSON，也可直接粘贴一个蓝图文件的路径。
    pub fn scan(&mut self, saved: &[CompiledBlueprint]) {
        self.entries.clear();
        self.error = None;
        let source = Path::new(self.source.trim().trim_matches('"'));
        let files = match template_files(source) {
            Ok(files) if files.is_empty() => {
                self.error = Some(lang::tr("ui.build_templates.import_empty").into());
                return;
            }
            Ok(files) => files,
            Err(reason) => { self.error = Some(reason); return; }
        };
        let saved: HashSet<_> = saved.iter().map(|bp| bp.id.as_str()).collect();
        let mut seen = HashSet::new();
        for path in files {
            let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let mut entry = Entry { path, name: stem, selected: false, status: None, id: String::new() };
            match read_source(&entry.path).and_then(|(doc, id)| Ok((player_template_name(&doc, &entry.name)?, id))) {
                Ok((name, id)) => {
                    if !seen.insert(id.clone()) { continue; }
                    if saved.contains(id.as_str()) { entry.status = Some(Ok(())); }
                    entry.name = name;
                    entry.id = id;
                }
                Err(reason) => entry.status = Some(Err(reason)),
            }
            self.entries.push(entry);
        }
        self.entries.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.path.cmp(&b.path)));
        if let [single] = self.entries.as_mut_slice() { single.selected = single.status.is_none(); }
    }

    //每张图独立落盘。出错时保留具体原因，已写入的图不再重复处理。
    pub fn save(&mut self, root: &Path, assets: &AssetDatabase, brushes: &mut BrushCache) -> usize {
        let mut count = 0;
        for entry in self.entries.iter_mut().filter(|e| e.selected && e.status.is_none()) {
            entry.selected = false;
            let result = read_source(&entry.path).and_then(|(doc, id)| {
                if id != entry.id { return Err(lang::tr("ui.build_templates.import_changed").into()); }
                let bp = import_player_template(assets, brushes, &doc, &id, &entry.name)?;
                super::write_template(root, &bp, &assets.resources, id)?;
                Ok(())
            });
            if result.is_ok() { count += 1; }
            entry.status = Some(result);
        }
        count
    }
}

//不读取原版缩略图及其他格式的文件，预览由本地体素生成。
fn template_files(source: &Path) -> Result<Vec<PathBuf>, String> {
    let json = |p: &Path| p.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("json"));
    if source.is_file() && json(source) { return Ok(vec![source.to_owned()]); }
    if !source.is_dir() { return Err(lang::tr("ui.build_templates.import_path_error").into()); }
    let mut files = Vec::new();
    for entry in fs::read_dir(source).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if json(&entry.path()) && entry.file_type().map_err(|e| e.to_string())?.is_file() {
            files.push(entry.path());
        }
    }
    files.sort();
    Ok(files)
}

//列表只保留名称和内容标识，确认时检查文件是否已被替换。
fn read_source(path: &Path) -> Result<(Value, String), String> {
    let info = fs::metadata(path).map_err(|e| e.to_string())?;
    if !info.is_file() || info.len() > 16 * 1024 * 1024 {
        return Err(lang::tr("ui.build_templates.import_large").into());
    }
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let text = text.trim_start_matches('\u{feff}').trim();
    let doc = serde_json::from_str(text).map_err(|e| format!("{} · {e}", lang::tr("ui.build_templates.import_invalid")))?;
    let mut hash = DefaultHasher::new();
    hash.write(text.as_bytes());
    Ok((doc, format!("vanilla_{:016x}", hash.finish())))
}

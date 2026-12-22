use ironvoxel_io::{project::Game, vfs::ZipPack};
use std::{fs, path::{Path, PathBuf}};

//普通工程文件可编辑，已经封装到资源归档内的定义只读浏览。
pub(super) struct Browser {
    pub(super) paths: Vec<String>,
    filter: String,
    selected: String,
    archive: Option<(ZipPack, Vec<String>)>,
    entry: String,
    search: String,
    original: String,
    text: String,
    writable: bool,
}

//仅扫描工程声明的目录，避免把缓存、玩家配置和目录外链接加入工程资源。
fn scan(root: &Path, path: &Path, paths: &mut Vec<String>) -> Result<(), String> {
    let meta = path.symlink_metadata().map_err(|e| format!("{} {e}", path.display()))?;
    if meta.is_symlink() { return Ok(()); }
    if meta.is_dir() {
        for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
            let item = entry.map_err(|e| e.to_string())?;
            let name = item.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') || matches!(name.as_ref(), "target" | "saves" | "node_modules") { continue; }
            scan(root, &item.path(), paths)?;
        }
    } else if meta.is_file() {
        paths.push(path.strip_prefix(root).map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/"));
    }
    Ok(())
}

impl Browser {
    //挂载真实工程目录，保留清单作为起始页。
    pub fn new(game: &Game) -> Result<Self, String> {
        let mut paths = Vec::new();
        let manifest = &game.manifest;
        for name in manifest.sources.iter().chain(&manifest.assets).chain(&manifest.mods) {
            let path = game.root.join(name);
            if manifest.mods.as_ref() == Some(name) && !path.try_exists().map_err(|e| e.to_string())? { continue; }
            scan(&game.root, &path, &mut paths)?;
        }
        paths.sort();
        paths.dedup();
        let selected = game.file.file_name().unwrap().to_string_lossy().to_string();
        paths.insert(0, selected.clone());
        let text = fs::read_to_string(&game.file).map_err(|e| e.to_string())?;
        Ok(Self { paths, filter: String::new(), selected, archive: None, entry: String::new(),
            search: String::new(), original: text.clone(), text, writable: false })
    }

    //只比较正在编辑的文件。
    pub fn dirty(&self) -> bool { self.writable && self.text != self.original }

    //切换前核对项目根目录，防止扫描完成后目录被替换成外部链接。
    pub(super) fn path(game: &Game, rel: &str) -> Result<PathBuf, String> {
        let path = game.root.join(rel).canonicalize().map_err(|e| e.to_string())?;
        if !path.starts_with(&game.root) { return Err("文件已移出工程".into()); }
        Ok(path)
    }

    //归档只在打开时读取索引，浏览时再解压当前条目。
    fn select(&mut self, game: &Game, name: String) -> Result<(), String> {
        if self.dirty() { return Err("当前文件尚未保存，请先保存或撤销".into()); }
        let path = Self::path(game, &name)?;
        let ext = path.extension().and_then(|v| v.to_str()).unwrap_or_default();
        let mut archive = None;
        let write = matches!(ext, "rs" | "toml" | "json" | "md" | "wgsl" | "txt" | "h" | "ps1");
        let text = if ext == "zip" {
            let zip = ZipPack::open(&path, "", |rel| rel.ends_with(".json")).map_err(|e| format!("{e:?}"))?;
            let mut entries = zip.files().map(str::to_owned).collect::<Vec<_>>();
            entries.sort();
            let summary = format!("{} 个 JSON 定义，选择条目查看内容", entries.len());
            archive = Some((zip, entries));
            summary
        } else if write || ext == "ivproject" {
            fs::read_to_string(path).map_err(|e| e.to_string())?
        } else {
            format!("文件大小 {} 字节", path.metadata().map_err(|e| e.to_string())?.len())
        };
        self.archive = archive;
        self.search.clear();
        self.entry.clear();
        self.selected = name;
        self.writable = write;
        self.original = text.clone();
        self.text = text;
        Ok(())
    }

    //外部改动优先保留，编辑器不会无提示覆盖其他工具刚保存的文件。
    fn save(&mut self, game: &Game) -> Result<(), String> {
        let path = Self::path(game, &self.selected)?;
        if fs::read_to_string(&path).map_err(|e| e.to_string())? != self.original {
            return Err("磁盘文件已被其他程序修改，请先保留编辑内容再重新打开".into());
        }
        if self.selected.ends_with(".json") {
            serde_json::from_str::<serde_json::Value>(self.text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
        }
        let temp = path.with_extension(format!("{}.ivtmp", std::process::id()));
        use std::io::Write;
        let mut file = fs::File::create_new(&temp).map_err(|e| e.to_string())?;
        file.write_all(self.text.as_bytes()).and_then(|_| file.sync_all()).map_err(|e| e.to_string())?;
        drop(file);
        fs::rename(temp, path).map_err(|e| e.to_string())?;
        self.original = self.text.clone();
        Ok(())
    }

    //路径过滤和虚拟滚动避免每帧创建数千个控件。
    pub fn draw(&mut self, ctx: &egui::Context, game: &Game, status: &mut String) {
        egui::SidePanel::left("files").default_width(340.0).show(ctx, |ui| {
            ui.heading("工程文件");
            ui.label(format!("客户端   {}", game.manifest.client));
            if let Some(server) = &game.manifest.server { ui.label(format!("服务端   {server}")); }
            ui.horizontal_wrapped(|ui| {
                for (label, query) in [("全部", ""), ("源码", "src/"), ("资源", "assets/"), ("模组", "mods/"), ("SDK", "ModSDK/")] {
                    if ui.button(label).clicked() { self.filter = query.into(); }
                }
            });
            ui.text_edit_singleline(&mut self.filter);
            if let Some(path) = choose(ui, &self.paths, &self.filter, &self.selected, f32::INFINITY) {
                *status = self.select(game, path).err().unwrap_or_default();
            }
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.add_enabled(self.dirty(), egui::Button::new("保存")).clicked() {
                    *status = match self.save(game) { Ok(()) => "文件已保存".into(), Err(e) => e };
                }
                if ui.add_enabled(self.dirty(), egui::Button::new("撤销编辑")).clicked() {
                    self.text.clone_from(&self.original);
                }
                ui.strong(&self.selected);
                if !self.writable { ui.label("只读"); }
            });
            if let Some((archive, files)) = &self.archive {
                ui.text_edit_singleline(&mut self.search);
                if let Some(file) = choose(ui, files, &self.search, &self.entry, 145.0) {
                    match archive.read(&file) {
                        Ok(Some(bytes)) => { self.entry = file; self.text = String::from_utf8_lossy(&bytes).into_owned(); }
                        Ok(None) => *status = "归档中没有此文件".into(),
                        Err(e) => *status = format!("{e:?}"),
                    }
                }
            }
            ui.separator();
            egui::ScrollArea::both().id_salt("content").show(ui, |ui| {
                let mut read_only = self.text.as_str();
                let text: &mut dyn egui::TextBuffer = if self.writable { &mut self.text } else { &mut read_only };
                ui.add(egui::TextEdit::multiline(text).code_editor().desired_width(f32::INFINITY));
            });
        });
    }
}

//只为当前可见的路径构建按钮。
pub(super) fn choose(ui: &mut egui::Ui, rows: &[String], filter: &str, current: &str, height: f32) -> Option<String> {
    let visible = rows.iter().filter(|p| p.contains(filter)).collect::<Vec<_>>();
    let mut answer = None;
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
    egui::ScrollArea::vertical().max_height(height).show_rows(ui, 21.0, visible.len(), |ui, range| {
        for i in range {
            let row = visible[i];
            if ui.selectable_label(current == row, row).on_hover_text(row).clicked() { answer = Some(row.clone()); }
        }
    });
    answer
}

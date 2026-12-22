mod objects;
use crate::map::{Level, MATERIALS, Project, actors::{Motion, Traveler}};
use egui::{Color32, Context, DragValue, RichText, Ui};
use std::path::PathBuf;

//从场景窗口另开工程，当前场景保留未保存的编辑。
pub fn open_document(path: &std::path::Path) -> Result<(), String> {
    if !path.is_file() || !path.extension().is_some_and(|s| s == "ivproject" || s == "ivworld") {
        return Err("请选择已有的 .ivproject 工程或 .ivworld 场景".into());
    }
    let editor = std::env::current_exe().map_err(|e| e.to_string())?;
    std::process::Command::new(editor).arg(path).spawn().map(|_| ()).map_err(|e| e.to_string())
}

//编辑器面板的临时状态不写入场景。
#[derive(Default)]
pub struct Tools {
    path: String,
    status: String,
    asset: String,
    page: usize,
}

impl Tools {
    //顶部控制工程和模拟，侧栏按用途切换，三维视口保留中央区域。
    pub fn draw(&mut self, ctx: &Context, project: &mut Project, material: &mut u8, debug: &mut bool) {
        egui::TopBottomPanel::top("bar").show(ctx, |ui| {
            ui.add_space(5.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("IRONVOXEL").strong().color(Color32::from_rgb(248, 170, 83)).size(17.0));
                ui.separator();
                let play = if project.playing() { "结束模拟  F7" } else { "模拟场景  F7" };
                let color = if project.playing() { Color32::from_rgb(162, 67, 51) } else { Color32::from_rgb(56, 85, 113) };
                if ui.add(egui::Button::new(RichText::new(play).color(Color32::WHITE)).fill(color)).clicked() {
                    self.toggle_play(project, debug);
                }
                if ui.add_enabled(!project.playing(), egui::Button::new("保存  F5")).clicked() {
                    self.status = match project.save() { Ok(()) => "工程已保存".into(), Err(e) => e };
                }
                if ui.button("撤销  Z").clicked() { self.undo(project.level_mut()); }
                if ui.button("切换场景  Tab").clicked() { project.switch(); }
                ui.separator();
                if project.playing() {
                    if ui.button(if project.paused { "继续" } else { "暂停" }).clicked() { project.paused = !project.paused; }
                    if ui.button("单步").clicked() { project.paused = true; project.single_step = true; }
                }
                ui.toggle_value(debug, "性能  F3");
                ui.label(project.path.file_name().unwrap().to_string_lossy());
                if project.playing() {
                    ui.colored_label(Color32::LIGHT_GREEN, "临时副本");
                } else if project.changed() { ui.colored_label(Color32::LIGHT_YELLOW, "未保存"); }
            });
            ui.add_space(5.0);
        });
        egui::SidePanel::right("inspector").default_width(288.0).width_range(264.0..=430.0).show(ctx, |ui| {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                for (i, text) in ["场景", "物体", "实体", "资源", "工程"].iter().enumerate() {
                    ui.selectable_value(&mut self.page, i, *text);
                }
            });
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 9.0);
                let playing = project.playing();
                match self.page {
                    0 => {
                        let mut active = project.active;
                        egui::ComboBox::from_id_salt("map").selected_text(&project.level().scene.name).show_ui(ui, |ui| {
                            for (id, name) in project.scenes() {
                                ui.selectable_value(&mut active, id, format!("#{}  {name}", id.0));
                            }
                        });
                        project.active = active;
                        if ui.add_enabled(!playing, egui::Button::new("添加深井地图")).clicked() {
                            self.status = project.add_depth().err().unwrap_or_default();
                        }
                        scene(ui, project.level_mut(), material);
                    }
                    1 => objects::panel(ui, project.level_mut(), playing),
                    2 => inspector(ui, project),
                    3 => self.resources(ui, project),
                    _ if playing => { ui.label("请先停止试运行再切换场景。"); }
                    _ => self.project(ui, project),
                }
                if !self.status.is_empty() { ui.separator(); ui.label(&self.status); }
                if !project.level().notice.is_empty() { ui.label(&project.level().notice); }
            });
        });
    }

    //启动时显示性能窗口，返回编辑模式时保留上一次采样结果。
    pub(crate) fn toggle_play(&mut self, project: &mut Project, debug: &mut bool) {
        match project.toggle_play() {
            Ok(()) => {
                self.status.clear();
                if project.playing() { *debug = true; }
            }
            Err(e) => self.status = e,
        }
    }

    //打开现有工程或在指定路径创建工程。旧工程保存失败时保留现场。
    fn project(&mut self, ui: &mut Ui, project: &mut Project) {
        ui.heading("工程文件");
        ui.label(project.path.display().to_string());
        ui.label("输入 .ivworld 路径。切换前会保存当前工程。");
        ui.text_edit_singleline(&mut self.path);
        if ui.button("另开游戏工程  .ivproject").clicked() {
            self.status = match open_document(std::path::Path::new(self.path.trim())) {
                Ok(()) => "已打开工程窗口".into(), Err(e) => e,
            };
        }
        ui.horizontal(|ui| {
            for (create, label) in [(false, "打开"), (true, "新建")] {
                if ui.button(label).clicked() {
                    let path = PathBuf::from(self.path.trim());
                    let result = (|| -> Result<(), String> {
                        if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("ivworld")) {
                            return Err("请填写 .ivworld 文件名".into());
                        }
                        if path.try_exists().map_err(|e| e.to_string())? == create {
                            return Err(if create { "同名工程已存在" } else { "未找到工程文件" }.into());
                        }
                        project.save()?;
                        *project = Project::open(&path)?;
                        project.paused = true;
                        Ok(())
                    })();
                    self.status = match result { Ok(()) => "已切换工程".into(), Err(e) => e };
                }
            }
        });
        ui.separator();
        ui.label("一起保存场景文件、同名 .regions 分区目录和 .mods 扩展目录。");
    }

    //热重载成功后替换整个资源目录，文本预览限制长度。
    fn resources(&mut self, ui: &mut Ui, project: &mut Project) {
        ui.heading("项目扩展");
        ui.label(project.path.with_extension("mods").display().to_string());
        if ui.button("重新加载").clicked() {
            self.status = match project.reload() { Ok(()) => "资源已重载".into(), Err(e) => e };
        }
        let registry = &project.level().registry;
        ui.separator();
        ui.label("事件");
        for name in registry.events() { ui.monospace(name); }
        ui.separator();
        ui.label("资源");
        for (name, bytes) in registry.assets() {
            ui.selectable_value(&mut self.asset, name.to_owned(), format!("{name}   {bytes} B"));
        }
        if let Some(data) = registry.asset(&self.asset) {
            ui.separator();
            if let Ok(text) = std::str::from_utf8(data) { ui.label(text.chars().take(1600).collect::<String>()); }
            else { ui.label("二进制资源"); }
        }
    }
}

//画笔与快捷键共享同一组材质，颜色和日照按场景持久化。
fn scene(ui: &mut Ui, level: &mut Level, material: &mut u8) {
    ui.heading("场景属性");
    ui.horizontal(|ui| {
        ui.label("焦点高度");
        ui.add(DragValue::new(&mut level.focus.y).speed(1.0).range(-2147480000.0..=2147480000.0));
    });
    ui.label("Page Up / Page Down 升降镜头");
    level.dirty |= ui.text_edit_singleline(&mut level.scene.name).changed();
    level.dirty |= ui.add(egui::Slider::new(&mut level.scene.sun, 0.0..=1.5).text("日照")).changed();
    ui.separator();
    ui.label("地形画笔");
    for (i, (name, _)) in MATERIALS.iter().enumerate().skip(1) {
        ui.horizontal(|ui| {
            level.dirty |= ui.color_edit_button_rgb(&mut level.scene.colors[i]).changed();
            ui.selectable_value(material, i as u8, format!("{i}   {name}"));
        });
    }
    ui.separator();
    ui.label("左键挖除   右键放置\n中键环绕   滚轮缩放   WASD 平移\nE 放置或选择实体   G 指定目的地\nT 跨图迁入   Delete 删除");
}

//可视化修改实体组件，目标和寻路状态仍由地图管理。
fn inspector(ui: &mut Ui, project: &mut Project) {
    ui.heading("场景实体");
    let mut selected = project.local_selection();
    egui::ScrollArea::vertical().id_salt("entities").max_height(154.0).show(ui, |ui| {
        for (&id, body) in project.level().actors.column::<Traveler>().iter() {
            if ui.selectable_label(selected == Some(id), format!("#{id}   {}", body.name)).clicked() {
                selected = Some(id);
            }
        }
    });
    let Some(id) = selected else { ui.label("在地面按 E 放置或选择实体"); return };
    project.selected = Some((project.active, id));
    let level = project.level_mut();
    let pos = level.actors.positions()[&id];
    ui.horizontal(|ui| {
        ui.label(format!("格坐标   {}  {}  {}", pos.x, pos.y, pos.z));
        if ui.button("聚焦").clicked() { level.focus = pos.as_dvec3(); }
    });
    if let Some(m) = level.actors.column::<Motion>().get(&id) {
        ui.label(format!("目标 {:?}   路径 {} 格", m.target.to_array(), m.path.len()));
    }
    ui.separator();
    let body = level.actors.get_mut::<Traveler>(id).unwrap();
    level.dirty |= ui.text_edit_singleline(&mut body.name).changed();
    level.dirty |= ui.color_edit_button_rgb(&mut body.tint).changed();
    level.dirty |= ui.add(egui::Slider::new(&mut body.heading, -3.142..=3.142).text("朝向")).changed();
    level.dirty |= ui.add(egui::Slider::new(&mut body.lamp, 0.0..=24.0).text("灯光半径")).changed();
    ui.label(format!("行走 {} 步", body.steps));
    ui.separator();
    ui.label("扩展组件");
    let before = body.fields.0.len();
    level.registry.reconcile(&mut body.fields);
    level.dirty |= before != body.fields.0.len();
    for (key, value) in &mut body.fields.0 {
        ui.horizontal(|ui| { ui.label(key); level.dirty |= ui.add(DragValue::new(value)).changed(); });
    }
    if ui.button("触发 activate 事件").clicked() {
        level.registry.emit(&mut body.fields, "activate", 1);
        level.dirty = true;
    }
    if ui.button("从场景移除").clicked() && let Err(e) = project.remove() { project.level_mut().notice = e; }
}

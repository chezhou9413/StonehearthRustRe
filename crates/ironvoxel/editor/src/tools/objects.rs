use super::Tools;
use crate::map::{Level, objects::Shape};
use egui::{DragValue, Ui};
use glam::{DVec3, IVec3};
use std::sync::Arc;

impl Tools {
    //物体模式下左键用于选择和拖动，避免误挖地面。
    pub(crate) fn objects(&self) -> bool { self.page == 1 }

    //模型库放置成功后将焦点交给新实例。
    pub(crate) fn inspect_object(&mut self) { self.page = 1; }

    //撤销当前工具的最近一次操作。
    pub(crate) fn undo(&self, level: &mut Level) {
        if self.objects() { level.objects.undo(); level.dirty = true; }
        else { level.undo(); }
    }
}

//操作单个实例，原始 QB 和其他副本保持不变。
pub(super) fn panel(ui: &mut Ui, level: &mut Level, playing: bool) {
    ui.horizontal(|ui| {
        ui.heading("场景物体");
        if ui.button("添加方块").clicked() {
            let shape = Shape { size: IVec3::ONE, cells: vec![(IVec3::ZERO, [232, 153, 73])] };
            let result = level.add_object("cube", "方块".into(), Arc::new(shape));
            level.notice = result.err().unwrap_or_default();
        }
    });
    ui.label("左键选择或沿地面拖动，R 旋转，Delete 删除。");
    let objects = &mut level.objects;
    egui::ScrollArea::vertical().id_salt("object_list").max_height(145.0).show(ui, |ui| {
        for (i, item) in objects.items.iter().enumerate() {
            if ui.selectable_label(objects.selected == Some(i), format!("{}    {}", i + 1, item.name)).clicked() {
                objects.selected = Some(i);
            }
        }
    });
    let Some(i) = objects.selected else { return };
    ui.separator();
    let mut item = objects.items[i].clone();
    let edit_id = ui.id().with(("editing", i));
    ui.label("名称");
    ui.text_edit_singleline(&mut item.name);
    ui.label("位置");
    ui.horizontal_wrapped(|ui| {
        for (k, axis) in ["X", "Y", "Z"].iter().enumerate() {
            let bounds = if k == 1 { 0.0..=63.0 } else { -2147480000.0..=2147480000.0 };
            ui.add(DragValue::new(&mut item.at[k]).prefix(format!("{axis} ")).speed(0.1).range(bounds));
        }
    });
    ui.add(egui::Slider::new(&mut item.angle, 0.0..=360.0).text("旋转").suffix("°"));
    ui.add(egui::Slider::new(&mut item.span, 0.25..=32.0).logarithmic(true).text("最长边"));
    ui.horizontal(|ui| {
        ui.color_edit_button_rgb(&mut item.tint);
        ui.label("着色");
        ui.checkbox(&mut item.gravity, "重力");
    });
    if item != objects.items[i] {
        if !ui.data(|d| d.get_temp::<bool>(edit_id).unwrap_or(false)) {
            objects.remember(i);
        }
        if item.at != objects.items[i].at || !item.gravity { item.velocity = 0.0; }
        objects.items[i] = item;
        level.dirty = true;
        let down = ui.input(|s| s.pointer.primary_down());
        ui.data_mut(|d| d.insert_temp(edit_id, down));
    } else if !ui.input(|s| s.pointer.primary_down()) {
        ui.data_mut(|d| d.remove::<bool>(edit_id));
    }
    ui.horizontal_wrapped(|ui| {
        if ui.button("聚焦").clicked() {
            let item = &level.objects.items[i];
            level.focus = item.at + DVec3::Y * f64::from(item.span) * 0.5;
            level.distance = (item.span * 4.0).clamp(7.0, 180.0);
        }
        if ui.button("旋转 90°").clicked() { level.rotate_object(); }
        if ui.button("复制").clicked() {
            let mut copy = level.objects.items[i].clone();
            copy.at.x += f64::from(copy.span) + 1.0;
            copy.name.push_str(" 副本");
            level.objects.push(copy);
            level.dirty = true;
        }
        if ui.button("删除").clicked() { level.objects.remove(); level.dirty = true; }
    });
    if playing && ui.button("向上抛起").clicked() && let Some(i) = level.objects.selected {
        let item = &mut level.objects.items[i];
        item.gravity = true;
        item.velocity = 14.0;
    }
}

impl Level {
    //按钮和快捷键共用旋转操作。
    pub(crate) fn rotate_object(&mut self) {
        if let Some(i) = self.objects.selected {
            self.objects.remember(i);
            let item = &mut self.objects.items[i];
            item.angle = (item.angle + 90.0) % 360.0;
            self.dirty = true;
        }
    }
}

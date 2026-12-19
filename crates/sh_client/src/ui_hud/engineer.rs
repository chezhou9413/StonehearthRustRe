use super::skin;
use crate::ui::{SelectedTarget, UiActions};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{VanillaBarStyle, paint_vanilla_progress_bar};
use egui::{Align2, Color32, CursorIcon, Rect, Sense, Ui, vec2};
use sh_assets::AssetDatabase;
use sh_sim::{Citizen, CitizenTask, GameWorld, PlacedFurniture};

//从防御设施和工程师面板打开同一份工作信息。
pub(super) struct Service<'a> {
    fixture: &'a PlacedFurniture,
    worker: Option<&'a Citizen>,
    from_worker: bool,
}

impl<'a> Service<'a> {
    //任务、预约和家具必须互相匹配，其他工人的搬迁预约不显示为工程师工作。
    pub(super) fn fixture(world: &'a GameWorld, f: &'a PlacedFurniture) -> Self {
        let worker = f.reserved_by.and_then(|id| world.citizens.iter().find(|c| c.id == id
            && matches!(c.task, CitizenTask::RepairSiege { furniture_id, .. } if furniture_id == f.id)));
        Self { fixture: f, worker, from_worker: false }
    }

    //原目标被移走时不再提供定位链接。
    pub(super) fn worker(world: &'a GameWorld, c: &'a Citizen) -> Option<Self> {
        let CitizenTask::RepairSiege { furniture_id, .. } = c.task else { return None };
        let fixture = world.furniture.iter().find(|f| f.id == furniture_id && f.reserved_by == Some(c.id))?;
        Some(Self { fixture, worker: Some(c), from_worker: true })
    }

    //优先展示当前轮的进度和目标，制作署名保留在悬停提示里。
    pub(super) fn draw(&self, ui: &Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
        rect: Rect, signature: Option<&str>, actions: &mut UiActions) {
        if !rect.is_positive() { return; }
        let f = self.fixture;
        let progress = self.worker.and_then(|c| c.engineer_progress(world, f));
        let label = if let Some(c) = self.worker {
            let subject = if self.from_worker {
                world.resources.find(&f.uri).map_or(f.uri.as_str(), |id| world.resources.get(id).display_name.as_str())
            } else { c.name.as_str() };
            if let Some(p) = progress {
                let phase = if f.hp < f.max_hp { "恢复耐久" } else { "补充次数" };
                format!("{subject} · {phase} {:.0}%", p * 100.0)
            } else if self.from_worker {
                format!("前往{subject}")
            } else {
                format!("{} 正在赶来", c.name)
            }
        } else { world.engineer_status(f).to_owned() };
        let mut text = rect;
        if let Some(p) = progress && rect.height() >= 26.0 {
            let bar = Rect::from_min_max(rect.left_bottom() - vec2(0.0, 7.0), rect.max);
            paint_vanilla_progress_bar(ui.painter(), ui.ctx(), tex, assets, bar, p, VanillaBarStyle::Health, None);
            text.max.y = bar.top() - 1.0;
        }
        let sense = if self.worker.is_some() { Sense::click() } else { Sense::hover() };
        let response = ui.interact(rect, ui.id().with(("engineer_job", f.id)), sense);
        let ink = if response.hovered() && self.worker.is_some() { Color32::WHITE }
            else if self.worker.is_none() && f.needs_engineer_service(assets.vanilla.constants.engineer.threshold) { Color32::GOLD }
            else { Color32::from_rgb(149, 204, 92) };
        skin::fitted_caption(ui, text, Align2::LEFT_CENTER, &label, 15.0, 11.0, ink);
        let response = response.on_hover_ui(|ui| {
            ui.strong(&label);
            if let Some(ward) = f.titan_ward {
                let spec = world.resources.get(ward.kind).meta.titan_ward.as_ref().expect("已部署结界缺少光环定义");
                ui.label(format!("耐久 {:.0}/{:.0} · 每轮维修需要 {} 次扳手动作", f.hp, f.max_hp, spec.durability.work_units));
                let mut interval = format!("{:.0} 个游戏分钟", spec.interval_hours * 60.0);
                if spec.jitter_hours > 0.0 {
                    interval.push_str(&format!("，另有最多 {:.0} 秒的随机延迟", spec.jitter_hours * 3600.0));
                }
                ui.label(format!("脉冲间隔 {interval}。每次对 {:.0} 格内的泰坦爪牙和腐化据点造成 {:.0} 点伤害。",
                    spec.radius, spec.damage));
            } else if let Some(units) = f.door_work_units {
                ui.label(format!("耐久 {:.0}/{:.0} · 每轮维修需要 {units} 次扳手动作", f.hp, f.max_hp));
            } else if let Some(gizmo) = f.gizmo {
                let spec = world.resources.get(gizmo.kind).meta.siege_gizmo.as_ref().expect("已部署机关缺少定义");
                let (used, max) = world.siege_slots(f.owner).counts_for(spec.slot);
                let category = if f.siege_is_turret { "炮台" } else { "陷阱" };
                let prefix = if gizmo.disposable { "一次性" } else { "" };
                ui.label(format!("{prefix}{category}名额 {used}/{max} · 剩余次数 {}/{} · 耐久 {:.0}/{:.0}",
                    f.ammo, f.max_ammo, f.hp, f.max_hp));
                if gizmo.disposable {
                    ui.weak("无法维修或补给，次数用尽时损毁");
                } else if let Some(base) = gizmo.reload_base {
                    ui.weak(format!("弹药耗尽后保留{}，等待重新装填", world.resources.get(base).display_name));
                }
            }
            if progress.is_some() && let Some(c) = self.worker
                && let CitizenTask::RepairSiege { remaining, .. } = c.task {
                ui.label(format!("本轮还需 {remaining:.1} 秒"));
            }
            if let Some(credit) = signature { ui.label(credit); }
            if self.worker.is_some() { ui.weak(if self.from_worker { "点击定位设施" } else { "点击定位工程师" }); }
        });
        if let Some(c) = self.worker && response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            let (pos, target) = if self.from_worker { (f.pos, SelectedTarget::Furniture(f.id)) }
                else { (c.pos, SelectedTarget::Citizen(c.id)) };
            actions.focus_pos = Some(pos);
            actions.select_target = Some(target);
            actions.small_click = true;
            actions.clicked_ui = true;
        }
    }
}

use crate::{ui::{UiActions, UiState}, ui_assets::UiTextures, ui_game_skin as skin};
use egui::{Color32, Context, Ui, vec2};
use sh_assets::{AssetDatabase, i18n as lang, native::{Point, abi::*}, ui::{Control, Panel, Widget}};
use sh_mods::ModRuntime;
use sh_sim::{GameWorld, PlayerCommand};

//事件只向订阅者传递当前面板、控件和实体，不提供模拟或绘制服务。
fn notify(assets: &AssetDatabase, world: &GameWorld, panel: &str, actor: u32, key: &str, event: u32) {
    for &index in &assets.ui.events {
        let hook = &assets.resources.native.hooks(Point::Ui)[index];
        if !hook.def.subject.split('|').any(|s| s == panel) { continue; }
        let mut call = Call::new(key, 0.0);
        call.owner = u32::from(world.viewer);
        call.actor = actor;
        call.tick = world.tick_count;
        call.flags = event;
        if world.viewer != 0 { call.flags |= UI_REMOTE; }
        hook.invoke(&mut call);
    }
}

//只在有监听器时记录可见性。更换居民或职业视作切换面板实例。
pub(crate) fn visible(assets: &AssetDatabase, panel: &Panel, actor: u32, actions: &mut UiActions) {
    if !assets.ui.events.is_empty() {
        actions.visible_panels.push((panel.id.clone(), actor));
    }
}

//所有窗口完成绘制后统一切换，回调不会在当前遍历中增删窗口。
pub(crate) fn finish(assets: &AssetDatabase, scripts: &ModRuntime, world: &GameWorld, state: &mut UiState, actions: &mut UiActions) {
    super::apply_windows(scripts, state, std::mem::take(&mut actions.panel_windows));
    let previous = &mut state.visible_panels;
    let now = &mut actions.visible_panels;
    for (panel, actor) in previous.iter().filter(|p| !now.contains(p)) {
        notify(assets, world, panel, *actor, panel, UI_PANEL_CLOSED);
    }
    for (panel, actor) in now.iter().filter(|p| !previous.contains(p)) {
        notify(assets, world, panel, *actor, panel, UI_PANEL_OPENED);
    }
    *previous = std::mem::take(now);
}

//内置按钮和模组按钮共用点击通知，联机操作只通过既有的房主命令提交。
pub(crate) fn click(assets: &AssetDatabase, world: &GameWorld, panel: &Panel, w: &Widget, actor: u32, actions: &mut UiActions) {
    if !w.action.is_empty() {
        if world.viewer != 0 && !w.remote { return; }
        actions.player_commands.push(PlayerCommand::ModAction {
            id: w.action.clone(), text: w.text.clone(), value: w.value.unwrap_or(i64::from(actor)),
        });
    }
    if !w.open.is_empty() { actions.panel_windows.push((w.open.clone(), true)); }
    actions.clicked_ui = true;
    if !assets.ui.events.is_empty() {
        notify(assets, world, &panel.id, actor, &format!("{}#{}", panel.id, w.id), UI_WIDGET_CLICKED);
    }
}

//界面定义使用非预乘的 RGBA 通道。
pub(crate) fn color([r, g, b, a]: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

//复用原版窗口的缩放、标题拖动、关闭按钮和裁切规则。
pub(crate) fn window(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
                     panel: &Panel, actor: u32, subject: &str, actions: &mut UiActions) -> bool {
    let mut open = true;
    let size = panel.style.size.map_or(vec2(450.0, 340.0), Into::into);
    let origin = panel.style.position.map_or(skin::WindowPosition::CenteredDrag, |p| skin::WindowPosition::TitleDrag(p.into()));
    skin::game_window(ctx, tex, assets, &panel.id, lang::label(&panel.title), size, origin, &mut open, |ui, tex| {
        content(ui, tex, assets, world, panel, None, actor, subject, actions);
    });
    if open { visible(assets, panel, actor, actions); }
    else { actions.closed_menu = true; }
    open
}

//保留原面板的开启条件和选中对象，完整接管时由调用方执行原有关闭逻辑。
pub(crate) fn takeover(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
                       id: &str, actor: u32, subject: &str, actions: &mut UiActions) -> Option<bool> {
    let panel = &assets.ui.panels[id];
    if !panel.replaced {
        visible(assets, panel, actor, actions);
        return None;
    }
    Some(window(ctx, tex, assets, world, panel, actor, subject, actions))
}

//原生页码保持不变，扩展页的选择只保留在客户端。切换职业时跳过不匹配的页签。
pub(crate) fn tabs<'a>(panel: &'a Panel, subject: &'a str, native_count: usize)
    -> impl Iterator<Item = (u8, &'a Widget)> + Clone {
    panel.widgets.iter().enumerate().filter_map(move |(i, w)| {
        if w.native.is_some_and(|id| id as usize >= native_count) || !w.matches(subject) { return None; }
        Some((w.native.unwrap_or(32 + i as u8), w))
    })
}

//有图标的页签保留完整名称作为悬停提示。
pub(crate) fn tab_icon(ui: &Ui, tex: &mut UiTextures, assets: &AssetDatabase, rect: egui::Rect, w: &Widget) {
    if w.icon.is_empty() { return; }
    let size = (rect.width().min(rect.height()) - 8.0).max(1.0);
    crate::ui_hud::skin::picture(ui, tex, assets, &w.icon, egui::Rect::from_center_size(rect.center(), vec2(size, size)));
}

//嵌入页正文和独立面板共用同一组控件，滚动状态按页签和实体隔离。
pub(crate) fn content(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
                      panel: &Panel, tab: Option<&Widget>, actor: u32, subject: &str, actions: &mut UiActions) {
    let style = &panel.style;
    let tab_key = tab.map(|t| t.id.as_str());
    let list = tab.map_or(&panel.widgets, |t| &t.widgets);
    let callback = tab.map_or(panel.hook, |t| t.hook);
    ui.push_id((&panel.id, tab_key, actor, subject), |ui| {
        if let Some(n) = style.font_size { ui.style_mut().override_font_id = Some(skin::control_font(n)); }
        if let Some(rgb) = style.text_color { ui.visuals_mut().override_text_color = Some(color(rgb)); }
        if let Some(gap) = style.spacing { ui.spacing_mut().item_spacing = egui::Vec2::splat(gap); }
        let rect = ui.available_rect_before_wrap();
        if let Some(rgb) = style.background { ui.painter().rect_filled(rect, 0.0, color(rgb)); }
        if let Some(rgb) = style.border {
            ui.painter().rect_stroke(rect, 0.0, (2.0, color(rgb)), egui::StrokeKind::Inside);
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let mut changes = Vec::new();
            let hooks = assets.resources.native.hooks(Point::Ui);
            for w in list.iter().filter(|w| w.matches(subject)) {
                ui.push_id(&w.id, |ui| {
                    let title = lang::label(&w.title);
                    match w.kind {
                        Control::Heading => { ui.heading(title); }
                        Control::Label => { ui.label(title); }
                        Control::Separator => { ui.separator(); }
                        Control::Image => {
                            let size = w.width.unwrap_or(48.0).min(ui.available_width());
                            let rect = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover()).0;
                            crate::ui_hud::skin::picture(ui, tex, assets, &w.icon, rect);
                        }
                        Control::Button => {
                            let enabled = w.action.is_empty() || world.viewer == 0 || w.remote;
                            let width = w.width.unwrap_or(180.0).min(ui.available_width());
                            let button = ui.add_enabled_ui(enabled, |ui| {
                                skin::skin_button(ui, tex, assets, title, vec2(width, 38.0), false)
                            }).inner;
                            if button.clicked() { click(assets, world, panel, w, actor, actions); }
                        }
                        Control::Inline => super::widgets::render(ui, tex, assets, world, world.viewer, actor, subject,
                            &hooks[w.hook.unwrap()], actions, &mut changes),
                        Control::Tab => unreachable!(),
                    }
                });
            }
            if let Some(index) = callback {
                super::widgets::render(ui, tex, assets, world, world.viewer, actor, subject, &hooks[index], actions, &mut changes);
            }
            actions.panel_windows.append(&mut changes);
        });
    });
}

//只有启用相应扩展时才查找对象。其他城镇的选择框不提供操作入口。
pub(crate) fn selection<'a>(assets: &'a AssetDatabase, world: &'a GameWorld, target: crate::ui::SelectedTarget)
    -> Option<(&'a Panel, u32, &'a str)> {
    use crate::ui::SelectedTarget::*;
    let (key, id) = match target {
        Citizen(id) => ("stonehearth:ui:unit", id),
        Furniture(id) => ("stonehearth:ui:furniture", id),
        Building(id) => ("stonehearth:ui:building", id),
        DroppedItem(id) => ("stonehearth:ui:object", id),
        Hostile(id) => ("stonehearth:ui:hostile", id),
        FarmZone(id) => ("stonehearth:ui:farm", id),
        PastureZone(id) => ("stonehearth:ui:pasture", id),
        _ => return None,
    };
    let panel = &assets.ui.panels[key];
    if !panel.replaced && panel.widgets.is_empty() && assets.ui.events.is_empty()
        && !assets.ui.slots.contains_key("slot:selection") { return None; }
    let owner = world.viewer;
    let subject: &str = match target {
        Citizen(_) => world.citizens.by_id(id).filter(|c| c.owner == owner)?.job.alias(&world.resources),
        Furniture(_) => &world.furniture.iter().find(|f| f.id == id && f.owner == owner && f.built)?.uri,
        Building(_) => { world.building(id).filter(|b| b.owner == owner)?; "" }
        DroppedItem(_) => {
            let d = world.dropped_items.by_id(id)?;
            if world.drop_owner(d) != Some(owner) { return None; }
            &world.resources.get(d.kind).uri
        }
        Hostile(_) => { world.hostiles.by_id(id).filter(|m| world.mod_enemy_visible(owner, m))?; "" }
        FarmZone(_) => { world.farm_zones.iter().find(|z| z.id == id && z.owner == owner)?; "" }
        PastureZone(_) => { world.pasture_zones.iter().find(|z| z.id == id && z.owner == owner)?; "" }
        _ => unreachable!(),
    };
    Some((panel, id, subject))
}

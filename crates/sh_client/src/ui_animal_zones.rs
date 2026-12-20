use egui::{Align2, Color32, Context, Rect, Sense, Vec2, pos2, vec2};
use sh_assets::{AssetDatabase, i18n::t};
use sh_sim::{BiomeKind, GameWorld, LivestockKind, PlayerCommand, TrapTarget};

use crate::ui::{SelectedTarget, ToolMode, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_farm::zone_choice;
use crate::ui_game_skin::{SkinButtonStyle, WindowPosition, fitted_modal_at, game_window, skin_button_variant, window_content};
use crate::ui_hud::skin;

mod care;
mod confirm;
pub(crate) use confirm::Change;

//牧场和猎场均先划区，再由所属玩家从独立面板指定类型。
struct Zone {
    id: u32,
    owner: u8,
    pasture: bool,
    title: String,
    current: Option<u16>,
    summary: String,
    status: String,
    detail: String,
    link: Option<care::Link>,
    slaughter: bool,
    loss: Option<String>,
}

//畜种与猎场类型共用选择行，锁定时保留条件说明。
struct Choice<'a> {
    value: u16,
    icon: &'a str,
    name: String,
    description: String,
    detail: String,
    locked: bool,
}

impl Zone {
    //显示当前区域的实际存栏、饲料、巡查和捕获情况。
    fn selected(ctx: &Context, world: &GameWorld, target: SelectedTarget, owner: u8) -> Option<Self> {
        match target {
            SelectedTarget::PastureZone(id) => {
                let p = world.pasture_zones.iter().find(|p| p.id == id)?;
                let herd = world.livestock.iter().filter(|a| a.pasture_id == id);
                let count = herd.clone().count();
                let young = herd.clone().filter(|a| a.growth_left > 0.0).count();
                let marked = herd.clone().filter(|a| a.slaughter_marked).count();
                let hungry = herd.clone().filter(|a| a.hungry(&world.resources)).count();
                let exposed = herd.clone().filter(|a| a.climate.is_some()).count();
                let stray = herd.clone().filter(|a| a.stray).count();
                let feed = p.feed_portions();
                let cycle = p.breeding_progress(world.tick_count);
                let mut status = if p.animal_kind.is_none() { "选择畜种后开始引种".into() }
                    else if p.animal_kind.is_some_and(|k| k.habitat(world).breeding == 0) { "当前群系无法繁育".into() }
                    else if p.max_animals <= 2 { "牧场太小，无法为幼畜预留栏位".into() }
                    else if count >= p.max_animals as usize { "已满栏，暂停繁育".into() }
                    else if count < 2 {
                        if let Some((_, hours)) = cycle {
                            format!("还缺 {} 只 · 本轮剩余 {hours:.1} 小时", 2 - count)
                        } else { format!("还缺 {} 只，等待牧羊人引种", 2 - count) }
                    } else if let Some((progress, hours)) = cycle {
                        if hours == 0.0 { "繁育完成，等待可用的出生位置".into() }
                        else { format!("繁育 {:.0}% · 还需 {hours:.1} 小时", progress * 100.0) }
                    } else { "等待开始繁育".into() };
                for (label, n) in [("待处理", marked), ("走失", stray), ("受天气影响", exposed), ("饥饿", hungry)] {
                    if n > 0 { status = format!("{label} {n} · {status}"); }
                }
                let (detail, link) = if p.owner == owner { care::feeding(ctx, world, p) }
                    else { ("其他城镇的牧场".into(), None) };
                let loss = (count > 0 || feed > 0).then(|| format!("将放归 {count} 只牲畜，清除 {feed} 份栏内饲料。"));
                let summary = if p.animal_kind.is_some() {
                    let young = if young > 0 { format!("　幼畜或蛋 {young}") } else { String::new() };
                    format!("存栏 {count} / {}{young}　饲料 {feed} 份", p.max_animals)
                } else {
                    format!("{} × {} 格", p.max_xz[0] - p.min_xz[0] + 1, p.max_xz[1] - p.min_xz[1] + 1)
                };
                Some(Self {
                    id, owner: p.owner, pasture: true, title: format!("牧场 #{id}"),
                    current: p.animal_kind.map(|v| v.index() as u16), summary, status, detail, link, loss,
                    slaughter: herd.clone().any(|a| a.can_slaughter(&world.resources)),
                })
            }
            SelectedTarget::TrappingZone(id) => {
                let z = world.trapping_zones.iter().find(|z| z.id == id)?;
                let catches = z.traps.iter().filter(|t| t.caught.is_some()).count();
                let (detail, link) = if z.owner == owner { care::patrol(ctx, world, z, catches) }
                    else { ("其他城镇的狩猎区".into(), None) };
                let loss = (catches > 0).then(|| format!("将失去 {catches} 只尚未收取的猎物。"));
                let rules = world.trapping_rules();
                let status = format!("已启用 {} · 已捕获 {catches} · 最小间距 {} 格", z.armed_traps, rules.min_distance_between_traps);
                let size = z.max_xz - z.min_xz + glam::IVec2::ONE;
                Some(Self {
                    id, owner: z.owner, pasture: false, title: format!("狩猎区 #{id}"),
                    current: z.target.map(|v| v as u16), status, detail, link, loss, slaughter: false,
                    summary: format!("{} × {} 格　已布设 {} / {}", size.x, size.y, z.traps.len(), rules.max_traps),
                })
            }
            _ => None,
        }
    }

    //类型切换和删除只发出命令，由房主核对归属及职业等级。
    fn command(&self, value: u16, delete: bool) -> PlayerCommand {
        PlayerCommand::SetZoneConfig {
            zone_kind: if self.pasture { 2 } else { 3 }, zone_id: self.id,
            mask: 0, sub_opt: value, crop_key: None, delete,
        }
    }

    //牧场和狩猎区分别按本城牧羊人和捕兽者的等级解锁。
    fn choices<'a>(&self, world: &'a GameWorld) -> Vec<Choice<'a>> {
        if self.pasture {
            let Some(p) = world.pasture_zones.iter().find(|p| p.id == self.id) else { return Vec::new() };
            let poyo = if world.biome.base() == BiomeKind::DESERT {
                "stonehearth/data/biome/desert/sandy_poyo/sandy_poyo.png"
            } else { "stonehearth/entities/critters/poyo/poyo.png" };
            let core = [
                (LivestockKind::Sheep, "sheep", "stonehearth/entities/critters/sheep/sheep.png"),
                (LivestockKind::Rabbit, "rabbit", "stonehearth/entities/critters/rabbit/rabbit.png"),
                (LivestockKind::Poyo, "poyo", poyo),
            ];
            let custom = (3..world.resources.habitats.species.len()).filter_map(|index| {
                let kind = LivestockKind::from_u8(index as u8);
                let rule = kind.habitat(world);
                if !rule.pasture { return None; }
                let icon = world.resources.get(rule.product?).icon_path.as_deref().unwrap_or(core[0].2);
                Some((kind, "", icon))
            });
            return core.into_iter().chain(custom).map(|(kind, key, icon)| {
                let capacity = p.capacity_for(&world.resources, kind);
                let def = kind.pasture_definition(&world.resources);
                let feed = def.feed_resource;
                let rule = kind.habitat(world);
                let locked = !kind.can_introduce(world, self.owner);
                let detail = match (capacity, feed) {
                    (Some(n), Some(id)) if n <= 2 => format!("可养 {n} 只，无法繁育 · {}", world.resources.get(id).display_name),
                    (Some(n), Some(id)) => format!("本栏可养 {n} 只 · {}", world.resources.get(id).display_name),
                    _ => String::new(),
                };
                Choice {
                    value: kind.index() as u16, icon, locked, detail,
                    name: if key.is_empty() { def.display_name.clone() }
                        else { t(&format!("stonehearth.ui.game.zones_mode.pasture.{key}_pasture_name")) },
                    description: if !rule.pasture { "当前群系无法饲养".into() }
                        else if capacity.is_none() { "畜种或饲料定义不可用".into() }
                        else if locked { format!("需要本城至少一名 Lv.{} 牧羊人", def.level_requirement) }
                        else if let Some(id) = rule.product { format!("屠宰可获得{}", world.resources.get(id).display_name) }
                        else { t(&format!("stonehearth.ui.game.zones_mode.pasture.{key}_pasture_description")) },
                }
            }).collect();
        }
        let level = world.trapping_level(self.owner);
        let options = world.trapping_options(self.owner);
        let rules = world.trapping_rules();
        let Some(zone) = world.trapping_zones.iter().find(|z| z.id == self.id) else { return Vec::new() };
        let terrain = if zone.rocky { "岩地" } else { "草土" };
        let [lo, hi] = rules.interval(zone.rocky).map(|h| (h * 60.0).round() as u32);
        let mut targets = [TrapTarget::Critters, TrapTarget::Bugs];
        targets.sort_by_key(|&target| options[target as usize].ordinal);
        targets.into_iter().map(|target| {
            let option = &options[target as usize];
            let required = option.level;
            let locked = level < required;
            let species = target.table(rules).species().map(|s| sh_sim::CritterKind::from(s).label()).collect::<Vec<_>>().join("、");
            Choice {
                value: target as u16, icon: &option.icon, locked,
                detail: format!("{species} · {lo}–{hi} 分钟"),
                name: option.name.clone(),
                description: if locked { format!("需要在职捕兽者达到 {required} 级，当前最高 {level} 级") }
                    else { format!("{} · {terrain} · 每 {:.1} 小时巡查", world.biome.label(), rules.check_interval_hours) },
            }
        }).collect()
    }
}

//首次查看未指定类型的区域时自动打开选择器，取消后可以再次点击中央图标。
pub(crate) fn draw(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, state: &mut UiState,
                   tool: &mut ToolMode, world: &GameWorld, owner: u8, target: SelectedTarget, actions: &mut UiActions) {
    let Some(mut zone) = Zone::selected(ctx, world, target, owner) else { return };
    let own = owner == zone.owner;
    if state.viewed_animal_zone != Some(target) {
        state.viewed_animal_zone = Some(target);
        state.animal_palette = own && zone.current.is_none();
    }
    let choices = zone.choices(world);
    if own && let Some(request) = state.animal_change.take() {
        request.confirm(ctx, tex, assets, &zone, &choices, state, actions);
        return;
    }
    let key = if zone.pasture { "pasture" } else { "trapping_grounds" };
    let prompt = t(&format!("stonehearth.ui.game.zones_mode.{key}.choose_{key}_type"));
    let screen = ctx.available_rect();
    let (_, _, dock) = crate::ui_menu::dock_geometry(ctx.screen_rect());
    let anchor = |size: Vec2, inset: f32, bottom: f32| {
        let x = (screen.right() - size.x - 8.0).min(screen.left() + inset).max(screen.left() + 8.0);
        let y = (screen.bottom() - size.y - bottom * dock).min(screen.top() + 180.0 + inset).max(screen.top() + 8.0);
        WindowPosition::Fixed(pos2(x, y))
    };
    if own && state.animal_palette {
        let height = if zone.pasture { 456.0_f32 } else { 356.0_f32 };
        let size = vec2(488.0_f32.min((screen.width() - 24.0).max(320.0)),
            height.min((screen.height() - 24.0).max(272.0)));
        let dismissed = fitted_modal_at(ctx, "animal_zone_palette", size, anchor(size, 28.0, 44.0), |ui, _| {
            window_content(ui, tex, assets, &prompt, size, false, |ui, tex| {
                let list = ui.available_rect_before_wrap();
                skin::well(ui, tex, assets, list);
                skin::region(ui, list.shrink(9.0), |ui| {
                    egui::ScrollArea::vertical().id_salt(("animal_choices", zone.id)).show(ui, |ui| {
                        let scrolled = crate::ui_build_designer::scrolled_since_press(ui, ui.cursor().top());
                        for choice in &choices {
                            let gray = if choice.locked { 75 } else { 0 };
                            if zone_choice(ui, choice.value, zone.current == Some(choice.value), scrolled,
                                || tex.load_icon_variant(ctx, assets, choice.icon, gray),
                                &choice.name, &choice.description, &choice.detail, !choice.locked) {
                                if zone.current != Some(choice.value) {
                                    if zone.pasture && zone.loss.is_some() {
                                        state.animal_change = Some(Change::new(&zone, Some(choice.value)));
                                    } else {
                                        actions.player_commands.push(zone.command(choice.value, false));
                                    }
                                }
                                actions.submenu_select = true;
                                actions.clicked_ui = true;
                                state.animal_palette = false;
                            }
                        }
                    });
                });
            });
        });
        if dismissed { state.animal_palette = false; actions.closed_menu = true; }
        return;
    }

    let mut open = true;
    let link = zone.link.take();
    //先收紧中央图标，文字和下方操作仍保留完整行高。
    let width = if zone.pasture { 400.0_f32 } else { 539.0_f32 };
    let size = vec2(width.min((screen.width() - 16.0).max(360.0)),
        (screen.height() - 116.0 * dock - 8.0).clamp(400.0, 448.0));
    game_window(ctx, tex, assets, "animal_zone_window", &zone.title, size, anchor(size, 20.0, 116.0),
        &mut open, |ui, tex| {
            let body = ui.available_rect_before_wrap();
            let band = |y| Rect::from_min_size(body.min + vec2(0.0, y), vec2(body.width(), 26.0));
            let current = choices.iter().find(|c| Some(c.value) == zone.current);
            let name = current.map_or(prompt.as_str(), |c| c.name.as_str());
            if skin::fitted_caption(ui, band(0.0), Align2::CENTER_CENTER, name, 20.0, 14.0, Color32::WHITE) {
                ui.interact(band(0.0), ui.id().with("animal_title"), Sense::hover()).on_hover_text(name);
            }
            let side = (body.height() - 231.0).clamp(62.0, 110.0);
            let slot = Rect::from_center_size(pos2(body.center().x, body.top() + 32.0 + side * 0.5), Vec2::splat(side));
            let image = format!("stonehearth/ui/game/modes/zones_mode/{key}/images/{key}_type_image_bg.png");
            skin::picture(ui, tex, assets, &image, slot);
            if let Some(current) = current {
                skin::picture(ui, tex, assets, current.icon, slot.shrink(5.0));
            }
            let response = ui.interact(slot, ui.id().with(zone.id), if own { Sense::click() } else { Sense::hover() });
            if own {
                let tip = match current {
                    Some(_) if zone.pasture => "更换畜种会放归原有牲畜".to_owned(),
                    Some(c) => format!("{}\n{}\n切换后只影响下一次引来的动物", c.description, c.detail),
                    None => prompt.clone(),
                };
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked() {
                    state.animal_palette = true;
                    actions.clicked_ui = true;
                }
            }
            for (i, text, font, color) in [
                (0, &zone.summary, 17.0, Color32::WHITE),
                (1, &zone.status, 15.0, Color32::from_rgb(255, 210, 116)),
                (2, &zone.detail, 15.0, Color32::from_rgb(189, 221, 241)),
            ] {
                let line = band(side + 38.0 + i as f32 * 28.0);
                if skin::fitted_caption(ui, line, Align2::CENTER_CENTER, text, font, 12.0, color) {
                    ui.interact(line, ui.id().with(("zone_info", i)), Sense::hover()).on_hover_text(text);
                }
            }
            if let Some(link) = link {
                let r = Rect::from_min_size(body.left_bottom() - vec2(0.0, 102.0), vec2(body.width(), 42.0));
                skin::region(ui, r, |ui| {
                    let button = skin_button_variant(ui, tex, assets, link.label(), r.size(), SkinButtonStyle::Metal);
                    let button = if matches!(link, care::Link::Worker(..)) {
                        button.on_hover_text("点击定位，按住 Shift 点击同时选中工人")
                    } else { button };
                    if button.clicked() {
                        link.open(ui.input(|i| i.modifiers.shift), world, owner, state, tool, actions);
                    }
                });
            }
            let bottom = body.left_bottom() - vec2(0.0, 44.0);
            if own {
                let remove = Rect::from_min_size(bottom, vec2(115.0, 44.0));
                skin::region(ui, remove, |ui| {
                    if skin_button_variant(ui, tex, assets, &t("stonehearth.ui.game.common.remove"), remove.size(), SkinButtonStyle::Warn).clicked() {
                        if zone.loss.is_some() {
                            state.animal_change = Some(Change::new(&zone, None));
                        } else {
                            actions.player_commands.push(zone.command(0, true));
                            actions.clear_selection = true;
                        }
                        actions.clicked_ui = true;
                    }
                });
                if zone.slaughter {
                    let button = Rect::from_min_size(bottom + vec2(124.0, 0.0), vec2(130.0, 44.0));
                    skin::region(ui, button, |ui| {
                        if skin_button_variant(ui, tex, assets, "屠宰一只", button.size(), SkinButtonStyle::Metal).clicked() {
                            actions.player_commands.push(zone.command(99, false));
                            actions.clicked_ui = true;
                        }
                    });
                }
            }
            let check = Rect::from_min_size(body.right_bottom() - vec2(56.0, 44.0), vec2(56.0, 44.0));
            skin::region(ui, check, |ui| {
                let ok = skin_button_variant(ui, tex, assets, "", check.size(), SkinButtonStyle::Green);
                skin::picture(ui, tex, assets, "stonehearth/ui/root/css/images/gui/ok_check.png", check.shrink2(vec2(13.0, 9.0)));
                if ok.on_hover_text(t("stonehearth.ui.game.common.ok")).clicked() {
                    actions.clear_selection = true;
                    actions.submenu_select = true;
                }
            });
        });
    if !open { actions.clear_selection = true; actions.closed_menu = true; }
}

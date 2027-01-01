use sh_assets::i18n as lang;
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
                let mut status = if p.animal_kind.is_none() { lang::tr("ui.animal_zones.start_seeding_when_animals_selected").into() }
                    else if p.animal_kind.is_some_and(|k| k.habitat(world).breeding == 0) { lang::tr("ui.animal_zones.current_group_unable_breed").into() }
                    else if p.max_animals <= 2 { lang::tr("ui.animal_zones.ranch_too_small_leave_field").into() }
                    else if count >= p.max_animals as usize { lang::tr("ui.animal_zones.s_full_stop_breeding").into() }
                    else if count < 2 {
                        if let Some((_, hours)) = cycle {
                            lang::trf("ui.animal_zones.yet_only_remaining_current_cycle", &[format_args!("{}", 2 - count), format_args!("{hours:.1}")])
                        } else { lang::trf("ui.animal_zones.yet_just_waiting_shepherds_breed", &[format_args!("{}", 2 - count)]) }
                    } else if let Some((progress, hours)) = cycle {
                        if hours == 0.0 { lang::tr("ui.animal_zones.cultivation_complete_waiting_available_birth").into() }
                        else { lang::trf("ui.animal_zones.cultivation_more_hours", &[format_args!("{:.0}", progress * 100.0), format_args!("{hours:.1}")]) }
                    } else { lang::tr("ui.animal_zones.waiting_start_growing_up").into() };
                for (label, n) in [(lang::tr("ui.animal_zones.pending"), marked), (lang::tr("ui.animal_zones.lost"), stray), (lang::tr("ui.animal_zones.affected_weather"), exposed), (lang::tr("ui.animal_zones.hungry"), hungry)] {
                    if n > 0 { status = format!("{label} {n} · {status}"); }
                }
                let (detail, link) = if p.owner == owner { care::feeding(ctx, world, p) }
                    else { (lang::tr("ui.animal_zones.pasture_other_towns").into(), None) };
                let loss = (count > 0 || feed > 0).then(|| lang::trf("ui.animal_zones.s_coming_back_livestock_only", &[format_args!("{count}"), format_args!("{feed}")]));
                let summary = if p.animal_kind.is_some() {
                    let young = if young > 0 { lang::trf("ui.animal_zones.young_animal_egg", &[format_args!("{young}")]) } else { String::new() };
                    lang::trf("ui.animal_zones.save_bar_feeds_grandpa", &[format_args!("{count}"),
                        format_args!("{}", p.max_animals),
                        format_args!("{young}"),
                        format_args!("{feed}")])
                } else {
                    lang::trf("ui.animal_zones.blocks", &[format_args!("{}", p.max_xz[0] - p.min_xz[0] + 1),
                        format_args!("{}", p.max_xz[1] - p.min_xz[1] + 1)])
                };
                Some(Self {
                    id, owner: p.owner, pasture: true, title: lang::trf("ui.animal_zones.pasture", &[format_args!("{id}")]),
                    current: p.animal_kind.map(|v| v.index() as u16), summary, status, detail, link, loss,
                    slaughter: herd.clone().any(|a| a.can_slaughter(&world.resources)),
                })
            }
            SelectedTarget::TrappingZone(id) => {
                let z = world.trapping_zones.iter().find(|z| z.id == id)?;
                let catches = z.traps.iter().filter(|t| t.caught.is_some()).count();
                let (detail, link) = if z.owner == owner { care::patrol(ctx, world, z, catches) }
                    else { (lang::tr("ui.animal_zones.hunting_areas_other_towns").into(), None) };
                let loss = (catches > 0).then(|| lang::trf("ui.animal_zones.will_lost_only_uncollected_prey", &[format_args!("{catches}")]));
                let rules = world.trapping_rules();
                let level = world.trapping_forest_level(z);
                let woods = lang::tr(["ui.animal_zones.sparse", "ui.animal_zones.wooded", "ui.animal_zones.dense"][level]);
                let title = lang::trf("ui.animal_zones.trapping_grounds", &[format_args!("{id}")]);
                let status = lang::trf("ui.animal_zones.enabled_captured_minimum_space_blocks", &[format_args!("{}", z.armed_traps),
                    format_args!("{catches}"),
                    format_args!("{}", rules.min_distance_between_traps)]);
                let size = z.max_xz - z.min_xz + glam::IVec2::ONE;
                Some(Self {
                    id, owner: z.owner, pasture: false, title: format!("{title} · {woods} {}%", rules.lure_speed_percent[level]),
                    current: z.target.map(|v| v as u16), status, detail, link, loss, slaughter: false,
                    summary: lang::trf("ui.animal_zones.blocks_emplaced", &[format_args!("{}", size.x),
                        format_args!("{}", size.y),
                        format_args!("{}", z.traps.len()),
                        format_args!("{}", rules.max_traps)]),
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
                //引种列表展示成畜，未提供图标的物种直接使用本身的模型。
                let adult = &kind.pasture_definition(&world.resources).stages.adult;
                let icon = adult.icon.as_deref().unwrap_or_else(|| adult.default_model());
                Some((kind, "", icon))
            });
            return core.into_iter().chain(custom).map(|(kind, key, icon)| {
                let capacity = p.capacity_for(&world.resources, kind);
                let def = kind.pasture_definition(&world.resources);
                let feed = def.feed_resource;
                let rule = kind.habitat(world);
                let locked = !kind.can_introduce(world, self.owner);
                let detail = match (capacity, feed) {
                    (Some(n), Some(id)) if n <= 2 => lang::trf("ui.animal_zones.aliable_i_t_breed", &[format_args!("{n}"), format_args!("{}", world.resources.get(id).display_name)]),
                    (Some(n), Some(id)) => lang::trf("ui.animal_zones.column_sustainable_only", &[format_args!("{n}"), format_args!("{}", world.resources.get(id).display_name)]),
                    _ => String::new(),
                };
                Choice {
                    value: kind.index() as u16, icon, locked, detail,
                    name: if key.is_empty() { def.display_name.clone() }
                        else { t(&format!("stonehearth.ui.game.zones_mode.pasture.{key}_pasture_name")) },
                    description: if !rule.pasture { lang::tr("ui.animal_zones.current_group_unable_feed").into() }
                        else if capacity.is_none() { lang::tr("ui.animal_zones.definition_animal_species_feed_available").into() }
                        else if locked { lang::trf("ui.animal_zones.we_need_least_one_town", &[format_args!("{}", def.level_requirement)]) }
                        else if let Some(id) = rule.product { lang::trf("ui.animal_zones.slaughter_available", &[format_args!("{}", world.resources.get(id).display_name)]) }
                        else { t(&format!("stonehearth.ui.game.zones_mode.pasture.{key}_pasture_description")) },
                }
            }).collect();
        }
        let level = world.trapping_level(self.owner);
        let options = world.trapping_options(self.owner);
        let rules = world.trapping_rules();
        let Some(zone) = world.trapping_zones.iter().find(|z| z.id == self.id) else { return Vec::new() };
        let terrain = if zone.rocky { lang::tr("ui.animal_zones.rock") } else { lang::tr("ui.animal_zones.grass") };
        let [lo, hi] = rules.interval(zone.rocky, world.trapping_forest_level(zone)).map(|h| (h * 60.0).round() as u32);
        let mut targets = TrapTarget::ALL[..options.len()].to_vec();
        targets.sort_by_key(|&target| options[target as usize].ordinal);
        targets.into_iter().map(|target| {
            let option = &options[target as usize];
            let required = option.level;
            let locked = level < required;
            let species = target.table(rules).species().map(|s| sh_sim::CritterKind::from(s).prey_name(&world.resources))
                .collect::<Vec<_>>().join(lang::tr("ui.common.list_separator"));
            Choice {
                value: target as u16, icon: &option.icon, locked,
                detail: lang::trf("ui.animal_zones.minutes", &[format_args!("{species}"), format_args!("{lo}"), format_args!("{hi}")]),
                name: option.name.clone(),
                description: if locked { lang::trf("ui.animal_zones.we_need_active_catcher_do", &[format_args!("{required}"), format_args!("{level}")]) }
                    else { lang::trf("ui.animal_zones.every_hourly_inspections", &[format_args!("{}", world.biome.label()),
                        format_args!("{terrain}"),
                        format_args!("{:.1}", rules.check_interval_hours)]) },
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
    let (_, _, dock) = crate::ui_menu::dock_geometry(ctx);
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
                                || if choice.icon.ends_with(".qb") { tex.subject_icon(ctx, assets, choice.icon) }
                                    else { tex.load_icon_variant(ctx, assets, choice.icon, gray) },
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
                if let Some(icon) = tex.subject_icon(ctx, assets, current.icon) {
                    skin::icon(ui, &icon, slot.shrink(5.0), egui::Color32::WHITE);
                }
            }
            let response = ui.interact(slot, ui.id().with(zone.id), if own { Sense::click() } else { Sense::hover() });
            if own {
                let tip = match current {
                    Some(_) if zone.pasture => lang::tr("ui.animal_zones.changed_animals_will_taken_their").to_owned(),
                    Some(c) => lang::trf("ui.animal_zones.switch_will_only_affect_next", &[format_args!("{}", c.description), format_args!("{}", c.detail)]),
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
                        button.on_hover_text(lang::tr("ui.animal_zones.click_position_hold_down_shift"))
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
                        if skin_button_variant(ui, tex, assets, lang::tr("ui.animal_zones.slaughter_one"), button.size(), SkinButtonStyle::Metal).clicked() {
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

use sh_assets::i18n as lang;
use super::*;
use crate::ui_game_skin::hover_sound;
use egui::{Ui, vec2};
use sh_assets::{i18n::t, vanilla::MaterialMask};
use sh_sim::{ActiveQuest, QuestRequirement, QuestRequirementKind as Need, RequirementProgress};

mod links;

const GOLD: Color32 = Color32::from_rgb(255, 192, 0);
const WARNING: Color32 = Color32::from_rgb(235, 76, 54);
const IMAGES: &str = "stonehearth/ui/game/bulletin/bulletin_dialog/delivery_quest_dialog/images";

//按需求类别显示等级、全员阈值、交易统计和纪念碑名称。
fn caption(req: &Need, p: &RequirementProgress) -> (String, String) {
    let label = |key: &str| t(&format!("stonehearth.ui.game.bulletin.delivery_quest.{key}"));
    let mut amount = format!("{} / {}", p.current, p.target);
    let name = match req {
        Need::JobLevel(job, _) => {
            let lv = t("stonehearth.ui.game.citizen_character_sheet.level_abbreviation");
            let current = if p.current == 0 { "-".to_string() } else { format!("{lv} {}", p.current) };
            amount = format!("{current} / {lv} {}", p.target);
            job.localized_label()
        }
        Need::HappyCitizens { minimum, count } if matches!(minimum, 35 | 65) => {
            let mood = if *minimum == 35 { "content" } else { "merry" };
            let mood = t(&format!("stonehearth.ui.data.tooltips.{mood}.display_name"));
            let text = if count.is_none() {
                let all = label("happiness_requirement_all").replace("[str(value)]", &p.target.to_string());
                amount = format!("{} / {all}", p.current);
                label("happiness_requirement_label_all")
            } else { label("happiness_requirement_label") };
            text.replace("[str(moodName)]", &mood).replace("[str(value)]", &p.target.to_string())
        }
        Need::Gold(_) => label(if p.keep_items { "gold_label.have" } else { "gold_label.give" }),
        Need::TradeSpent(_) => label("gold_label.spent"),
        Need::TradeEarned(_) => label("gold_label.earned"),
        Need::NetWorth(_) => label("net_worth_label"),
        Need::Monument { name, .. } => label("placed_item_label").replace("[str(itemName)]", name),
        _ => lang::resolve_text(&p.label),
    };
    (name, amount)
}

//只给可以跳转的需求留出箭头，滚出可见区域的行不能点击。
fn row(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    req: &QuestRequirement, p: &RequirementProgress, trial: bool, pending: bool) -> bool {
    let action = if pending { None } else { links::hint(&req.kind, p.met, trial) };
    let sense = if action.is_some() { Sense::click() } else { Sense::hover() };
    let (mut area, response) = ui.allocate_exact_size(vec2(ui.available_width(), 57.0), sense);
    if !ui.is_rect_visible(area) { return false; }
    if action.is_some() {
        if response.hovered() {
            ui.painter().rect_filled(area, 3.0, Color32::from_white_alpha(25));
        }
        let tip = area.right_center() - vec2(4.0, 0.0);
        for y in [-5.0, 5.0] {
            ui.painter().line_segment([tip - vec2(5.0, y), tip], (2.0, GOLD));
        }
        area.max.x -= 19.0;
    }
    let mut icon = p.icon_path;
    let (mut name, amount) = caption(&req.kind, p);
    let mut custom = None;
    match &req.kind {
        Need::CraftedItem { key, .. } => {
            if let Some(res) = world.resources.find(key) {
                let item = world.resources.get(res);
                name.clone_from(&item.display_name);
                if item.meta.material_mask.intersects(MaterialMask(MaterialMask::HEALING_ITEM)) {
                    icon = "stonehearth/ui/game/bulletin/bulletin_dialog/delivery_quest_dialog/images/healing.png";
                } else {
                    custom = Some(tex.resource_icon(ui.ctx(), assets, res));
                }
            }
        }
        Need::JobLevel(job, _) if !job.is_combat() => icon = job.icon_path(),
        Need::NetWorth(_) => icon = "stonehearth/ui/game/bulletin/bulletin_dialog/delivery_quest_dialog/images/gold.png",
        _ => {}
    }
    if let Some(image) = custom.or_else(|| tex.get_or_load_icon(ui.ctx(), assets, icon)) {
        paint_icon_contain(ui.painter(), Rect::from_min_size(area.min, Vec2::splat(57.0)), &image, Color32::WHITE);
    }
    let measure = |text: &str, size: f32| ui.painter().layout_no_wrap(text.to_owned(), control_font(size), GOLD).size().x;
    let max_amount_w = (area.width() - 85.0).max(40.0) * 0.45;
    let raw_amount_w = measure(&amount, 20.0);
    let amount_size = if raw_amount_w > max_amount_w {
        (20.0 * (max_amount_w / raw_amount_w.max(1.0))).clamp(13.0, 20.0)
    } else {
        20.0
    };
    let amount_w = measure(&amount, amount_size);
    let name_left = area.left() + 65.0;
    let name_right = (area.right() - amount_w - 8.0).max(name_left + 16.0);
    let space = (name_right - name_left).max(1.0);
    let raw_name_w = measure(&name, 16.0);
    let name_size = if raw_name_w > space {
        (16.0 * (space / raw_name_w.max(1.0))).clamp(11.0, 16.0)
    } else {
        16.0
    };
    let name_clip = Rect::from_min_max(Pos2::new(name_left, area.top()), Pos2::new(name_right, area.bottom()));
    paint_outlined_text(
        &ui.painter().with_clip_rect(name_clip.intersect(ui.clip_rect())),
        Pos2::new(name_left, area.center().y),
        Align2::LEFT_CENTER,
        &name,
        control_font(name_size),
        GOLD,
        1.5,
    );
    paint_outlined_text(ui.painter(), area.right_center(), Align2::RIGHT_CENTER,
        &amount, control_font(amount_size), if p.met { GOLD } else { WARNING }, 1.5);
    let hint = match &req.kind {
        Need::CraftedItem { .. } if trial => lang::tr("ui.quest_dialogs.keep_when_have_finished"),
        Need::PreparedFood(_) if req.keep_items => lang::tr("ui.quest_dialogs.have_made_appointment_taken_account"),
        Need::PreparedFood(_) => lang::tr("ui.quest_dialogs.delivery_unoccupied_cuisine_city_based"),
        Need::OneOf(_) => lang::tr("ui.quest_dialogs.one_options_one_which_delivered"),
        Need::FineItems(_) => lang::tr("ui.quest_dialogs.have_completed_inventory_will_maintain"),
        _ if p.keep_items => lang::tr("ui.quest_dialogs.only_check_terms_hold_them"),
        _ => lang::tr("ui.quest_dialogs.less_required_quantity_delivery"),
    };
    let mut help = format!("{name}（{amount}）\n{hint}");
    let response = if let Some(action) = action {
        help.push_str(&format!("\n{action}"));
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else { response };
    let clicked = action.is_some() && crate::ui_build_designer::list_clicked(&response);
    response.on_hover_text(help);
    clicked
}

//查看缺项不提交任务，交付时再由模拟端复核可用库存。
pub(super) fn draw(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    state: &mut UiState, owner: u8, quest: &ActiveQuest, tool: &mut crate::ui::ToolMode, actions: &mut UiActions) {
    let (requirements, deadline) = match &quest.objective {
        QuestObjective::Deliver { requirements, deadline_hours, elapsed_hours } =>
            (requirements, deadline_hours.map(|limit| (limit - elapsed_hours).max(0.0))),
        QuestObjective::TownUpgradeTrial { requirements, .. } => (requirements, None),
        _ => return,
    };
    let submit_key = Id::new(("quest_submit", owner, quest.id));
    let pending = submit_pending(ctx, submit_key, world);
    let position = if state.show_workshop_panel {
        WindowPosition::RightOfDrag(crate::ui_workshop::workshop_width(world.ace_enabled()))
    } else { WindowPosition::CenteredDrag };
    fitted_area(ctx, "sh_active_quest_dialog", DELIVERY_SIZE, position, |ui, win| {
        paint_gui_window(ui.painter(), ctx, tex, assets, win, 1.0);
        let heading = Rect::from_min_size(win.min + vec2(14.0, 8.0), vec2(575.0, 46.0));
        let close = Rect::from_min_size(win.right_top() + vec2(-42.0, 13.0), Vec2::splat(26.0));
        paint_quest_title(ui.painter(), ctx, tex, assets, heading, close.left(), &lang::resolve_text(&quest.title), 26.0);
        if sh_close_button(ui, tex, close) {
            state.active_quest_id = None;
            actions.extra_sfx.push(SfxKind::BulletinPageUp);
            return;
        }
        let frame = Rect::from_min_size(win.min + vec2(21.0, 62.0), vec2(561.0, 430.0));
        if let Some(image) = tex.get_or_load_icon(ctx, assets, &format!("{IMAGES}/requirementBg.png")) {
            ui.painter().image(image.id(), frame, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        let content = Rect::from_min_size(frame.min + vec2(38.0, 30.0), vec2(484.0, 370.0));
        let (progress, ready) = world.quest_progress(owner, quest);
        let trial = matches!(quest.objective, QuestObjective::TownUpgradeTrial { .. });
        let mut selected = None;
        ui.push_id(quest.id, |ui| sh_scrolling_child(ui, content, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if !quest.description.is_empty() {
                ui.label(RichText::new(&lang::resolve_text(&quest.description)).size(16.0).color(Color32::WHITE));
                ui.add_space(25.0);
            }
            if let Some(rem) = deadline {
                ui.label(RichText::new(lang::trf("ui.quest_dialogs.s_still_one_left_game", &[format_args!("{rem:.1}")])).font(control_font(16.0))
                    .color(if rem < 5.0 { WARNING } else { GOLD }));
                ui.add_space(6.0);
            }
            if let Some(depot) = world.campaigns.quest_storage.get(&quest.id) {
                ui.horizontal_wrapped(|ui| {
                    if ui.button(format!("{} · {}", lang::tr("ace_depot"), depot.total())).clicked() {
                        actions.focus_pos = Some(depot.cell.as_vec3());
                        actions.clicked_ui = true;
                        state.active_quest_id = None;
                    }
                    let mut enabled = depot.enabled;
                    let changed = ui.checkbox(&mut enabled, lang::tr("ace_collect")).changed();
                    let empty = ui.add_enabled(depot.total() > 0, egui::Button::new(lang::tr("ace_unload"))).clicked();
                    if changed || empty {
                        actions.player_commands.push(PlayerCommand::QuestStorage { quest_id: quest.id, enabled, empty });
                        actions.clicked_ui = true;
                    }
                });
                ui.add_space(8.0);
            }
            for (i, (req, p)) in requirements.iter().zip(&progress).enumerate() {
                if let Some(depot) = world.campaigns.quest_storage.get(&quest.id) && depot.count(i) > 0 {
                    ui.colored_label(GOLD, format!("{}  {}", lang::tr("ace_stored"), depot.count(i)));
                }
                if row(ui, tex, assets, world, req, p, trial, pending) {
                    selected = Some((&req.kind, p));
                }
            }
        }));
        let message = submit_key.with(("requirement", world.world_seed));
        let now = ctx.input(|i| i.time);
        if let Some((kind, progress)) = selected {
            actions.clicked_ui = true;
            match links::follow(ctx, world, owner, kind, progress, trial, state, tool, actions) {
                Ok(()) => {
                    ctx.data_mut(|d| d.remove::<(f64, &'static str)>(message));
                    //连续点选缺项时只切换工坊配方，定位资源和打开其他面板仍收起清单。
                    if !state.show_workshop_panel {
                        state.active_quest_id = None;
                        return;
                    }
                }
                Err(reason) => ctx.data_mut(|d| d.insert_temp(message, (now + 4.0, reason))),
            }
        }
        if let Some((until, reason)) = ctx.data(|d| d.get_temp::<(f64, &'static str)>(message))
            && now < until {
            let gap = Rect::from_min_size(frame.left_bottom(), vec2(frame.width(), 28.0));
            crate::ui_hud::skin::fitted_caption(ui, gap, Align2::CENTER_CENTER, reason, 15.0, 12.0, GOLD);
        }
        let area = Rect::from_min_size(win.left_bottom() + vec2(29.0, -81.0), vec2(545.0, 50.0));
        sh_clipped_child(ui, area, |ui| {
            let mut handled = false;
            ui.horizontal(|ui| {
                let can_complete = ready && !pending;
                let done = ui.add_enabled_ui(can_complete, |ui| icon_skin_button(ui, tex, assets,
                    "stonehearth/ui/common/images/checkmark.png", &t("stonehearth.ui.game.bulletin.delivery_quest.complete"),
                    vec2(164.0, 50.0), false)).inner;
                if can_complete {
                    hover_sound(&done, actions);
                }
                if done.clicked() {
                    mark_submitted(ctx, submit_key, world);
                    actions.player_commands.push(PlayerCommand::CompleteQuest { quest_id: quest.id });
                    state.active_quest_id = None;
                    actions.clicked_ui = true;
                    handled = true;
                }
                if quest.can_abandon {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let can_abort = !pending && !handled;
                        let abort = ui.add_enabled_ui(can_abort, |ui| icon_skin_button(ui, tex, assets,
                            "stonehearth/ui/common/images/cross.png",
                            &t("stonehearth.ui.game.bulletin.delivery_quest.abandon"), vec2(164.0, 50.0), false)).inner;
                        if can_abort {
                            hover_sound(&abort, actions);
                        }
                        if abort.clicked() {
                            mark_submitted(ctx, submit_key, world);
                            actions.player_commands.push(PlayerCommand::AbandonQuest { quest_id: quest.id });
                            state.active_quest_id = None;
                            actions.clicked_ui = true;
                        }
                    });
                }
            });
        });
    });
}

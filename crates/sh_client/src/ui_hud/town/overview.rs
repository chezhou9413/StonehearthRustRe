use sh_assets::i18n as lang;
use super::{GOLD, skin};
use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::control_font;
use egui::{Align2, Color32, Rect, RichText, Sense, TextWrapMode, Ui, Vec2, vec2};
use sh_assets::AssetDatabase;
use sh_sim::{GameWorld, PlayerCommand, WeatherKind, survival::DAILY_REPORT_HOURS as REPORT_HOURS};

mod growth;

const OK: Color32 = Color32::from_rgb(161, 226, 115);
const WARN: Color32 = Color32::from_rgb(255, 168, 102);

//把每日审核的游戏时间转换为时分。
fn clock(hour: f32) -> String {
    let minutes = (hour * 60.0).round() as u32;
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

//把净值与食物两项缺口格式化为单句说明，便于窄窗口换行。
fn gap_summary(worth_gap: u32, food_gap: u32) -> String {
    match (worth_gap > 0, food_gap > 0) {
        (true, true) => lang::trf("ui.hud.net_urban_value_difference_poor", &[format_args!("{worth_gap}"), format_args!("{food_gap}")]),
        (true, false) => lang::trf("ui.hud.net_urban_value_difference_food", &[format_args!("{worth_gap}")]),
        (false, true) => lang::trf("ui.hud.poor_food_net_urban_value", &[format_args!("{food_gap}")]),
        (false, false) => lang::tr("ui.hud.urban_net_values_food_have").to_string(),
    }
}

//切换到城镇库存页并筛选食物分类。
fn open_food_inventory(state: &mut UiState, actions: &mut UiActions) {
    state.town_tab = 1;
    state.town_inv_filter = 3;
    state.town_inv_search.clear();
    actions.small_click = true;
    actions.clicked_ui = true;
}

//把实际口粮概览格式化为简短口粮行、配色和悬停说明。
fn food_ration_view(
    food: sh_sim::survival::FoodOutlook,
) -> (String, Color32, String) {
    let sh_sim::survival::FoodOutlook {
        residents, portions, camp, expiring, hungry, hungry_seeking, hungry_dining, days, regions, inaccessible, ..
    } = food;
    let hungry_active = hungry_seeking + hungry_dining;
    let hungry_waiting = hungry - hungry_active;
    let supply = match days {
        None => lang::tr("ui.hud.one_s_eating").to_string(),
        Some(_) if portions == 0 => lang::tr("ui.hud.s_nothing_left_eat").to_string(),
        Some(d) if regions > 1 && d < 0.1 => lang::tr("ui.hud.most_food_deficit_area_enough").to_string(),
        Some(d) if regions > 1 => lang::trf("ui.hud.most_food_deficit_area_about", &[format_args!("{d:.1}")]),
        Some(d) if d < 0.1 => lang::tr("ui.hud.less_than_days").to_string(),
        Some(d) => lang::trf("ui.hud.s_enough_days", &[format_args!("{d:.1}")]),
    };
    let mut line = lang::trf("ui.hud.available_rations_grandpa", &[format_args!("{portions}"), format_args!("{supply}")]);
    if hungry > 0 {
        line.push_str(&lang::trf("ui.hud.hunger", &[format_args!("{hungry}")]));
        if hungry_waiting > 0 {
            line.push_str(&lang::trf("ui.hud.we_haven_t_eaten_yet", &[format_args!("{hungry_waiting}")]));
        } else {
            line.push_str(lang::tr("ui.hud.they_re_all_picking_up"));
        }
    }
    if expiring > 0 {
        line.push_str(&lang::trf("ui.hud.i_m_my_way", &[format_args!("{expiring}")]));
    }
    let color = if hungry_waiting > 0 || (residents > 0 && portions == 0) || days.is_some_and(|d| d < 1.0) {
        WARN
    } else if days.is_some_and(|d| d >= 2.0) && expiring == 0 && hungry == 0 {
        OK
    } else {
        Color32::from_rgb(214, 198, 170)
    };
    let mut access = String::new();
    if inaccessible > 0 {
        access.push_str(&lang::trf("ui.hud.s_more_one_able_arrive", &[format_args!("{inaccessible}")]));
    }
    if regions > 1 {
        access.push_str(lang::tr("ui.hud.multiple_areas_residential_subdivision_number"));
    }
    let tip = lang::trf("ui.hud.food_requirements_people_which_hunger", &[format_args!("{residents}"),
            format_args!("{hungry}"),
            format_args!("{hungry_waiting}"),
            format_args!("{hungry_seeking}"),
            format_args!("{hungry_dining}"),
            format_args!("{portions}"),
            format_args!("{camp}"),
            format_args!("{expiring}"),
            format_args!("{access}"),
            format_args!("{supply}")]);
    (line, color, tip)
}

//展示与每日审核同源的分项分数、招募缺口、人口上限与阻塞原因。
pub(super) fn draw(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, state: &mut UiState,
    owner: u8, actions: &mut UiActions,
) {
    ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
    let town = world.town(owner);
    growth::draw(ui, tex, assets, world, state, owner, actions);
    let report = world.live_immigration_preview(owner);
    let daily = town.daily_report.as_ref();
    let scores = town.scores;
    let t = sh_assets::i18n::t;
    let (pop_used, pop_limit) = world.immigration_capacity(owner);
    let away = pop_used - report.town_size;
    let pop_full = pop_used >= pop_limit;
    let camp_placed = world.players.iter().any(|p| p.player_id == owner && p.is_camp_placed);
    let day = world.calendar.total_day();
    let hour = world.calendar.hour_f32();
    let worth_gap = report.net_worth_target.saturating_sub(report.net_worth);
    let food_gap = report.food_target.saturating_sub(report.food_available);
    let met_or = |gap| if gap == 0 { lang::tr("ui.hud.satisfactory").to_string() } else { lang::trf("ui.hud.s_good", &[format_args!("{gap}")]) };
    let bonus_tip = if report.hearth_bonus > 0 {
        lang::trf("ui.hud.basis_fire", &[format_args!("{}", scores.net_worth()), format_args!("{}", report.hearth_bonus)])
    } else {
        lang::tr("ui.hud.fire_only_effective_immigration_clearance").to_string()
    };
    let worth_tip = lang::trf("ui.hud.total_value_inventories_constructed_components", &[format_args!("{bonus_tip}"),
        format_args!("{}", report.net_worth),
        format_args!("{}", report.net_worth_target),
        format_args!("{}", met_or(worth_gap))]);
    let inv_tip = lang::trf("ui.hud.enter_net_urban_value_contains", &[format_args!("{}", scores.items), format_args!("{}", town.inventory_capacity())]);
    let food_tip = lang::trf("ui.hud.daily_immigration_check_independent_counting", &[format_args!("{}", report.food_available),
                            format_args!("{}", report.food_target),
                            format_args!("{}", met_or(food_gap))]);
    let (ration_line, ration_color, ration_tip) = food_ration_view(super::food_outlook(ui, world, owner));
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let w = ui.available_width().max(1.0);
        let narrow = w < 560.0;
        for (icon, label, value, goal, tip) in [
            ("net_worth", lang::tr("ui.hud.net_urban_value"), scores.net_worth(), Some(report.net_worth_target), worth_tip.as_str()),
            ("inventory", lang::tr("ui.hud.inventory_2"), scores.inventory.floor() as u32, None, inv_tip.as_str()),
            ("buildings", lang::tr("ui.hud.buildings"), scores.buildings, None, lang::tr("ui.hud.enter_net_urban_value_floors")),
            ("agriculture", lang::tr("ui.hud.agriculture"), scores.agriculture, None, lang::tr("ui.hud.enter_net_urban_value_value")),
            ("edibles", lang::tr("ui.hud.food"), report.food_available, Some(report.food_target), food_tip.as_str()),
            ("military", lang::tr("ui.hud.military_forces"), world.town_military_strength(owner), None, lang::tr("ui.hud.do_take_part_daily_immigration")),
        ] {
            let sub = matches!(icon, "inventory" | "buildings" | "agriculture");
            let is_food = icon == "edibles";
            let indent = if sub { if narrow { 24.0 } else { 46.0 } } else { 6.0 };
            let size = if sub { if narrow { 18.0 } else { 20.0 } } else if narrow { 20.0 } else { 22.0 };
            let icon_w = if narrow { 34.0 } else { 40.0 };
            let sense = if is_food { Sense::click() } else { Sense::hover() };
            let (row, response) = ui.allocate_exact_size(vec2(w, if sub { 43.0 } else { 53.0 }), sense);
            let section = |left, width: f32| Rect::from_min_size(row.min + vec2(left, 0.0), vec2(width.max(1.0), row.height()));
            let slot = section(indent, icon_w);
            if let Some(img) = tex.get_or_load_icon(ui.ctx(), assets, &format!("stonehearth/ui/game/town/images/{icon}_icon.png")) {
                skin::icon(ui, &img, Rect::from_center_size(slot.center(), Vec2::splat(if sub { 30.0 } else { icon_w })), Color32::WHITE);
            }
            let label_x = indent + icon_w + 8.0;
            let val_x = if narrow { (w - 92.0).max(label_x + 48.0) } else { (w * 0.37).clamp(215.0, 270.0) };
            let val_w = if narrow { (w - val_x - 4.0).max(1.0) } else { 96.0 };
            skin::caption(ui, section(label_x, val_x - label_x - 6.0), Align2::LEFT_CENTER, label, size, Color32::from_rgb(233, 198, 147));
            let val_align = if narrow { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
            skin::caption(ui, section(val_x, val_w), val_align, &value.to_string(), size, GOLD);
            let goal_info = goal.map(|target| {
                let effective = if icon == "net_worth" { report.net_worth } else { value };
                if effective >= target { (lang::trf("ui.hud.objective_satisfactory", &[format_args!("{target}")]), OK) }
                else { (lang::trf("ui.hud.objective_s_good", &[format_args!("{target}"), format_args!("{}", target - effective)]), WARN) }
            });
            let goal_x = val_x + val_w + 8.0;
            let goal_w = (w - goal_x - 4.0).max(0.0);
            let inline = !narrow && goal_info.as_ref().is_some_and(|(txt, col)| {
                ui.painter().layout_no_wrap(txt.clone(), control_font(17.0), *col).size().x <= goal_w
            });
            if inline && let Some((text, color)) = &goal_info {
                skin::caption(ui, section(goal_x, goal_w), Align2::LEFT_CENTER, text, 17.0, *color);
            }
            let response = response.on_hover_text(tip);
            if is_food && response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                open_food_inventory(state, actions);
            }
            if !inline && let Some((text, color)) = goal_info {
                ui.indent(("goal", icon), |ui| {
                    let mut goal_label = egui::Label::new(RichText::new(text).size(15.0).color(color)).wrap();
                    if is_food {
                        goal_label = goal_label.sense(Sense::click());
                    }
                    let goal_resp = ui.add(goal_label).on_hover_text(tip);
                    if is_food && goal_resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        open_food_inventory(state, actions);
                    }
                });
                ui.add_space(4.0);
            }
            if is_food {
                ui.indent("food_outlook", |ui| {
                    let ration = ui
                        .add(
                            egui::Label::new(RichText::new(ration_line.as_str()).size(15.0).color(ration_color))
                                .wrap()
                                .sense(Sense::click()),
                        )
                        .on_hover_text(ration_tip.as_str())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if ration.clicked() {
                        open_food_inventory(state, actions);
                    }
                });
                ui.add_space(4.0);
            }
        }
    });
    //按每日审核的落营、人数上限、发报结果与风暴判定输出可读结论。
    let daily_active = daily.filter(|r| r.pending_decision && r.date.total_day() == day && REPORT_HOURS.contains(&hour));
    let start = clock(REPORT_HOURS.start);
    let end = clock(REPORT_HOURS.end);
    let gaps = gap_summary(worth_gap, food_gap);
    let (status_color, status_text) = if !camp_placed {
        (WARN, lang::trf("ui.hud.we_ll_every_day_after", &[format_args!("{start}")]))
    } else if pop_full {
        (WARN, lang::tr("ui.hud.hearthlings_have_reached_ceiling_temporarily").to_owned())
    } else if let Some(d) = daily_active {
        if d.all_met() {
            (OK, lang::trf("ui.hud.today_s_review_completed_before", &[format_args!("{end}")]))
        } else {
            let missing = gap_summary(d.net_worth_target.saturating_sub(d.net_worth), d.food_target.saturating_sub(d.food_available));
            (WARN, lang::trf("ui.hud.during_audit_now_tomorrow_reapproval", &[format_args!("{missing}"), format_args!("{gaps}"), format_args!("{start}")]))
        }
    } else if let Some(d) = daily.filter(|r| !r.pending_decision && r.date.total_day() == day) {
        let done = if d.admitted_id.is_some() { lang::tr("ui.hud.new_hearthlings_have_admitted_today") } else { lang::tr("ui.hud.audit_over_today") };
        (if report.all_met() { OK } else { WARN }, lang::trf("ui.hud.now_tomorrow_reapproval", &[format_args!("{done}"), format_args!("{gaps}"), format_args!("{start}")]))
    } else if world.weather == WeatherKind::Titanstorm {
        (WARN, lang::trf("ui.hud.immigration_suspended_during_storm_titan", &[format_args!("{gaps}")]))
    } else {
        let timing = if hour >= REPORT_HOURS.end || town.last_daily_report_day >= day {
            lang::trf("ui.hud.tomorrow_audit", &[format_args!("{start}")])
        } else if hour < REPORT_HOURS.start { lang::trf("ui.hud.today_audit", &[format_args!("{start}")]) }
        else { lang::tr("ui.hud.waiting_today_s_review").to_owned() };
        (if report.all_met() { OK } else { WARN }, format!("{gaps}，{timing}。"))
    };
    ui.add_space(4.0);
    ui.group(|ui| {
        ui.set_width(ui.available_width().max(1.0));
        let away_note = if away > 0 { lang::trf("ui.hud.s_outsider_hearthlings", &[format_args!("{away}")]) } else { String::new() };
        ui.colored_label(GOLD, lang::trf("ui.hud.next_time_hearthlings_join_us", &[format_args!("{pop_used}"), format_args!("{pop_limit}"), format_args!("{away_note}")]));
        ui.colored_label(status_color, status_text);
        if report.hearth_bonus > 0 {
            ui.colored_label(GOLD, lang::trf("ui.hud.fire_provided_additional_net_value", &[format_args!("{}", report.hearth_bonus), format_args!("{}", report.net_worth)]));
        }
    });
    ui.add_space(5.0);
    ui.horizontal_wrapped(|ui| {
        let imm_ready = world.town(owner).daily_report.as_ref().is_some_and(|r| r.pending_decision);
        let imm_lbl = if imm_ready {
            lang::tr("ui.hud.daily_news_consulted").to_string()
        } else if world.town(owner).daily_report.is_some() {
            t("ui.town.daily_report")
        } else {
            lang::trf("ui.hud.preview", &[format_args!("{}", t("ui.town.daily_report"))])
        };
        if crate::ui_game_skin::skin_button(ui, tex, assets, &imm_lbl, Vec2::new(160.0, 34.0), imm_ready).clicked() {
            if let Some(b) = world.bulletins.iter().find(|b| b.kind == sh_sim::BulletinKind::Immigration && b.visible_for(owner)) {
                state.open_bulletin(b, world, owner, actions);
            } else {
                state.open_immigration(world, owner);
                actions.extra_sfx.push(crate::audio::SfxKind::BulletinPopup);
            }
        }
        if let Some(stall) = world.furniture.iter().filter(|f| f.owner == owner && f.built && f.is_market_stall() && !world.managed_stall(f))
            .min_by(|a, b| a.stall_cooldown_hours.total_cmp(&b.stall_cooldown_hours))
        {
            let open = world.trader_calls_open(owner);
            let ready = open && stall.stall_cooldown_hours <= 0.0 && world.weather != sh_sim::WeatherKind::Titanstorm;
            let label = if ready { t("ui.town.summon_trader") }
                else if world.weather == sh_sim::WeatherKind::Titanstorm { lang::tr("ui.hud.timeout_storm").to_owned() }
                else if !open { lang::tr("ui.hud.wait_commercial_open").to_owned() }
                else { lang::trf("ui.hud.cool_h", &[format_args!("{:.1}", stall.stall_cooldown_hours)]) };
            if crate::ui_game_skin::skin_button(ui, tex, assets, &label, Vec2::new(124.0, 34.0), ready).clicked() && ready {
                actions.player_commands.push(PlayerCommand::SummonTrader { stall_id: stall.id });
                actions.clicked_ui = true;
            }
        }
        let city = &world.town(owner).town_progression;
        for (workers, name) in [(false, lang::tr("ui.hud.call_allies")), (true, lang::tr("ui.hud.call_workers"))] {
            let Some(minutes) = world.ally_cooldown(owner, workers) else { continue };
            let label = if minutes == 0 { name.to_owned() } else { lang::trf("ui.hud.time_min", &[format_args!("{name}"), format_args!("{}", minutes / 60), format_args!("{}", minutes % 60)]) };
            if crate::ui_game_skin::skin_button(ui, tex, assets, &label, Vec2::new(170.0, 34.0), minutes == 0).clicked() && minutes == 0 {
                actions.player_commands.push(PlayerCommand::SummonAllies { workers });
                actions.clicked_ui = true;
            }
        }
        if city.tier2_hearth == Some(2) {
            let abandon = city.glory_wave.is_some();
            let label = if abandon { lang::tr("ui.hud.abandon_glory_challenge").to_string() } else { lang::trf("ui.hud.glory_challenge_i_don_t", &[format_args!("{}", city.glory_level)]) };
            if city.glory_level <= 511 && crate::ui_game_skin::skin_button(ui, tex, assets, &label, Vec2::new(168.0, 34.0), abandon).clicked() {
                actions.player_commands.push(PlayerCommand::GloryChallenge { abandon });
                actions.clicked_ui = true;
            }
        }
        if let Some(wait) = world.reembark_wait(owner) {
            if wait > 0.0 {
                ui.label(lang::trf("ui.hud.we_ll_have_wait_till", &[format_args!("{:.0}", wait.ceil())]));
            } else if let Some(b) = world.reembark_notice(owner) {
                let label = if b.portrait_path.is_some() { &lang::resolve_text(&b.title) } else { lang::tr("ui.hud.set_up_expeditions") };
                if crate::ui_game_skin::skin_button(ui, tex, assets, label, Vec2::new(146.0, 34.0), false).clicked() {
                    state.open_bulletin(b, world, owner, actions);
                }
            }
        }
    });
    for trader in world.traders.iter().filter(|t| t.owner == owner && t.remaining_hours > 0.0) {
        ui.horizontal_wrapped(|ui| {
            if crate::ui_game_skin::skin_button(ui, tex, assets, lang::tr("ui.hud.visits_business_teams"), Vec2::new(114.0, 34.0), false).clicked() {
                if let Some(b) = world.bulletins.iter().find(|b| {
                    b.kind == sh_sim::BulletinKind::Shop && b.ref_id == Some(trader.id) && b.visible_for(owner)
                }) {
                    state.open_bulletin(b, world, owner, actions);
                    state.show_town_panel = false;
                }
            }
            if trader.opened {
                ui.label(lang::trf("ui.hud.dealing", &[format_args!("{}", trader.shop_name)]));
            } else {
                ui.label(lang::trf("ui.hud.still_staying_hours", &[format_args!("{}", trader.shop_name), format_args!("{:.1}", trader.remaining_hours)]));
            }
        });
    }
    if let Some(crew) = &state.reembark_recovery {
        ui.horizontal_wrapped(|ui| {
            let button = crate::ui_game_skin::skin_button(ui, tex, assets, lang::tr("ui.hud.completing_expedition_archives"), Vec2::new(150.0, 34.0), false);
            crate::ui_game_skin::hover_sound(&button, actions);
            if button.on_hover_text(lang::tr("ui.hud.just_keep_teams_have_dispatched")).clicked() {
                actions.recover_reembark = true;
                actions.clicked_ui = true;
            }
            ui.colored_label(GOLD, lang::trf("ui.hud.fellas", &[format_args!("{}", crew.origin_town), format_args!("{}", crew.citizens.len())]));
        });
    }
    if let Some(result) = &state.reembark_feedback {
        match result {
            Ok(message) => ui.colored_label(OK, message),
            Err(message) => ui.colored_label(WARN, message),
        };
    }
    ui.label(lang::trf("ui.hud.city_s_gold_coin_quality", &[format_args!("{}", world.shop_gold(owner))]));
    let rules = world.resources.tonics();
    let avail = world.available_resource_counts(owner);
    if rules.items.iter().any(|t| avail[t.item.0 as usize] > 0) {
        ui.add_space(6.0);
        ui.label(egui::RichText::new(lang::tr("ui.hud.herbal_pharmacist_s_city_wide")).strong());
        ui.horizontal_wrapped(|ui| {
            for tonic in &rules.items {
                let count = avail[tonic.item.0 as usize];
                if count == 0 { continue; }
                let def = world.resources.get(tonic.item);
                let label = format!("{} ×{count}", def.display_name);
                let button = crate::ui_game_skin::skin_button(ui, tex, assets, &label, Vec2::new(205.0, 36.0), false);
                if button.on_hover_text(crate::ui_hud::tonics::description(rules, tonic)).clicked() {
                    actions.player_commands.push(PlayerCommand::UseTownTonic {
                        item_key: def.key.clone(), source: sh_sim::TonicSource::Town,
                    });
                    actions.clicked_ui = true;
                }
            }
        });
    }
}

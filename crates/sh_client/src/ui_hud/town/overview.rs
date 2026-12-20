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
        (true, true) => format!("城镇净值差 {worth_gap}、食物差 {food_gap}"),
        (true, false) => format!("城镇净值差 {worth_gap}，食物已满足"),
        (false, true) => format!("食物差 {food_gap}，城镇净值已满足"),
        (false, false) => "城镇净值与食物均已满足".to_string(),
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
        None => "无人用餐".to_string(),
        Some(_) if portions == 0 => "暂无余粮".to_string(),
        Some(d) if regions > 1 && d < 0.1 => "最缺粮区域不足 0.1 天".to_string(),
        Some(d) if regions > 1 => format!("最缺粮区域约够 {d:.1} 天"),
        Some(d) if d < 0.1 => "不足 0.1 天".to_string(),
        Some(d) => format!("约够 {d:.1} 天"),
    };
    let mut line = format!("可用口粮 {portions} 份 · {supply}");
    if hungry > 0 {
        line.push_str(&format!(" · {hungry} 人饥饿"));
        if hungry_waiting > 0 {
            line.push_str(&format!("（{hungry_waiting} 人尚未取餐）"));
        } else {
            line.push_str("（都在取餐或用餐）");
        }
    }
    if expiring > 0 {
        line.push_str(&format!(" · {expiring} 份临期"));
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
        access.push_str(&format!("另有 {inaccessible} 份暂时无人能到达，未计入可用口粮。\n"));
    }
    if regions > 1 {
        access.push_str("居民分处多个区域，天数按最先缺粮的区域估算。\n");
    }
    let tip = format!(
        "需用餐 {residents} 人，其中 {hungry} 人饥饿\n尚未取餐 {hungry_waiting} 人 · 取餐或分餐 {hungry_seeking} 人 · 端餐或进食 {hungry_dining} 人\n可用口粮 {portions} 份，含营地 {camp} 份。未来一天内有 {expiring} 份到期。\n{access}{supply}。按当前消耗速度和临期优先估算，已扣除到期前吃不完的部分。实际天数还受通路、口味和座位影响。\n点击打开食物库存。",
    );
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
    let met_or = |gap| if gap == 0 { "已满足".to_string() } else { format!("还差 {gap}") };
    let bonus_tip = if report.hearth_bonus > 0 {
        format!("基础 {} + 炉火 {}，", scores.net_worth(), report.hearth_bonus)
    } else {
        "炉火加成仅在移民审核时生效。".to_string()
    };
    let worth_tip = format!("库存、已建构件和农牧业的价值总和。{bonus_tip}当前审核净值 {} / 目标 {}（{}）。",
        report.net_worth, report.net_worth_target, met_or(worth_gap));
    let inv_tip = format!("计入城镇净值。包含金币、成品与已放置的家具，基础原料不计价，食物单独计算。当前物品件数 {}/{}。",
        scores.items, town.inventory_capacity());
    let food_tip = format!("每日移民审核独立考核项（不计入城镇净值）。食物按每件的品质和价值计分，容器吃空后扣除。当前 {} / 目标 {}（{}）。点击打开食物库存。",
        report.food_available, report.food_target, met_or(food_gap));
    let (ration_line, ration_color, ration_tip) = food_ration_view(super::food_outlook(ui, world, owner));
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let w = ui.available_width().max(1.0);
        let narrow = w < 560.0;
        for (icon, label, value, goal, tip) in [
            ("net_worth", "城镇净值", scores.net_worth(), Some(report.net_worth_target), worth_tip.as_str()),
            ("inventory", "库存", scores.inventory.floor() as u32, None, inv_tip.as_str()),
            ("buildings", "建筑物", scores.buildings, None, "计入城镇净值。地板、墙和屋面按各构件已建成的格数分别计分，脚手架不计入。"),
            ("agriculture", "农牧业", scores.agriculture, None, "计入城镇净值。田里作物和牧场动物的价值，随收割、繁殖和成长变化。"),
            ("edibles", "食物", report.food_available, Some(report.food_target), food_tip.as_str()),
            ("military", "军事力量", world.town_military_strength(owner), None, "合计本城居民的职业能力和身上装备提供的军事力量。不参与每日移民审核。"),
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
                if effective >= target { (format!("目标 {target} · 已满足"), OK) }
                else { (format!("目标 {target} · 还差 {}", target - effective), WARN) }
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
        (WARN, format!("落营后才参与每日 {start} 的移民审核。"))
    } else if pop_full {
        (WARN, "居民已达上限，暂时无法接纳新居民。".to_owned())
    } else if let Some(d) = daily_active {
        if d.all_met() {
            (OK, format!("今日审核已达标，可在 {end} 前打开每日新闻接纳新居民。"))
        } else {
            let missing = gap_summary(d.net_worth_target.saturating_sub(d.net_worth), d.food_target.saturating_sub(d.food_available));
            (WARN, format!("审核时{missing}。现在{gaps}，明日 {start} 重新审核。"))
        }
    } else if let Some(d) = daily.filter(|r| !r.pending_decision && r.date.total_day() == day) {
        let done = if d.admitted_id.is_some() { "今日已接纳新居民" } else { "今日审核已结束" };
        (if report.all_met() { OK } else { WARN }, format!("{done}。现在{gaps}，明日 {start} 重新审核。"))
    } else if world.weather == WeatherKind::Titanstorm {
        (WARN, format!("泰坦风暴期间暂停移民审核。现在{gaps}。"))
    } else {
        let timing = if hour >= REPORT_HOURS.end || town.last_daily_report_day >= day {
            format!("明日 {start} 审核")
        } else if hour < REPORT_HOURS.start { format!("今日 {start} 审核") }
        else { "等待今日审核结果".to_owned() };
        (if report.all_met() { OK } else { WARN }, format!("{gaps}，{timing}。"))
    };
    ui.add_space(4.0);
    ui.group(|ui| {
        ui.set_width(ui.available_width().max(1.0));
        let away_note = if away > 0 { format!("（含外派 {away} 名）") } else { String::new() };
        ui.colored_label(GOLD, format!("下次居民加入 · 居民名额 {pop_used}/{pop_limit}{away_note}"));
        ui.colored_label(status_color, status_text);
        if report.hearth_bonus > 0 {
            ui.colored_label(GOLD, format!("炉火为本次移民审核提供额外净值 +{}，合计 {}", report.hearth_bonus, report.net_worth));
        }
    });
    ui.add_space(5.0);
    ui.horizontal_wrapped(|ui| {
        let imm_ready = world.town(owner).daily_report.as_ref().is_some_and(|r| r.pending_decision);
        let imm_lbl = if imm_ready {
            "每日新闻待查阅".to_string()
        } else if world.town(owner).daily_report.is_some() {
            t("ui.town.daily_report")
        } else {
            format!("{} (预览)", t("ui.town.daily_report"))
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
                else if world.weather == sh_sim::WeatherKind::Titanstorm { "风暴中暂停".to_owned() }
                else if !open { "等待商路开通".to_owned() }
                else { format!("冷却 {:.1}h", stall.stall_cooldown_hours) };
            if crate::ui_game_skin::skin_button(ui, tex, assets, &label, Vec2::new(124.0, 34.0), ready).clicked() && ready {
                actions.player_commands.push(PlayerCommand::SummonTrader { stall_id: stall.id });
                actions.clicked_ui = true;
            }
        }
        let city = &world.town(owner).town_progression;
        for (workers, name) in [(false, "召唤盟军"), (true, "召唤工人")] {
            let Some(minutes) = world.ally_cooldown(owner, workers) else { continue };
            let label = if minutes == 0 { name.to_owned() } else { format!("{name} {}时{}分", minutes / 60, minutes % 60) };
            if crate::ui_game_skin::skin_button(ui, tex, assets, &label, Vec2::new(170.0, 34.0), minutes == 0).clicked() && minutes == 0 {
                actions.player_commands.push(PlayerCommand::SummonAllies { workers });
                actions.clicked_ui = true;
            }
        }
        if city.tier2_hearth == Some(2) {
            let abandon = city.glory_wave.is_some();
            let label = if abandon { "放弃荣耀挑战".to_string() } else { format!("荣耀挑战 · 第 {} 级", city.glory_level) };
            if city.glory_level <= 511 && crate::ui_game_skin::skin_button(ui, tex, assets, &label, Vec2::new(168.0, 34.0), abandon).clicked() {
                actions.player_commands.push(PlayerCommand::GloryChallenge { abandon });
                actions.clicked_ui = true;
            }
        }
        if let Some(wait) = world.reembark_wait(owner) {
            if wait > 0.0 {
                ui.label(format!("距再出发邀请还有 {:.0} 小时", wait.ceil()));
            } else if let Some(b) = world.reembark_notice(owner) {
                let label = if b.portrait_path.is_some() { &b.title } else { "组建远征队" };
                if crate::ui_game_skin::skin_button(ui, tex, assets, label, Vec2::new(146.0, 34.0), false).clicked() {
                    state.open_bulletin(b, world, owner, actions);
                }
            }
        }
    });
    for trader in world.traders.iter().filter(|t| t.owner == owner && t.remaining_hours > 0.0) {
        ui.horizontal_wrapped(|ui| {
            if crate::ui_game_skin::skin_button(ui, tex, assets, "访问商队", Vec2::new(114.0, 34.0), false).clicked() {
                if let Some(b) = world.bulletins.iter().find(|b| {
                    b.kind == sh_sim::BulletinKind::Shop && b.ref_id == Some(trader.id) && b.visible_for(owner)
                }) {
                    state.open_bulletin(b, world, owner, actions);
                    state.show_town_panel = false;
                }
            }
            if trader.opened {
                ui.label(format!("{}　交易中", trader.shop_name));
            } else {
                ui.label(format!("{}　还停留 {:.1} 小时", trader.shop_name, trader.remaining_hours));
            }
        });
    }
    if let Some(crew) = &state.reembark_recovery {
        ui.horizontal_wrapped(|ui| {
            let button = crate::ui_game_skin::skin_button(ui, tex, assets, "补存远征档案", Vec2::new(150.0, 34.0), false);
            crate::ui_game_skin::hover_sound(&button, actions);
            if button.on_hover_text("只保存已派出的队伍，不会重复派人或扣货。").clicked() {
                actions.recover_reembark = true;
                actions.clicked_ui = true;
            }
            ui.colored_label(GOLD, format!("{} · {} 名队员", crew.origin_town, crew.citizens.len()));
        });
    }
    if let Some(result) = &state.reembark_feedback {
        match result {
            Ok(message) => ui.colored_label(OK, message),
            Err(message) => ui.colored_label(WARN, message),
        };
    }
    ui.label(format!("本城金币 {}  ·  可在库存页查看物品品质和可用数量", world.shop_gold(owner)));
    let rules = world.resources.tonics();
    let avail = world.available_resource_counts(owner);
    if rules.items.iter().any(|t| avail[t.item.0 as usize] > 0) {
        ui.add_space(6.0);
        ui.label(egui::RichText::new("草药师全城补剂 · 每次使用一瓶，同类补剂刷新时长").strong());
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

mod boss;
pub(crate) mod titan;

use egui::{Align2, Area, Color32, Context, Id, Order, Pos2, Rect, Sense, Vec2};
use sh_assets::{AssetDatabase, palette::Season};
use sh_sim::{GameWorld, PlayerCommand, WeatherKind};

use crate::renderer::RenderStats;
use crate::ui::{ToolMode, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{WindowPosition, control_font, game_modal, skin_button};
use crate::ui_shell_kit::paint_outlined_text;

const ALERT_WIDTH: f32 = 470.0;

//绘制日月钟、首领血条和警戒横幅，返回中央工具区需要避开的顶部高度。
#[allow(clippy::too_many_arguments)]
pub fn draw_status_bar(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    world: &GameWorld,
    state: &mut UiState,
    tool: &mut ToolMode,
    performance: Option<(f32, RenderStats)>,
    top: f32,
    actions: &mut UiActions,
) -> f32 {
    let screen = ctx.screen_rect();
    let corner = screen.right_top();
    let alert = world.town(world.viewer).town_alert;
    let mut health = None;
    let pos = corner + Vec2::new(-118.0, 10.0);
    Area::new(Id::new("calendar_clock"))
        .fixed_pos(pos)
        .movable(false)
        .constrain(false)
        .fade_in(false)
        .order(Order::Background)
        .show(ctx, |ui| {
            let (bounds, response) = ui.allocate_exact_size(Vec2::new(107.0, 110.0), Sense::click());
            let rect = Rect::from_min_size(bounds.min, Vec2::new(107.0, 105.0));
            let uv = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
            let hour = world.calendar.hour.floor() as i32;
            let (body, ray) = if (6..22).contains(&hour) {
                ("sun", 22 - hour)
            } else {
                ("moon", (6 - hour).rem_euclid(24))
            };
            let ray_path = format!("stonehearth/ui/game/clock_widget/images/{body}_rays_{ray}.png");
            let body_path = format!("stonehearth/ui/game/clock_widget/images/{body}.png");
            if world.campaigns.titan.owner.is_some() {
                health = Some(state.storm_meter.draw(ctx, ui.painter(), tex, assets, world, top));
                if let Some(icon) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/game/titanstorm/images/titan.png") {
                    ui.painter().image(icon.id(), rect, uv, Color32::WHITE);
                }
            } else {
                state.storm_meter = Default::default();
                health = boss::draw(ctx, ui.painter(), tex, assets, world, top, alert);
                for path in [&ray_path, &body_path] {
                    if let Some(icon) = tex.get_or_load_icon(ctx, assets, path) {
                        ui.painter().image(icon.id(), rect, uv, Color32::WHITE);
                        if response.hovered() {
                            ui.painter().image(icon.id(), rect, uv, Color32::from_additive_luminance(51));
                        }
                    }
                }
            }
            if response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(world.calendar.formatted_clock())
                .clicked()
            {
                state.activate_tool(tool, ToolMode::Select);
                state.show_esc_menu = true;
                actions.opened_menu = true;
            }
        });

    //凌晨换天前，第一条预报仍属于今天。
    let forecast_days = if world.calendar.hour < sh_sim::calendar::WEATHER_HOUR {
        ["今天", "明天", "后天"]
    } else {
        ["明天", "后天", "大后天"]
    };
    Area::new(Id::new("calendar_weather"))
        .fixed_pos(corner + Vec2::new(-118.0, 118.0))
        .movable(false)
        .constrain(false)
        .fade_in(false)
        .order(Order::Background)
        .show(ctx, |ui| {
            let (strip, _) = ui.allocate_exact_size(Vec2::new(107.0, 43.0), Sense::hover());
            crate::ui_hud::skin::border(
                ui, tex, assets, "stonehearth/ui/root/css/images/gui/button_blue.png", strip,
                [5.0, 5.0, 9.0, 5.0],
            );
            let days = [world.weather, world.weather_forecast[0], world.weather_forecast[1]];
            for (i, weather) in days.into_iter().enumerate() {
                let rect = Rect::from_min_size(strip.min + egui::vec2(5.0 + i as f32 * 33.0, 5.0), Vec2::splat(32.0));
                let definition = world.forecast_definition(i);
                if let Some(icon) = tex.get_or_load_icon(ctx, assets, &definition.icon) {
                    let uv = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
                    let tint = Color32::from_white_alpha(if i == 0 { 255 } else { 128 });
                    ui.painter().image(icon.id(), rect, uv, tint);
                }
                let day = if i == 0 { "当前" } else { forecast_days[i - 1] };
                ui.interact(rect, ui.id().with(i), Sense::hover()).on_hover_ui(|ui| {
                    let name = definition.label.clone().unwrap_or_else(|| weather.localized_label());
                    ui.strong(format!("{day} · {name}"));
                    ui.label(format!("天气影响下的生长速度 {:.0}%", definition.growth_rate * 100.0));
                    if weather.is_cold() { ui.label("注意为居民保暖"); }
                    if weather.is_wet() { ui.label("户外有降水"); }
                });
            }
        });
    Area::new(Id::new("calendar_date"))
        .fixed_pos(corner + Vec2::new(-125.0, 167.0))
        .movable(false)
        .constrain(false)
        .fade_in(false)
        .order(Order::Background)
        .show(ctx, |ui| {
            let (rect, response) = ui.allocate_exact_size(Vec2::new(125.0, 22.0), Sense::hover());
            let label = format!("{}月{}日", world.calendar.month, world.calendar.day);
            paint_outlined_text(
                ui.painter(),
                rect.center_top(),
                Align2::CENTER_TOP,
                &label,
                control_font(14.0),
                Color32::from_rgb(255, 192, 0),
                2.0,
            );
            response.on_hover_ui(|ui| {
                ui.label(world.calendar.formatted_date(world.season));
                ui.label(world.calendar.phase_label());
                let fc: Vec<String> = forecast_days.into_iter().zip(world.weather_forecast)
                    .enumerate().map(|(i, (day, weather))| {
                        let name = world.forecast_definition(i + 1).label.clone().unwrap_or_else(|| weather.localized_label());
                        format!("{day} {name}")
                    })
                    .collect();
                ui.label(format!("每日 04:30 换天　{}", fc.join(" · ")));
                let inv = world.town_inventory();
                ui.label(format!(
                    "木材 {}　石料 {}　食物 {}　纤维 {}　金币 {}",
                    inv.wood,
                    inv.stone,
                    inv.total_food(),
                    inv.fiber,
                    world.gold
                ));
                if let Some((fps, stats)) = performance {
                    ui.label(format!(
                        "{fps:.0} FPS · 可见区块 {}/{} · 绘制 {}",
                        stats.visible_chunks, stats.total_chunks, stats.draw_calls
                    ));
                }
            });
        });

    //警戒尽量与血条并排，宽度不足时排在下方，保持解除按钮始终可点。
    let bottom = health.map_or(top, |r| r.bottom() - screen.top() + 4.0);
    if alert {
        let pulse = ((world.sim_time * 4.5).sin() * 0.5 + 0.5).clamp(0.0, 1.0);
        let border_alpha = (110.0 + pulse * 120.0) as u8;
        let bg_painter = ctx.layer_painter(egui::LayerId::new(
            Order::Background,
            Id::new("town_alert_screen_pulse"),
        ));
        bg_painter.rect_stroke(
            screen.shrink(3.0),
            0.0,
            egui::Stroke::new(5.0_f32, Color32::from_rgba_unmultiplied(220, 38, 32, border_alpha)),
            egui::StrokeKind::Inside,
        );

        let bar_w = (screen.width() - 144.0).clamp(1.0, ALERT_WIDTH);
        let x = (screen.center().x - bar_w * 0.5).min(screen.right() - 136.0 - bar_w);
        let bar_pos = if let Some(hp) = health.filter(|r| r.left() - screen.left() >= bar_w + 16.0) {
            Pos2::new(x.min(hp.left() - bar_w - 8.0), hp.center().y - 23.0)
        } else {
            Pos2::new(x, screen.top() + bottom + if health.is_some() { 4.0 } else { 14.0 })
        };
        Area::new(Id::new("town_alert_banner"))
            .fixed_pos(bar_pos)
            .movable(false)
            .constrain(false)
            .fade_in(false)
            .order(Order::Foreground)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(bar_w, 46.0), Sense::hover());
                let fill = Color32::from_rgba_unmultiplied(108, 18, 16, 232);
                let stroke_col = Color32::from_rgba_unmultiplied(255, 118, 86, (150.0 + pulse * 100.0) as u8);
                ui.painter().rect_filled(rect, 6.0, fill);
                ui.painter().rect_stroke(
                    rect,
                    6.0,
                    egui::Stroke::new(2.0_f32, stroke_col),
                    egui::StrokeKind::Inside,
                );
                let icon_r = Rect::from_min_size(rect.min + Vec2::new(10.0, 5.0), Vec2::splat(36.0));
                if let Some(ic) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/game/start_menu/images/town_defense.png") {
                    let uv = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
                    ui.painter().image(ic.id(), icon_r, uv, Color32::WHITE);
                }
                paint_outlined_text(
                    ui.painter(),
                    Pos2::new(icon_r.right() + 10.0, rect.top() + 8.0),
                    Align2::LEFT_TOP,
                    "城镇警戒模式已启动 [R]",
                    control_font(15.0),
                    Color32::from_rgb(255, 226, 134),
                    1.6,
                );
                paint_outlined_text(
                    ui.painter(),
                    Pos2::new(icon_r.right() + 10.0, rect.top() + 26.0),
                    Align2::LEFT_TOP,
                    "平民正放弃作业撤回营地旗帜避难，卫兵全员戒备",
                    egui::FontId::proportional(11.5),
                    Color32::from_rgb(248, 224, 214),
                    1.2,
                );
                let btn_r = Rect::from_min_size(Pos2::new(rect.right() - 96.0, rect.top() + 9.0), Vec2::new(86.0, 28.0));
                let resp = ui
                    .interact(btn_r, Id::new("town_alert_cancel_btn"), Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                ui.painter().rect_filled(
                    btn_r,
                    4.0,
                    if resp.hovered() {
                        Color32::from_rgb(192, 54, 42)
                    } else {
                        Color32::from_rgb(154, 38, 30)
                    },
                );
                ui.painter().rect_stroke(
                    btn_r,
                    4.0,
                    egui::Stroke::new(1.2_f32, Color32::from_rgb(255, 214, 152)),
                    egui::StrokeKind::Inside,
                );
                ui.painter().text(
                    btn_r.center(),
                    Align2::CENTER_CENTER,
                    "解除警戒",
                    egui::FontId::proportional(12.5),
                    Color32::WHITE,
                );
                if resp.clicked() {
                    actions.toggle_town_alert = true;
                }
            });
        return bottom.max(bar_pos.y - screen.top() + 46.0 + 4.0);
    }
    bottom
}

//从系统菜单调整时段和季节。
pub fn draw_calendar_controls(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    state: &mut UiState,
    world: &GameWorld,
    actions: &mut UiActions,
) {
    let mut open = state.show_clock_popup;
    game_modal(
        ctx,
        tex,
        assets,
        "calendar_controls",
        "时间与季节",
        Vec2::new(470.0, 350.0),
        WindowPosition::Centered,
        &mut open,
        |ui, tex| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.label(world.calendar.formatted_date(world.season));
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    for (label, hour) in [("清晨", 6.2), ("正午", 13.0), ("黄昏", 20.1), ("深夜", 23.2)] {
                        if skin_button(ui, tex, assets, label, Vec2::new(82.0, 40.0), false).clicked() {
                            actions.set_time_of_day = Some(hour);
                            actions.small_click = true;
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    for season in Season::ALL {
                        if skin_button(
                            ui,
                            tex,
                            assets,
                            season.label(),
                            Vec2::new(82.0, 40.0),
                            season == world.season,
                        )
                        .clicked()
                        {
                            actions.new_season = Some(season);
                            actions.small_click = true;
                        }
                    }
                });
                ui.add_space(6.0);
                ui.label(format!(
                    "当前天气：{}（作物生长 {:.0}%）",
                    world.weather.localized_label(),
                    world.weather_definition(world.weather).growth_rate * 100.0
                ));
                ui.horizontal_wrapped(|ui| {
                    for w in WeatherKind::ALL {
                        if skin_button(ui, tex, assets, &w.localized_label(), Vec2::new(82.0, 34.0), w == world.weather).clicked()
                        {
                            actions
                                .player_commands
                                .push(PlayerCommand::SetWeather { weather_idx: w as u8 });
                            actions.small_click = true;
                        }
                    }
                });
            });
        },
    );
    if state.show_clock_popup && !open {
        actions.closed_menu = true;
    }
    state.show_clock_popup = open;
}

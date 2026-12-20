use sh_assets::i18n as lang;
use egui::{Align2, Color32, Context, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, vec2};
use sh_assets::AssetDatabase;
use sh_assets::i18n::t;
use sh_sim::survival::DAILY_REPORT_HOURS;
use sh_sim::{DailyImmigrationReport, GameWorld, PlayerCommand};

use crate::audio::SfxKind;
use crate::ui::{UiActions, UiState};
use crate::ui_bulletins::pulse;
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{WindowPosition, control_font, fitted_area, skin_button};
use crate::ui_hud::{mood_icon, skin, town_mood};
use crate::ui_shell_kit::{
    paint_gui_title, paint_gui_window, paint_outlined_text, paint_parchment_bg, sh_clipped_child, sh_close_button,
};

const IMAGES: &str = "stonehearth/ui/game/bulletin/bulletin_dialog/immigration_report_dialog/images";
const GOLD: Color32 = Color32::from_rgb(255, 192, 0);
const INK: Color32 = Color32::from_rgb(70, 44, 18);
const FOOD_TIME: f32 = 0.5;
const WORTH_TIME: f32 = 1.5;
const CONCLUSION_TIME: f32 = 3.5;

//汇总日报的过期、人口上限与待确认状态，供结论文字和按钮共用。
struct ReportStatus {
    expired: bool,
    pop_used: usize,
    pop_limit: usize,
    pending_submit: bool,
    submit_key: Id,
}

impl ReportStatus {
    //人口上限包含本城已外派居民。
    fn pop_full(&self) -> bool {
        self.pop_used >= self.pop_limit
    }
}

impl UiState {
    //固定本次打开的报告，过期后不能在同一个窗口答复另一份日报。
    pub(crate) fn open_immigration(&mut self, world: &GameWorld, owner: u8) {
        let day = world.town(owner).daily_report.as_ref()
            .filter(|r| r.pending_decision).map_or(0, |r| r.date.total_day());
        if self.show_immigration_dialog && self.immigration_last_day == day {
            return;
        }
        self.show_immigration_dialog = true;
        self.immigration_anim_t = 0.0;
        self.immigration_sfx_stage = 0;
        self.immigration_last_day = day;
    }

    //接纳或确认时可提前播放结论。每次打开只播放一次。
    fn conclusion_jingle(&mut self, passed: bool, actions: &mut UiActions) {
        if self.immigration_sfx_stage == 3 { return; }
        self.immigration_sfx_stage = 3;
        actions.extra_sfx.push(if passed { SfxKind::ImmigrationPositive } else { SfxKind::ImmigrationNegative });
    }

    //食物、净值分开盖章，最后揭晓结论。
    fn reveal_report(&mut self, report: &DailyImmigrationReport, can_admit: bool, actions: &mut UiActions) {
        for (stage, time, passed) in [(0, FOOD_TIME, report.food_met()), (1, WORTH_TIME, report.net_worth_met())] {
            if self.immigration_sfx_stage == stage && self.immigration_anim_t >= time {
                actions.extra_sfx.push(if passed { SfxKind::ImmigrationPass } else { SfxKind::ImmigrationFail });
                self.immigration_sfx_stage += 1;
            }
        }
        if self.immigration_anim_t >= CONCLUSION_TIME {
            self.conclusion_jingle(can_admit, actions);
        }
    }
}

//按语言包的长日期格式显示发报时的月份和年份。
fn date_text(report: &DailyImmigrationReport) -> String {
    let date = &report.date;
    t("stonehearth.ui.game.calendar.date_format_long")
        .replace("i18n(stonehearth:ui.game.calendar.month_format)", &t(&format!("stonehearth.ui.game.calendar.months.{}", date.month)))
        .replace("[str(date.year)]", &date.year.to_string())
        .replace("[str(date.day)]", &date.day.to_string())
}

//把整行居中，城名较长时等比例缩小，保留数字和加成各自的颜色。
fn line(ui: &Ui, center: Pos2, size: f32, width: f32, parts: &[(&str, Color32)]) {
    let mut widths = [0.0; 3];
    for ((text, color), w) in parts.iter().zip(&mut widths) {
        *w = ui.painter().layout_no_wrap(text.to_string(), control_font(size), *color).size().x;
    }
    let total = widths.iter().sum::<f32>();
    let scale = (width / total).min(1.0);
    let mut p = center - vec2(total * scale * 0.5, 0.0);
    for ((text, color), w) in parts.iter().zip(widths) {
        paint_outlined_text(ui.painter(), p, Align2::LEFT_CENTER, text, control_font(size * scale), *color, 1.5);
        p.x += w * scale;
    }
}

//分数从一开始就可见，盖章时只改变已持有数值的颜色。
fn criterion(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, top: Pos2,
    report: &DailyImmigrationReport, food: bool, elapsed: f32,
) {
    let (name, image, available, target, bonus, reveal) = if food {
        ("food", "foodCriteria", report.food_available, report.food_target, 0, FOOD_TIME)
    } else {
        ("net_worth", "netWorthCriteria", report.net_worth, report.net_worth_target, report.hearth_bonus, WORTH_TIME)
    };
    let icon = Rect::from_center_size(top + vec2(0.0, 55.5), Vec2::splat(111.0));
    skin::picture(ui, tex, assets, &format!("{IMAGES}/{image}.png"), icon);
    let mut color = Color32::WHITE;
    if elapsed >= reveal {
        let passed = available >= target;
        let status = if passed { "greenCheck" } else { "redX" };
        let stamp = Rect::from_center_size(icon.min + vec2(92.5, 90.0), vec2(65.0, 60.0) * pulse(elapsed - reveal));
        skin::picture(ui, tex, assets, &format!("{IMAGES}/{status}.png"), stamp);
        color = if passed { Color32::from_rgb(107, 241, 13) } else { Color32::from_rgb(194, 27, 0) };
    }
    let label = t(&format!("stonehearth.data.gm.campaigns.encounters.daily_report_encounter.{name}_label"));
    line(ui, top + vec2(0.0, 141.0), 22.0, 230.0, &[(label.trim(), Color32::WHITE)]);
    let mut y = 171.0;
    if bonus > 0 {
        line(ui, top + vec2(0.0, y), 21.0, 235.0, &[
            (&format!("({} ", available - bonus), Color32::WHITE), (&format!("+ {bonus}"), GOLD), (")", Color32::WHITE),
        ]);
        y += 27.0;
    }
    let equals = if bonus > 0 { "= " } else { "" };
    line(ui, top + vec2(0.0, y), 22.0, 235.0, &[
        (equals, Color32::WHITE), (&available.to_string(), color), (&format!(" / {target}"), Color32::WHITE),
    ]);
    let block = Rect::from_min_size(top - vec2(115.0, 0.0), vec2(230.0, 214.0));
    ui.interact(block, ui.id().with(name), Sense::hover())
        .on_hover_text(t(&format!("stonehearth.ui.game.bulletin.immigration_report.tooltips.{name}")));
}

//按报告结果提供接纳、拒绝或确认，过期、满员与待确认状态避免提交无效或重复答复。
#[allow(clippy::too_many_arguments)]
fn buttons(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, center: Pos2, report: &DailyImmigrationReport,
    status: &ReportStatus, world: &GameWorld, state: &mut UiState, actions: &mut UiActions,
) {
    let size = vec2(300.0, 48.0);
    let show_decision = report.pending_decision && !status.expired && report.all_met();
    let can_accept = show_decision && !status.pop_full();
    let can_focus = !status.expired
        && report.admitted_id.is_some_and(|id| world.citizens.iter().any(|c| c.id == id));
    let both = show_decision || can_focus;
    for first in [true, false] {
        if !first && !both { break; }
        let label = if !first && show_decision {
            t("stonehearth.ui.game.common.decline")
        } else if first && show_decision {
            t("stonehearth.ui.game.common.accept")
        } else if first && can_focus {
            lang::tr("ui.quest_dialogs.targeting_new_hearthlings").into()
        } else {
            t("stonehearth.ui.game.common.ok")
        };
        let blocked_by_cap = first && show_decision && status.pop_full();
        let blocked_by_submit = report.pending_decision && !status.expired && status.pending_submit;
        let enabled = !blocked_by_cap && !blocked_by_submit;
        let x = if !both { 0.0 } else if first { -155.0 } else { 155.0 };
        let rect = Rect::from_center_size(center + vec2(x, 0.0), size);
        sh_clipped_child(ui, rect, |ui| {
            let response = ui
                .add_enabled_ui(enabled, |ui| {
                    skin_button(ui, tex, assets, &label, size, first && can_accept && enabled)
                })
                .inner;
            if blocked_by_submit {
                response.on_disabled_hover_text(lang::tr("ui.quest_dialogs.response_submitted_pending_confirmation_service"));
                return;
            }
            if blocked_by_cap {
                response.on_disabled_hover_text(lang::trf("ui.quest_dialogs.current_urban_population_reached_limit", &[format_args!("{}", status.pop_used), format_args!("{}", status.pop_limit)]));
                return;
            }
            if !response.clicked() { return; }
            if report.pending_decision && !status.expired {
                if first { state.conclusion_jingle(can_accept, actions); }
                super::mark_submitted(ui.ctx(), status.submit_key, world);
                actions.player_commands.push(PlayerCommand::AcceptImmigration {
                    day: report.date.total_day(), accept: can_accept && first,
                });
            } else if first && can_focus && let Some(id) = report.admitted_id {
                actions.focus_citizen(world, id);
            }
            state.show_immigration_dialog = false;
            actions.clicked_ui = true;
        });
    }
}

//按羊皮纸的八百乘七百二十布局绘制，每日审核和实时预览沿用同一套分项。
pub fn draw_immigration_report_dialog(
    ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    state: &mut UiState, owner: u8, actions: &mut UiActions,
) {
    if !state.show_immigration_dialog { return; }
    let daily = world.town(owner).daily_report.as_ref();
    let pending_day = daily.filter(|r| r.pending_decision).map_or(0, |r| r.date.total_day());
    if pending_day != state.immigration_last_day {
        state.show_immigration_dialog = false;
        return;
    }
    let preview;
    let report = if let Some(report) = daily { report } else {
        preview = world.live_immigration_preview(owner);
        &preview
    };
    let today = world.calendar.total_day();
    let in_window = DAILY_REPORT_HOURS.contains(&world.calendar.hour_f32());
    let expired = daily.is_some_and(|r| r.date.total_day() != today || (r.pending_decision && !in_window));
    let (pop_used, pop_limit) = world.immigration_capacity(owner);
    let submit_key = Id::new(("immigration_submit", owner, report.date.total_day()));
    let pending_submit = report.pending_decision
        && super::submit_pending(ctx, submit_key, world);
    let status = ReportStatus { expired, pop_used, pop_limit, pending_submit, submit_key };
    let elapsed = if report.pending_decision && !status.expired && !status.pending_submit {
        state.reveal_report(report, report.all_met() && !status.pop_full(), actions);
        state.immigration_anim_t
    } else {
        CONCLUSION_TIME + 1.0
    };
    fitted_area(ctx, "sh_immigration_dialog", vec2(800.0, 720.0), WindowPosition::Centered, |ui, window| {
        let origin = window.min;
        let middle = |y| origin + vec2(400.0, y);
        paint_gui_window(ui.painter(), ctx, tex, assets, window, 1.0);
        let title = Rect::from_min_size(origin + vec2(14.0, 8.0), vec2(772.0, 38.0));
        paint_gui_title(ui.painter(), ctx, tex, assets, title,
            &t("stonehearth.ui.game.bulletin.immigration_report.title"), 17.0, 1.0);
        let close = Rect::from_min_size(origin + vec2(758.0, 12.0), Vec2::splat(26.0));
        if sh_close_button(ui, ctx, tex, assets, close) {
            state.show_immigration_dialog = false;
            actions.extra_sfx.push(SfxKind::BulletinPageUp);
            return;
        }
        let parchment = Rect::from_min_size(origin + vec2(20.0, 56.0), vec2(760.0, 576.0));
        paint_parchment_bg(ui.painter(), ctx, tex, assets, parchment);
        let heading = t("stonehearth.ui.game.bulletin.immigration_report.immigration_report_title");
        ui.painter().text(middle(100.0), Align2::CENTER_CENTER, heading, control_font(35.0), INK);
        ui.painter().text(middle(144.0), Align2::CENTER_CENTER, date_text(report), control_font(22.0), INK);

        let frame = Rect::from_min_size(origin + vec2(60.0, 180.0), vec2(680.0, 365.0));
        ui.painter().rect_stroke(frame, 0.0, Stroke::new(10.0_f32, Color32::from_rgb(123, 106, 75)), StrokeKind::Inside);
        let population = t("stonehearth.ui.game.bulletin.immigration_report.population_label")
            .replace("[str(town_name)]", &report.town_name);
        line(ui, middle(214.0), 26.0, 516.0, &[
            (&format!("{population}  "), Color32::WHITE), (&report.town_size.to_string(), GOLD),
        ]);
        let requirements = t("stonehearth.ui.game.bulletin.immigration_report.next_requirements_label");
        line(ui, middle(253.0), 26.0, 606.0, &[(&requirements, Color32::WHITE)]);
        criterion(ui, tex, assets, middle(301.0) - vec2(121.0, 0.0), report, true, elapsed);
        criterion(ui, tex, assets, middle(301.0) + vec2(121.0, 0.0), report, false, elapsed);

        let banner = Rect::from_min_size(origin + vec2(673.0, 69.0), vec2(85.0, 168.0));
        skin::picture(ui, tex, assets, "stonehearth/ui/game/images/morale_banner.png", banner);
        let mood = town_mood(world, owner);
        line(ui, banner.min + vec2(42.5, 30.0), 18.0, 81.0, &[
            (&t("stonehearth.ui.game.town_overview.town_morale"), Color32::WHITE),
        ]);
        let face = Rect::from_min_size(banner.min + vec2(14.0, 59.0), Vec2::splat(54.0));
        skin::picture(ui, tex, assets, mood_icon(mood), face);
        let tip = t("stonehearth.ui.game.bulletin.immigration_report.tooltips.morale");
        ui.interact(banner, ui.id().with("morale"), Sense::hover()).on_hover_text(format!("{}\n{tip}", mood.label()));

        if elapsed >= CONCLUSION_TIME {
            let text = if status.expired {
                lang::tr("ui.quest_dialogs.daily_out_date").into()
            } else if status.pending_submit {
                lang::tr("ui.quest_dialogs.response_submitted_pending_confirmation").into()
            } else if daily.is_none() {
                if status.pop_full() {
                    lang::trf("ui.quest_dialogs.urban_population_reached_limit_suspension", &[format_args!("{}", status.pop_used), format_args!("{}", status.pop_limit)])
                } else {
                    lang::tr("ui.quest_dialogs.real_time_preview_daily_audit").into()
                }
            } else if report.admitted_id.is_some() {
                lang::tr("ui.quest_dialogs.new_hearthlings_admitted").into()
            } else if !report.pending_decision && report.all_met() {
                lang::tr("ui.quest_dialogs.application_denied").into()
            } else if report.all_met() && status.pop_full() {
                lang::trf("ui.quest_dialogs.urban_population_reached_limit_accepted", &[format_args!("{}", status.pop_used), format_args!("{}", status.pop_limit)])
            } else if report.all_met() {
                t("stonehearth.data.gm.campaigns.encounters.daily_report_encounter.conclusion_positive")
            } else {
                t("stonehearth.data.gm.campaigns.encounters.daily_report_encounter.conclusion_negative")
            };
            let size = 24.0 * pulse(elapsed - CONCLUSION_TIME);
            line(ui, middle(583.0), size, 680.0, &[(&text, Color32::WHITE)]);
        }
        buttons(ui, tex, assets, middle(666.0), report, &status, world, state, actions);
    });
}

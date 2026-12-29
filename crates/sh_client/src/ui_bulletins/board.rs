use sh_assets::i18n as lang;
use egui::{
    Align2, Color32, Context, CursorIcon, Id, Order, Rect, RichText, Sense, TextFormat, Ui, UiBuilder, Vec2,
    pos2, text::LayoutJob, vec2,
};
use sh_assets::{AssetDatabase, i18n::t};
use sh_mods::ModToast;
use sh_sim::{ActiveQuest, BulletinItem, BulletinKind, GameWorld, PlayerCommand};

use crate::audio::SfxKind;
use crate::ui::{SelectedTarget, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{
    WindowPosition, border_image, control_font, fitted_area, hover_sound, skin_button, window_content,
};
use crate::ui_shell_kit::{paint_icon_contain, paint_outlined_text, ui_icon_contain};

mod categories;
use categories::Group;
pub(crate) use categories::NOTICE_CATEGORIES;
mod controls;
mod list;
pub(super) use controls::*;
pub(crate) use list::draw_list;

const IMAGES: &str = "stonehearth/ui/game/bulletin/bulletin_notification/images";
const GOLD_ICON: &str = "stonehearth/ui/game/bulletin/bulletin_dialog/delivery_quest_dialog/images/gold.png";
const BUTTON_BORDER: [f32; 4] = [9.0, 9.0, 9.0, 13.0];

//窗口与横幅共用两百毫秒的脉冲动画。
pub(crate) fn pulse(age: f32) -> f32 {
    let phase = (age / 0.2).clamp(0.0, 1.0) * std::f32::consts::PI;
    1.5 - 0.5 * phase.cos().abs()
}

//每个客户端单独计时，等待服务端确认的条目不能重复弹出或重复提交。
#[derive(Default)]
pub(crate) struct Notifications {
    slots: [Option<(u32, f64)>; 2],
    pending: Vec<u32>,
    filter: [Group; 2],
    search: [String; 2],
    last_rendered: Option<u32>,
}

impl Notifications {
    //服务器拒绝选择后会恢复未读标记，允许原来信重新进入通知队列。
    pub(super) fn waiting_for_reply(&self, b: &BulletinItem, owner: u8) -> bool {
        b.visible_for(owner) && !b.choices.is_empty() && (!b.unshown_for(owner) || self.pending.contains(&b.id))
    }

    //只确认本人的横幅展示，保留公告正文。切回完整通知时不会补弹积压的消息。
    pub(crate) fn silence_routine(&mut self, world: &GameWorld, owner: u8, settings: &crate::settings::GameSettings, actions: &mut UiActions) {
        for b in &world.bulletins {
            if !b.unshown_for(owner) && !self.slots.iter().flatten().any(|&(id, _)| id == b.id) { continue; }
            if !Group::of(b).enabled(&settings.notification_categories) {
                self.hide(b.id);
                self.mark_shown(b, owner, actions);
                continue;
            }
            if !settings.reduced_notifications || b.sticky() || b.raid_wave.is_some()
                || b.kind == BulletinKind::Combat || !b.choices.is_empty() || b.quest_id.is_some() { continue; }
            //倒地求救和低血量共用居民警报，倒地时仍需提醒玩家安排救援。
            if b.is_alert() && let Some(id) = b.zoom_to_citizen
                && world.citizens.by_id(id).is_some_and(|c| c.is_incapacitated()) { continue; }
            self.hide(b.id);
            self.mark_shown(b, owner, actions);
        }
    }

    //打开公告列表中的未展示条目，也要阻止它随后再次弹出。
    fn mark_shown(&mut self, b: &BulletinItem, owner: u8, actions: &mut UiActions) {
        if b.unshown_for(owner) && !self.pending.contains(&b.id) {
            self.pending.push(b.id);
            actions.player_commands.push(PlayerCommand::MarkBulletinShown { bulletin_id: b.id });
        }
    }

    //清理已被模拟端确认的挂起记录。
    fn prune_pending(&mut self, world: &GameWorld, owner: u8) {
        self.pending.retain(|id| world.bulletins.iter().any(|b| b.id == *id && b.unshown_for(owner)));
    }

    //收起当前横幅，已展示的内容仍可在公告列表查看。
    fn hide(&mut self, id: u32) {
        for slot in &mut self.slots {
            if slot.is_some_and(|(current, _)| current == id) { *slot = None; }
        }
    }

    //新打开的公告从顶端显示，首帧不接受上一个窗口留下的点击。
    pub(super) fn begin_dialog_frame(&mut self, id: u32) -> bool {
        self.last_rendered.replace(id) != Some(id)
    }
}

//清理正文中的强调标签，供列表、提示与搜索复用。
pub(super) fn clean_message(text: &str) -> String {
    text.replace("<strong>", "").replace("</strong>", "")
}

//为悬停提示截断超长正文，避免提示框盖满屏幕。
pub(super) fn preview_text(text: &str, max_chars: usize) -> String {
    let cleaned = clean_message(text);
    let trimmed = cleaned.trim();
    match trimmed.char_indices().nth(max_chars) {
        Some((idx, _)) => format!("{}…", &trimmed[..idx]),
        None => trimmed.to_owned(),
    }
}

//计算右侧窗口顶部安全留白，避开右上角时钟与顶栏。
pub(super) fn top_safe_margin(screen: Rect, min_content_h: f32) -> f32 {
    126.0_f32.min((screen.height() - min_content_h).max(12.0))
}

//查找公告关联的活跃任务，兼顾任务编号与反向公告引用。
pub(super) fn linked_quest<'a>(world: &'a GameWorld, b: &BulletinItem) -> Option<&'a ActiveQuest> {
    if let Some(id) = b.quest_id
        && let Some(q) = world.campaigns.active_quests.iter().find(|q| q.id == id)
    {
        return Some(q);
    }
    world.campaigns.active_quests.iter().find(|q| q.bulletin_id == Some(b.id))
}

//警报只追踪视野内的存活成员，队伍离开视野后仍可查看最后一次报告的位置。
fn raid_target(world: &GameWorld, b: &BulletinItem) -> Option<(u32, glam::Vec3)> {
    let wave = b.raid_wave?;
    world.hostiles.iter().find(|h| h.wave_id == wave && h.hp > 0.0 && world.hostile_in_view(h))
        .map(|h| (h.id, glam::Vec3::from_array(h.pos)))
}

//解析公告或关联任务的实时定位坐标，优先活体居民与当前营地目标。
pub(super) fn bulletin_focus_pos(world: &GameWorld, b: &BulletinItem) -> Option<glam::Vec3> {
    if let Some((_, pos)) = raid_target(world, b) { return Some(pos); }
    if let Some(id) = b.zoom_to_citizen
        && let Some(c) = world.citizens.by_id(id)
    {
        return Some(c.pos);
    }
    linked_quest(world, b).and_then(|q| crate::ui_quest_dialogs::quest_focus(world, q))
        .or(b.focus_pos).map(glam::Vec3::from_array)
}

//将镜头定位到公告对应的居民、营地或任务目标。
pub(super) fn focus_bulletin(world: &GameWorld, b: &BulletinItem, actions: &mut UiActions) -> bool {
    if let Some(id) = b.zoom_to_citizen
        && world.citizens.by_id(id).is_some()
    {
        actions.focus_citizen(world, id);
        return true;
    }
    if let Some((id, pos)) = raid_target(world, b) {
        actions.select_target = Some(crate::ui::SelectedTarget::Hostile(id));
        actions.focus_pos = Some(pos);
        actions.extra_sfx.push(SfxKind::UiFocus);
        return true;
    }
    if let Some(pos) = bulletin_focus_pos(world, b) {
        actions.focus_pos = Some(pos);
        actions.extra_sfx.push(SfxKind::UiFocus);
        return true;
    }
    false
}

//判断某封公告当前是否已处于打开查看状态。
pub(super) fn is_bulletin_active(state: &UiState, world: &GameWorld, b: &BulletinItem) -> bool {
    let quest = linked_quest(world, b);
    state.active_bulletin_id == Some(b.id)
        || (b.kind == BulletinKind::TradeOffer && b.ref_id.is_some_and(|id| state.reading_trade(id)))
        || (b.choices.is_empty() && quest.is_some_and(|q| state.active_quest_id == Some(q.id)))
        || (b.kind == BulletinKind::Shop && state.active_shop_trader_id.is_some()
            && state.active_shop_trader_id == b.ref_id && !state.reading_bulletin())
        || (b.kind == BulletinKind::Immigration && state.show_immigration_dialog)
        || (b.kind == BulletinKind::CityTier && quest.is_none() && state.show_city_tier_dialog)
        || matches!(b.kind, BulletinKind::CityTierAchieved { tier } if state.town_tier_success_tier == Some(tier))
}

impl UiState {
    //普通通知由服务端按玩家移除。仍需处理的任务只收起横幅，保留答复入口。
    fn dismiss_bulletin(&mut self, b: &BulletinItem, owner: u8, actions: &mut UiActions) {
        self.notifications.hide(b.id);
        if b.close_on_handle() {
            if b.unshown_for(owner) && !self.notifications.pending.contains(&b.id) {
                self.notifications.pending.push(b.id);
            }
            actions.player_commands.push(PlayerCommand::HandleBulletin { bulletin_id: b.id });
            if self.active_bulletin_id == Some(b.id) {
                self.active_bulletin_id = None;
                self.story_reveal = None;
            }
        } else {
            self.notifications.mark_shown(b, owner, actions);
        }
        actions.clicked_ui = true;
        actions.extra_sfx.push(SfxKind::BulletinPageUp);
    }

    //查看另一封信时暂时隐藏商店，返回商店无需再次开店或交付物品。
    pub(super) fn reading_bulletin(&self) -> bool {
        self.active_bulletin_id.is_some() || self.active_quest_id.is_some() || self.show_city_tier_dialog
            || self.town_tier_success_tier.is_some() || self.show_immigration_dialog || self.crew_picker.open
            || self.pending_visit_dialog.is_some() || self.trade_target_player.is_some()
    }

    //通知条、列表和剧情翻页使用同一个入口，点击时才定位实体或关联任务。
    pub(crate) fn open_bulletin(&mut self, b: &BulletinItem, world: &GameWorld, owner: u8, actions: &mut UiActions) {
        self.notifications.mark_shown(b, owner, actions);
        self.notifications.hide(b.id);
        self.open_submenu = None;
        actions.extra_sfx.push(SfxKind::BulletinPageDown);
        focus_bulletin(world, b, actions);
        let quest = linked_quest(world, b);
        if b.choices.is_empty() && quest.is_none()
            && (b.is_alert() || (b.zoom_to_citizen.is_some() && !matches!(b.kind, BulletinKind::Profession { .. })))
        {
            actions.player_commands.push(PlayerCommand::HandleBulletin { bulletin_id: b.id });
            return;
        }
        if is_bulletin_active(self, world, b) { return; }
        self.pending_visit_dialog = None;
        self.story_reveal = None;
        self.active_bulletin_id = None;
        self.active_quest_id = None;
        self.show_immigration_dialog = false;
        self.show_city_tier_dialog = false;
        self.town_tier_success_tier = None;
        self.notifications.last_rendered = None;
        match b.kind {
            BulletinKind::TradeOffer if b.ref_id.is_some() => {
                if let Some(offer) = world.pending_trades.iter().find(|t| Some(t.id) == b.ref_id
                    && t.to_player == owner && t.accepted.is_none()) {
                    self.open_trade(offer.from_player, Some(offer.id));
                }
            }
            BulletinKind::Immigration => self.open_immigration(world, owner),
            BulletinKind::Reembark if b.portrait_path.is_none() => actions.select_reembark = true,
            BulletinKind::Shop => self.active_shop_trader_id = b.ref_id,
            BulletinKind::CityTier if quest.is_none() => self.show_city_tier_dialog = true,
            BulletinKind::CityTierAchieved { tier } => {
                self.town_tier_success_tier = Some(tier);
                self.tier_reveal_started = None;
                self.tier_revealed = 0;
                self.tier_jingle_played = false;
            }
            _ if b.choices.is_empty() && quest.is_some() => self.active_quest_id = quest.map(|q| q.id),
            _ => self.active_bulletin_id = Some(b.id),
        }
    }
}

impl UiActions {
    //通知引用居民本人，行走后仍能定位到最新位置。
    pub(crate) fn focus_citizen(&mut self, world: &GameWorld, id: u32) {
        if let Some(c) = world.citizens.by_id(id) {
            self.focus_pos = Some(c.pos);
            self.select_target = Some(SelectedTarget::Citizen(id));
            self.extra_sfx.push(SfxKind::UiFocus);
        }
    }
}

//通知图标与列表行图标共用同一类型。商店和日报沿用脚本默认的普通消息图标。
fn icon(b: &BulletinItem) -> &'static str {
    if b.is_alert() { return "alert"; }
    match b.kind {
        BulletinKind::LevelUp | BulletinKind::Profession { promotion: false, .. } => "lvlup",
        BulletinKind::Profession { promotion: true, .. } | BulletinKind::Shop | BulletinKind::Immigration
        | BulletinKind::Info => "info",
        _ => "quest",
    }
}

//普通通知和紧急警报分别从最早尚未展示的公告开始。
pub(super) fn draw_notifications(
    ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    state: &mut UiState, owner: u8, mut notices: Option<&mut crate::ui_build_designer::Notices>, actions: &mut UiActions,
) {
    let now = ctx.input(|i| i.time);
    state.notifications.prune_pending(world, owner);
    for index in 0..2 {
        let alert = index == 1;
        let slot = state.notifications.slots[index];
        let current = slot.and_then(|(id, since)| {
            let b = world.bulletins.iter().find(|b| b.id == id && b.visible_for(owner) && b.is_alert() == alert)?;
            (b.sticky() || now - since < 4.5).then_some((b, since))
        });
        let (b, since) = if let Some(current) = current { current } else {
            state.notifications.slots[index] = None;
            if !alert && (state.reading_bulletin() || state.active_shop_trader_id.is_some() || actions.select_reembark) { continue; }
            let Some(b) = world.bulletins.iter().rev().find(|b| {
                b.unshown_for(owner) && b.is_alert() == alert && !state.notifications.pending.contains(&b.id)
            }) else { continue; };
            state.notifications.slots[index] = Some((b.id, now));
            state.notifications.mark_shown(b, owner, actions);
            actions.extra_sfx.push(if alert { SfxKind::BulletinAlert } else { SfxKind::BulletinCaravan });
            (b, now)
        };
        let age = (now - since) as f32;
        let alpha = if !b.sticky() && age > 4.0 {
            0.5 + 0.5 * ((age - 4.0) * std::f32::consts::TAU).cos()
        } else { 1.0 };
        let title = world.bulletin_text(b, &b.title);
        let body = world.bulletin_text(b, &b.message);
        let response = if let Some(rows) = notices.as_deref_mut() {
            let path = b.portrait_path.clone().unwrap_or_else(|| format!("{IMAGES}/{}_icon.png", icon(b)));
            let message = preview_text(&body, 120);
            rows.row(ctx, tex, assets, Id::new(("sh_notice", b.id)), &path, &title, &message,
                alert, alpha, pulse(age)).on_hover_cursor(CursorIcon::PointingHand)
        } else {
            let above = alert && state.notifications.slots[0].is_some();
            banner(ctx, tex, assets, b, &title, &body, age, above, alpha)
        };
        hover_sound(&response, actions);
        if response.secondary_clicked() {
            state.dismiss_bulletin(b, owner, actions);
        } else if response.clicked() {
            actions.clicked_ui = true;
            state.open_bulletin(b, world, owner, actions);
        }
        response.on_hover_text(lang::tr(if b.close_on_handle() {
            "ui.bulletins.right_delete"
        } else { "ui.bulletins.right_hide" }));
    }
}

//横幅由原图边框、四十五像素徽章和描边标题组成，避开右上时钟区域。
fn banner(
    ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, b: &BulletinItem,
    title: &str, body: &str, age: f32, above: bool, alpha: f32,
) -> egui::Response {
    let screen = ctx.available_rect();
    let scale = (screen.width() / 598.0).min(screen.height() / 470.0).min(1.0);
    let zoom = scale * pulse(age);
    let alert = b.is_alert();
    let y = if above { 150.0 } else { 274.0 };
    //同时出现两条通知时，上方的警报给日期和反馈按钮留出位置。
    let inset = if above { (screen.width() - 598.0 * scale).clamp(0.0, 125.0) } else { 0.0 };
    let top = screen.right_top() + vec2(-598.0, y) * scale - vec2(inset, 0.0);
    let area = Rect::from_min_size(top - vec2(0.0, 25.0) * scale, vec2(587.0, 117.0) * scale);
    egui::Area::new(Id::new(("sh_notice", b.id))).order(Order::Background)
        .fixed_pos(area.min).default_size(area.size()).constrain(false).movable(false).fade_in(false)
        .show(ctx, |ui| {
            ui.set_clip_rect(screen);
            ui.multiply_opacity(alpha);
            let (hit, response) = ui.allocate_exact_size(area.size(), Sense::click());
            let center = hit.center() + vec2(0.0, 12.5 * scale);
            let frame = Rect::from_center_size(center, vec2(587.0, 92.0) * zoom);
            let (bg, fill, ink) = if alert {
                ("alert_bg_red", Color32::from_rgb(81, 42, 37), Color32::from_rgb(255, 192, 0))
            } else {
                ("alert_bg", Color32::from_rgb(49, 47, 47), Color32::from_rgb(179, 155, 91))
            };
            ui.painter().rect_filled(frame.shrink(5.0 * zoom), 0.0, fill);
            if let Some(image) = tex.get_or_load_icon(ctx, assets, &format!("{IMAGES}/{bg}.png")) {
                let cuts = [10.0, 10.0, 10.0, 14.0];
                border_image(ui.painter(), frame, &image, cuts, cuts.map(|v| v * zoom), 10.0, Color32::WHITE);
            }
            let symbol = b.portrait_path.clone().unwrap_or_else(|| format!("{IMAGES}/{}_icon.png", icon(b)));
            if let Some(image) = tex.subject_icon(ctx, assets, &symbol) {
                let offset = vec2(272.0, if alert { -25.0 } else { -12.0 });
                let rect = Rect::from_min_size(frame.min + offset * zoom, Vec2::splat(45.0 * zoom));
                paint_icon_contain(ui.painter(), rect, &image, Color32::WHITE);
            }
            let max_title_w = 547.0;
            let width = ui.painter().layout_no_wrap(title.to_owned(), control_font(24.0), ink).size().x.max(1.0);
            let font_px = (24.0 * (max_title_w / width).min(1.0)).clamp(13.0, 24.0) * zoom;
            let title_clip = frame.shrink2(vec2(18.0 * zoom, 6.0 * zoom)).intersect(screen);
            paint_outlined_text(
                &ui.painter().with_clip_rect(title_clip),
                center + vec2(0.0, 8.0) * zoom,
                Align2::CENTER_CENTER,
                title,
                control_font(font_px),
                ink,
                1.5 * zoom,
            );
            let response = response.on_hover_cursor(CursorIcon::PointingHand);
            let hint = if alert { lang::tr("ui.bulletins.click_locate_confirm_right") } else { lang::tr("ui.bulletins.click_view_right") };
            let tip = if b.message.is_empty() {
                hint.to_owned()
            } else {
                format!("{}\n{}", preview_text(body, 140), hint)
            };
            response.on_hover_text(tip)
        }).inner
}

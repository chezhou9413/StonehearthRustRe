use sh_assets::i18n as lang;
use super::*;
use crate::ui_game_skin::{SkinButtonStyle, hover_sound, skin_icon_button};
use egui::{Sense, Stroke, Ui, vec2};
use sh_assets::i18n::{resolve_text, t};
use sh_assets::vanilla::town_trials::ChoiceCard;
use sh_sim::BulletinKind;

const IMAGES: &str = "stonehearth/ui/game/bulletin/bulletin_dialog/town_upgrade_choice_dialog/images";

//草稿绑定当前世界、玩家、阶段与宣言，暂时关窗可续填，换阶段或换局不继承旧选择。
#[derive(Default)]
pub(crate) struct TownChoice {
    world_seed: u32,
    owner: u8,
    tier: u8,
    id: Option<u32>,
    name: String,
    path: Option<u8>,
    edited: bool,
}

//四角贴图按原图像素绘制，选中整行后才显示。
fn corners(ui: &Ui, tex: &mut UiTextures, assets: &AssetDatabase, area: Rect) {
    for (key, anchor, at) in [
        ("top_left", Align2::LEFT_TOP, area.left_top()),
        ("top_right", Align2::RIGHT_TOP, area.right_top()),
        ("bottom_left", Align2::LEFT_BOTTOM, area.left_bottom()),
        ("bottom_right", Align2::RIGHT_BOTTOM, area.right_bottom()),
    ] {
        let path = format!("{IMAGES}/highlight_{key}.png");
        if let Some(image) = tex.get_or_load_icon(ui.ctx(), assets, &path) {
            let rect = anchor.anchor_size(at, image.size_vec2());
            ui.painter().image(image.id(), rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
    }
}

//命名框首次获得焦点时停止两秒一次的高亮，并选中默认城名。
fn naming(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, area: Rect, draft: &mut TownChoice,
    world: &GameWorld, owner: u8, actions: &mut UiActions) {
    let now = ui.input(|i| i.time);
    ui.painter().text(area.min, Align2::LEFT_TOP, t("stonehearth.ui.game.bulletin.town_upgrade_choice.name_header"),
        control_font(18.0), Color32::BLACK);
    let entry = Rect::from_min_size(area.min + vec2(124.0, 34.0), vec2(312.0, 34.0));
    let prompt = t("stonehearth.ui.game.bulletin.town_upgrade_choice.name_prompt");
    let prompt_w = ui.painter().layout_no_wrap(prompt.clone(), FontId::proportional(16.0), Color32::BLACK).size().x;
    let prompt_size = if prompt_w > 116.0 { (16.0 * (116.0 / prompt_w.max(1.0))).clamp(11.0, 16.0) } else { 16.0 };
    let prompt_clip = Rect::from_min_max(Pos2::new(area.left(), entry.top()), Pos2::new(entry.left() - 4.0, entry.bottom()));
    ui.painter().with_clip_rect(prompt_clip.intersect(ui.clip_rect())).text(
        entry.left_center() - vec2(8.0, 0.0),
        Align2::RIGHT_CENTER,
        prompt,
        FontId::proportional(prompt_size),
        Color32::BLACK,
    );
    if !draft.edited {
        let intensity = (1.0 - (now as f32 * std::f32::consts::PI).cos()) * 0.5;
        for step in 1..=10 {
            ui.painter().rect_filled(entry.expand(step as f32 * 1.5), 2.0,
                Color32::from_rgba_unmultiplied(255, 192, 0, (intensity * (11 - step) as f32 * 4.0) as u8));
        }
    }
    ui.painter().rect_filled(entry, 0.0, Color32::from_rgb(228, 225, 214));
    sh_clipped_child(ui, entry.shrink(6.0), |ui| {
        let mut out = egui::TextEdit::singleline(&mut draft.name).frame(false).char_limit(28)
            .desired_width(300.0).font(control_font(14.0)).text_color(Color32::BLACK).show(ui);
        if out.response.gained_focus() {
            draft.edited = true;
            out.state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0), egui::text::CCursor::new(draft.name.chars().count()))));
            out.state.store(ui.ctx(), out.response.id);
        }
    });
    sh_clipped_child(ui, Rect::from_min_size(area.min + vec2(443.0, 21.0), Vec2::splat(60.0)), |ui| {
        let reroll = skin_icon_button(ui, tex, assets, &format!("{IMAGES}/single_reroll_2d.png"),
            Vec2::splat(60.0), SkinButtonStyle::Metal, true, lang::tr("ui.quest_dialogs.rename"));
        hover_sound(&reroll, actions);
        if reroll.clicked() {
            let data = &world.resources.vanilla.as_ref().unwrap().ecology.kingdoms[world.player_kingdom(owner) as usize];
            let mut seed = (now * 1000.0) as u32;
            draft.name = sh_sim::embark::generate_town_name(data, || {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                seed
            }).chars().take(28).collect();
            draft.edited = true;
            actions.extra_sfx.push(SfxKind::UiReroll);
        }
    });
}

//每行使用本王国的说明和八十像素图标，长说明撑开本行。
fn card(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, data: &ChoiceCard, selected: bool) -> bool {
    let w = ui.available_width() - 10.0;
    let name = resolve_text(&data.name);
    let description = resolve_text(&data.description);
    let text_w = (w - 120.0).max(60.0);
    let text = ui.painter().layout(description, FontId::proportional(16.0), Color32::BLACK, text_w);
    let heading = ui.painter().layout(name, control_font(20.0), Color32::BLACK, text_w);
    let height = 10.0 + (heading.size().y + 4.0 + text.size().y).max(80.0);
    let (slot, row) = ui.allocate_exact_size(vec2(w + 10.0, height + 10.0), Sense::click());
    let rect = slot.shrink(5.0);
    ui.painter().rect_filled(rect, 0.0, Color32::from_rgb(170, 156, 122));
    let at = rect.min + vec2(15.0, 5.0);
    if let Some(icon) = tex.get_or_load_icon(ui.ctx(), assets, data.icon.trim_start_matches('/')) {
        paint_icon_contain(ui.painter(), Rect::from_min_size(at, Vec2::splat(80.0)), &icon, Color32::WHITE);
    }
    ui.painter().galley(at + vec2(90.0, heading.size().y + 4.0), text, Color32::BLACK);
    ui.painter().galley(at + vec2(90.0, 0.0), heading, Color32::BLACK);
    if selected { corners(ui, tex, assets, rect); }
    row.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

//正式定居、选择炉火和选择纪念碑共用宣言，只有首次定居显示命名区。
pub(super) fn draw(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    state: &mut UiState, owner: u8, actions: &mut UiActions) {
    let Some(b) = world.bulletins.iter().find(|b| b.kind == BulletinKind::CityTier && b.visible_for(owner) && b.quest_id.is_none()) else {
        state.show_city_tier_dialog = false;
        return;
    };
    let tier = world.city_tier(owner);
    let Some(choices) = world.town_trials(owner).choices.get(tier as usize) else {
        state.show_city_tier_dialog = false;
        return;
    };
    let founding = tier == 0;
    let draft = &mut state.town_choice;
    if draft.id != Some(b.id) || draft.world_seed != world.world_seed || draft.owner != owner || draft.tier != tier {
        let current = world.players.iter().find(|p| p.player_id == owner).map_or("", |p| p.town_name.as_str());
        *draft = TownChoice {
            world_seed: world.world_seed,
            owner,
            tier,
            id: Some(b.id),
            name: current.chars().take(28).collect(),
            ..Default::default()
        };
    }
    if let Some(selected) = draft.path && !choices.iter().any(|c| c.path == selected) {
        draft.path = None;
    }
    let submit_key = Id::new(("city_tier_submit", owner, tier, b.id));
    let pending = submit_pending(ctx, submit_key, world);
    let size = vec2(638.0, 627.0);
    fitted_area(ctx, "sh_city_tier_dialog", size, WindowPosition::Centered, |ui, window| {
        paint_gui_window(ui.painter(), ctx, tex, assets, window, 1.0);
        let title = Rect::from_min_size(window.min + vec2(14.0, 8.0), vec2(610.0, 46.0));
        let close = Rect::from_min_size(window.right_top() + vec2(-42.0, 13.0), Vec2::splat(26.0));
        paint_quest_title(ui.painter(), ctx, tex, assets, title, close.left(), &lang::resolve_text(&b.title), 26.0);
        if sh_close_button(ui, ctx, tex, assets, close) {
            state.show_city_tier_dialog = false;
            actions.extra_sfx.push(SfxKind::BulletinPageUp);
            return;
        }
        let paper = Rect::from_min_size(window.min + vec2(19.0, 70.0), vec2(600.0, 446.0));
        if let Some(image) = tex.get_or_load_repeat_icon(ctx, assets, "stonehearth/ui/root/css/images/parchment/bg.jpg") {
            let uv = Rect::from_min_size(Pos2::ZERO, paper.size() / image.size_vec2());
            ui.painter().image(image.id(), paper, uv, Color32::WHITE);
        }
        ui.painter().rect_stroke(paper, 0.0, Stroke::new(3.0_f32, Color32::BLACK), egui::StrokeKind::Inside);
        let inner = paper.shrink(13.0);
        if founding { naming(ui, tex, assets, inner, draft, world, owner, actions); }
        let h = if founding { 256.0 } else { 340.0 };
        let list = Rect::from_min_size(inner.left_bottom() - vec2(0.0, h + 33.0), vec2(inner.width(), h + 33.0));
        ui.painter().text(list.left_top() - vec2(0.0, 10.0), Align2::LEFT_BOTTOM,
            t("stonehearth.ui.game.bulletin.town_upgrade_choice.banner_prompt"), FontId::proportional(16.0), Color32::BLACK);
        paint_gui_well(ui.painter(), ctx, tex, assets, list);
        let rows = Rect::from_min_size(list.min + vec2(11.0, 15.0), vec2(list.width() - 22.0, h));
        ui.push_id((b.id, tier), |ui| sh_scrolling_child(ui, rows, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for data in choices {
                let path = data.path;
                if card(ui, tex, assets, data, draft.path == Some(path)) {
                    draft.path = Some(path);
                    actions.extra_sfx.push(SfxKind::UiFocus);
                }
            }
        }));
        let foot = Rect::from_center_size(window.center_bottom() - vec2(0.0, 54.0), vec2(258.0, 54.0));
        sh_clipped_child(ui, foot, |ui| {
            let enabled = !pending && draft.path.is_some() && (!founding || !draft.name.trim().is_empty());
            let response = ui.add_enabled_ui(enabled, |ui| skin_button(ui, tex, assets,
                &t("stonehearth.ui.game.bulletin.town_upgrade_choice.complete"), foot.size(), false)).inner;
            if enabled {
                hover_sound(&response, actions);
            }
            if response.clicked() && let Some(path_id) = draft.path {
                mark_submitted(ctx, submit_key, world);
                let command = if founding {
                    PlayerCommand::FoundTown { name: draft.name.trim().to_owned(), path_id }
                } else { PlayerCommand::ChooseTownUpgradePath { target_tier: tier + 1, path_id } };
                actions.player_commands.push(command);
                actions.clicked_ui = true;
                draft.path = None;
                state.show_city_tier_dialog = false;
            }
        });
    });
}

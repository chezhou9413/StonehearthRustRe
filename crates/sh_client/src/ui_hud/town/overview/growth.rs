use sh_assets::i18n as lang;
use egui::{Align2, Color32, Rect, Sense, Ui, vec2};
use sh_assets::AssetDatabase;
use sh_sim::{ActiveQuest, BulletinKind, GameWorld, QuestObjective, TownStep};

use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{hover_sound, skin_button};
use super::{GOLD, OK, WARN, skin};

//按游戏时钟显示，未满一分钟时也不会提前显示为零。
fn countdown(hours: f32) -> String {
    let minutes = (hours * 60.0).ceil() as u32;
    match minutes {
        0 => lang::tr("ui.hud.upcoming").to_owned(),
        1..60 => lang::trf("ui.hud.minute", &[format_args!("{minutes}")]),
        60..1440 => lang::trf("ui.hud.hours_minute", &[format_args!("{}", minutes / 60), format_args!("{}", minutes % 60)]),
        _ => lang::trf("ui.hud.days_hours_later", &[format_args!("{}", minutes / 1440), format_args!("{}", minutes / 60 % 24)]),
    }
}

//显示模拟端已排定的下一步。炉火审核读取本城实际净值，不加每日招募的额外分数。
fn waiting(world: &GameWorld, owner: u8, tier: u8) -> (String, String) {
    let Some((stage, hours)) = world.next_town_step(owner) else {
        return if tier >= 3 {
            (lang::tr("ui.hud.urban_promotion_completed").into(), lang::tr("ui.hud.view_blessing_current_town_adding").into())
        } else if tier == 0 {
            (lang::tr("ui.hud.built_yet").into(), lang::tr("ui.hud.after_camping_waiting_letter_city").into())
        } else {
            (lang::trf("ui.hud.level_towns", &[format_args!("{tier}")]), lang::tr("ui.hud.waiting_letter_our_city_s").into())
        };
    };
    let (title, event) = match stage {
        TownStep::Founding => (lang::tr("ui.hud.establishment_towns"), lang::tr("ui.hud.i_ve_received_letter_city")),
        TownStep::HearthLetter => (lang::tr("ui.hud.prepare_promotion_level_two"), lang::tr("ui.hud.we_have_warning_fire")),
        TownStep::HearthCheck => {
            let rule = world.town_trials(owner).invitation;
            let days = world.calendar.elapsed_days;
            let worth = world.players.iter().find(|p| p.player_id == owner).map_or(0, |p| p.net_worth);
            let title = if days >= rule.days && worth >= rule.worth { lang::tr("ui.hud.fire_conditions_have_met") } else { lang::tr("ui.hud.wait_invitation_fire") };
            return (lang::trf("ui.hud.review", &[format_args!("{title}"), format_args!("{}", countdown(hours))]),
                lang::trf("ui.hud.days_passed_net_urban_value", &[format_args!("{days}"),
                            format_args!("{}", rule.days),
                            format_args!("{worth}"),
                            format_args!("{}", rule.worth)]));
        }
        TownStep::ShrineLetter => (lang::tr("ui.hud.ready_promotion_level_three"), lang::tr("ui.hud.we_ve_received_advance_memorial")),
        TownStep::ShrineExplanation => (lang::tr("ui.hud.prepare_test_monument"), lang::tr("ui.hud.we_ve_got_test_note")),
        TownStep::NewChoice => (lang::tr("ui.hud.re_selection_promotion"), lang::tr("ui.hud.new_declaration_received")),
        TownStep::Patron => (lang::tr("ui.hud.towns_have_reached_level_three"), lang::tr("ui.hud.got_letter_guardian")),
        TownStep::Epilogue => (lang::tr("ui.hud.towns_have_reached_level_three"), lang::tr("ui.hud.got_promotion_letter")),
    };
    (title.into(), format!("{}{}", countdown(hours), event))
}

//只缓存概览用的摘要。打开任务和提交时分别按最新库存重新核验。
fn summary(ui: &Ui, world: &GameWorld, owner: u8, quest: &ActiveQuest) -> (bool, String) {
    let key = ui.id().with(("trial_progress", world.world_seed, owner, quest.id));
    let now = ui.input(|i| i.time);
    if let Some((until, ready, text)) = ui.data(|d| d.get_temp::<(f64, bool, String)>(key))
        && now < until {
        return (ready, text);
    }
    let (rows, ready) = world.quest_progress(owner, quest);
    let met = rows.iter().filter(|r| r.met).count();
    let mut text = lang::trf("ui.hud.achieved_item", &[format_args!("{met}"), format_args!("{}", rows.len())]);
    if let Some(next) = rows.iter().find(|r| !r.met) {
        text.push_str(&format!("　{} {}/{}", lang::resolve_text(&next.label), next.current, next.target));
    } else if ready {
        text.push_str(lang::tr("ui.hud.deliver_test"));
    }
    ui.data_mut(|d| d.insert_temp(key, (now + 0.5, ready, text.clone())));
    (ready, text)
}

//试炼排在赠礼与旧贺信之前，直接跳到本城的需求清单，保留手动交付。
pub(super) fn draw(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    state: &mut UiState, owner: u8, actions: &mut UiActions) {
    let trial = world.campaigns.active_quests.iter().find_map(|q| match &q.objective {
        QuestObjective::TownUpgradeTrial { target_tier, path_name, .. } if q.owner == owner =>
            Some((q, *target_tier, path_name)),
        _ => None,
    });
    let notice = if let Some((q, ..)) = trial {
        world.bulletins.iter().find(|b| b.quest_id == Some(q.id) && b.visible_for(owner))
    } else {
        world.bulletins.iter().filter(|b| b.visible_for(owner) && b.recipient == Some(owner))
            .filter(|b| matches!(b.kind, BulletinKind::CityTier | BulletinKind::CityTierAchieved { .. })
                || (b.is_town_letter() && b.kind != BulletinKind::Reembark))
            .min_by_key(|b| match b.kind {
                BulletinKind::CityTier => 0,
                BulletinKind::CityTierAchieved { .. } => 2,
                _ => 1,
            })
    };
    let tier = world.city_tier(owner);
    let (title, detail, color, button, focus) = if let Some((q, goal, path)) = trial {
        let (ready, text) = summary(ui, world, owner, q);
        (lang::trf("ui.hud.promotion_levels", &[format_args!("{goal}"), format_args!("{path}")]), text, if ready { OK } else { WARN },
            if ready { lang::tr("ui.hud.view_deliver") } else { lang::tr("ui.hud.view_test") }, None)
    } else if let Some(b) = notice {
        let action = match b.kind {
            BulletinKind::CityTier if tier == 0 => lang::tr("ui.hud.name_city"),
            BulletinKind::CityTier => lang::tr("ui.hud.select_route"),
            _ => lang::tr("ui.hud.read_letter"),
        };
        let title = if tier == 0 { lang::tr("ui.hud.establishment_towns").into() } else { lang::trf("ui.hud.level_towns_development_progress", &[format_args!("{tier}")]) };
        (title, lang::resolve_text(&b.title), Color32::WHITE, action, None)
    } else if let Some(progress) = world.farewell_progress(owner) {
        //远征送别排在原任务与来信之后，直接按当前帧在场队员定位。
        let mut names = Vec::with_capacity(progress.crew.len());
        let mut crew_pos = None;
        for &id in progress.crew {
            if let Some(c) = world.citizens.iter().find(|c| c.id == id && c.owner == owner) {
                if crew_pos.is_none() { crew_pos = Some(c.pos); }
                names.push(c.name.as_str());
            }
        }
        let crew = if names.is_empty() { lang::tr("ui.hud.expeditioners").into() } else { names.join(lang::tr("ui.common.list_separator")) };
        let time = countdown(progress.hours_left);
        if progress.leaving {
            (lang::trf("ui.hud.way_out_later_than_done", &[format_args!("{time}")]), crew, OK,
                lang::tr("ui.hud.team_leader"), Some(crew_pos.unwrap_or(progress.banner)))
        } else {
            (lang::trf("ui.hud.expeditions_celebrate_let_s_go", &[format_args!("{time}")]), crew, Color32::WHITE,
                lang::tr("ui.hud.check_joys"), Some(progress.banner))
        }
    } else {
        let (title, detail) = waiting(world, owner, tier);
        (title, detail, Color32::LIGHT_GRAY, "", None)
    };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::hover());
    ui.painter().rect_filled(rect, 3.0, Color32::from_black_alpha(60));
    let mut text = rect.shrink2(vec2(10.0, 2.0));
    if !button.is_empty() {
        let button_rect = Rect::from_min_size(text.right_center() - vec2(140.0, 18.0), vec2(140.0, 36.0));
        text.max.x = button_rect.left() - 8.0;
        skin::region(ui, button_rect, |ui| {
            let response = skin_button(ui, tex, assets, button, button_rect.size(), false);
            hover_sound(&response, actions);
            if response.clicked() {
                if let Some(b) = notice { state.open_bulletin(b, world, owner, actions); }
                else if let Some((quest, ..)) = trial { crate::ui_bulletins::open_quest(quest.id, state, actions); }
                else if let Some(pos) = focus {
                    state.show_town_panel = false;
                    actions.focus_pos = Some(pos);
                }
                actions.clicked_ui = true;
            }
        });
    }
    skin::fitted_caption(ui, text.with_max_y(text.center().y), Align2::LEFT_CENTER, &title, 17.0, 13.0, GOLD);
    skin::fitted_caption(ui, text.with_min_y(text.center().y), Align2::LEFT_CENTER, &detail, 15.0, 12.0, color);
    ui.interact(text, ui.id().with("town_stage"), Sense::hover()).on_hover_text(format!("{title}\n{detail}"));
}

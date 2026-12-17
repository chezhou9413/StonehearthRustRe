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
        0 => "即将".to_owned(),
        1..60 => format!("{minutes} 分钟后"),
        60..1440 => format!("{} 小时 {} 分钟后", minutes / 60, minutes % 60),
        _ => format!("{} 天 {} 小时后", minutes / 1440, minutes / 60 % 24),
    }
}

//显示模拟端已排定的下一步。炉火审核读取本城实际净值，不加每日招募的额外分数。
fn waiting(world: &GameWorld, owner: u8, tier: u8) -> (String, String) {
    let Some((stage, hours)) = world.next_town_step(owner) else {
        return if tier >= 3 {
            ("城镇晋升已完成".into(), "在加成页查看当前城镇的祝福".into())
        } else if tier == 0 {
            ("尚未建城".into(), "落营后等待建城来信".into())
        } else {
            (format!("{tier} 级城镇"), "等待本城先驱来信".into())
        };
    };
    let (title, event) = match stage {
        TownStep::Founding => ("建立城镇", "收到建城来信"),
        TownStep::HearthLetter => ("准备晋升二级", "收到炉火预告"),
        TownStep::HearthCheck => {
            let rule = world.town_trials(owner).invitation;
            let days = world.calendar.elapsed_days;
            let worth = world.players.iter().find(|p| p.player_id == owner).map_or(0, |p| p.net_worth);
            let title = if days >= rule.days && worth >= rule.worth { "炉火条件已满足" } else { "等待炉火邀请" };
            return (format!("{title} · {}复查", countdown(hours)),
                format!("已过天数 {days}/{}　城镇净值 {worth}/{}", rule.days, rule.worth));
        }
        TownStep::ShrineLetter => ("准备晋升三级", "收到纪念碑预告"),
        TownStep::ShrineExplanation => ("准备纪念碑试炼", "收到试炼说明"),
        TownStep::NewChoice => ("重新选择晋升路线", "收到新的宣言"),
        TownStep::Patron => ("城镇已升至三级", "收到守护者来信"),
        TownStep::Epilogue => ("城镇已升至三级", "收到晋升贺信"),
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
    let mut text = format!("已达成 {met}/{} 项", rows.len());
    if let Some(next) = rows.iter().find(|r| !r.met) {
        text.push_str(&format!("　{} {}/{}", next.label, next.current, next.target));
    } else if ready {
        text.push_str("　可以交付试炼");
    }
    ui.data_mut(|d| d.insert_temp(key, (now + 0.5, ready, text.clone())));
    (ready, text)
}

//试炼排在赠礼与旧贺信之前，直接跳到本城的需求清单，保留手动交付。
pub(super) fn draw(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    state: &mut UiState, owner: u8, actions: &mut UiActions) {
    let trial = world.campaigns.active_quests.iter().find_map(|q| match &q.objective {
        QuestObjective::TownUpgradeTrial { owner: town, target_tier, path_name, .. } if *town == owner =>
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
        (format!("晋升 {goal} 级 · {path}"), text, if ready { OK } else { WARN },
            if ready { "查看并交付" } else { "查看试炼" }, None)
    } else if let Some(b) = notice {
        let action = match b.kind {
            BulletinKind::CityTier if tier == 0 => "建城命名",
            BulletinKind::CityTier => "选择路线",
            _ => "阅读来信",
        };
        let title = if tier == 0 { "建立城镇".into() } else { format!("{tier} 级城镇 · 发展进度") };
        (title, b.title.clone(), Color32::WHITE, action, None)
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
        let crew = if names.is_empty() { "远征队员".into() } else { names.join("、") };
        let time = countdown(progress.hours_left);
        if progress.leaving {
            (format!("离场途中 · 最迟{time}完成"), crew, OK,
                "定位队员", Some(crew_pos.unwrap_or(progress.banner)))
        } else {
            (format!("远征欢送 · {time}启程"), crew, Color32::WHITE,
                "查看欢送", Some(progress.banner))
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

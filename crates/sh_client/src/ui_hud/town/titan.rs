use egui::{Ui, Vec2};
use sh_assets::AssetDatabase;
use sh_sim::campaigns_titan::TitanWorkshop;
use sh_sim::{ClanDispatch, GameWorld, QuestObjective, TitanGaryStage};

use crate::ui::UiActions;
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::skin_button;

//联机共用一场决战，主城派人和操控装置，其他玩家也能定位救援目标。
pub(super) fn draw(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, owner: u8, actions: &mut UiActions) {
    let crisis = &world.campaigns.titan;
    let defeated = world.campaigns.titan_gary == TitanGaryStage::Defeated;
    let active = world.campaigns.titan_gary == TitanGaryStage::Active;
    let slayer_pos = world.slayer_position();
    //按钮按当前面板可用宽度展开，避免长称号和倒计时在窄按钮内被裁断。
    let action_w = ui.available_width().min(380.0);
    let full_w = ui.available_width().min(560.0);
    if owner == 0 {
        for q in &world.campaigns.active_quests {
            match &q.objective {
                QuestObjective::DispatchSelection { mission: ClanDispatch::Workshop } => {
                    ui.label("请在任务面板选择四名居民，派往琥珀石工坊。");
                }
                QuestObjective::DispatchTimer { mission: ClanDispatch::Workshop, label, remaining_hours, .. } => {
                    ui.label(format!("琥珀石巨弩协作 · 余下 {remaining_hours:.1} 游戏小时"));
                    ui.label(format!("外派居民 · {label}"));
                }
                _ => {}
            }
        }
    }
    match &crisis.workshop {
        TitanWorkshop::Working { returns_at, .. } => {
            let left = ((returns_at - world.sim_time) / sh_sim::calendar::SIM_SECONDS_PER_HOUR).max(0.0);
            ui.label(format!("琥珀石氏族自行建造中 · 余下 {left:.1} 游戏小时"));
        }
        TitanWorkshop::AwaitingGift if owner == 0 => { ui.label("工坊已经完工。请在氏族来信中收取谢礼。"); }
        TitanWorkshop::Delivered if !defeated && slayer_pos.is_none() => {
            ui.label("巨弩已送达。请从家具面板摆放，收起或搬迁时暂停蓄能。");
        }
        _ => {}
    }
    if !defeated && let Some(pos) = slayer_pos {
        let text = if active {
            if crisis.firing > 0.0 {
                "定位琥珀石巨弩 · 发射中".to_string()
            } else {
                format!("定位琥珀石巨弩 · 蓄能 {}%", crisis.percent())
            }
        } else {
            "定位琥珀石巨弩 · 召唤后有 50% 能量".to_string()
        };
        if skin_button(ui, tex, assets, &text, Vec2::new(action_w, 31.0), false)
            .on_hover_text(text.as_str())
            .clicked()
        {
            actions.focus_pos = Some(pos);
            actions.small_click = true;
        }
    }
    if active {
        ui.label(world.titan_progress());
        let live_titan = world
            .hostiles
            .iter()
            .find(|m| m.kind == sh_sim::MonsterKind::TitanGary && m.hp > 0.0);
        if let Some(m) = live_titan {
            let label = format!("定位 · {}", crisis.name);
            if skin_button(ui, tex, assets, &label, Vec2::new(full_w, 31.0), false)
                .on_hover_text(label.as_str())
                .clicked()
            {
                actions.focus_pos = Some(m.pos.into());
                actions.small_click = true;
            }
        }
        if let Some((label, pos)) = world.titan_nearest_objective()
            && skin_button(ui, tex, assets, label, Vec2::new(action_w, 31.0), false)
                .on_hover_text(label)
                .clicked()
        {
            actions.focus_pos = Some(pos);
            actions.small_click = true;
        }
        //与模拟端发射校验保持一致，泰坦未现身、已倒下或发射期间禁用按钮并提示原因。
        if owner == 0 && slayer_pos.is_some() && (crisis.ready() || crisis.firing > 0.0) {
            let can_fire = crisis.ready() && live_titan.is_some();
            let fire_label = if crisis.firing > 0.0 { "琥珀石巨弩发射中" } else { "发射琥珀石巨弩" };
            let tip = if crisis.firing > 0.0 {
                "巨弩正在发射，完成后将重新开始蓄能"
            } else if crisis.arriving() {
                "泰坦尚未现身，现身后即可发射"
            } else {
                "泰坦已倒下，无需继续发射"
            };
            let resp = ui
                .add_enabled_ui(can_fire, |ui| {
                    skin_button(ui, tex, assets, fire_label, Vec2::new(action_w, 31.0), can_fire)
                })
                .inner
                .on_disabled_hover_text(tip);
            if can_fire && resp.clicked() {
                actions.player_commands.push(sh_sim::PlayerCommand::FireTitanSlayer);
                actions.small_click = true;
            }
        }
    }
    for target in &crisis.tentacles {
        let alive = world.hostiles.iter().any(|m| m.id == target.unit && m.hp > 0.0);
        if alive {
            let label = format!("定位 · {}", target.objective(world));
            if skin_button(ui, tex, assets, &label, Vec2::new(full_w, 31.0), false)
                .on_hover_text(label.as_str())
                .clicked()
            {
                actions.focus_pos = Some(target.pos);
                actions.select_target = Some(crate::ui::SelectedTarget::Hostile(target.unit));
                actions.small_click = true;
            }
        } else {
            let label = format!("已清除 · {}", target.target_name);
            ui.add_enabled_ui(false, |ui| {
                skin_button(ui, tex, assets, &label, Vec2::new(full_w, 31.0), false)
            })
            .inner
            .on_disabled_hover_text("该触手目标已消失，无需继续定位");
        }
    }
}

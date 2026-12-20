use sh_assets::i18n as lang;
use egui::{Ui, Vec2};
use sh_assets::AssetDatabase;
use sh_sim::campaigns_titan::TitanWorkshop;
use sh_sim::{ClanDispatch, GameWorld, QuestObjective, TitanGaryStage};

use crate::ui::UiActions;
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::skin_button;

//联机共用一场决战，召唤者派人和操控装置，其他玩家也能定位救援目标。
pub(super) fn draw(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, owner: u8, actions: &mut UiActions) {
    let crisis = &world.campaigns.titan;
    let device = &world.town(owner).story.titan;
    let defeated = world.titan_stage(owner) == TitanGaryStage::Defeated;
    let active = world.titan_stage(owner) == TitanGaryStage::Active;
    let slayer_pos = world.slayer_position(owner);
    //按钮按当前面板可用宽度展开，避免长称号和倒计时在窄按钮内被裁断。
    let action_w = ui.available_width().min(380.0);
    let full_w = ui.available_width().min(560.0);
    for q in world.campaigns.active_quests.iter().filter(|q| q.owner == owner) {
        match &q.objective {
            QuestObjective::DispatchSelection { mission: ClanDispatch::Workshop } => {
                ui.label(lang::tr("ui.hud.please_select_four_hearthlings_mission"));
            }
            QuestObjective::DispatchTimer { mission: ClanDispatch::Workshop, label, remaining_hours, .. } => {
                ui.label(lang::trf("ui.hud.amber_rock_cobble_remaining_game", &[format_args!("{remaining_hours:.1}")]));
                ui.label(lang::trf("ui.hud.external_hearthlings", &[format_args!("{label}")]));
            }
            _ => {}
        }
    }
    match &device.workshop {
        TitanWorkshop::Working { returns_at, .. } => {
            let left = ((returns_at - world.sim_time) / sh_sim::calendar::SIM_SECONDS_PER_HOUR).max(0.0);
            ui.label(lang::trf("ui.hud.amber_stones_building_their_own", &[format_args!("{left:.1}")]));
        }
        TitanWorkshop::AwaitingGift => { ui.label(lang::tr("ui.hud.workshop_completed_please_receive_thank")); }
        TitanWorkshop::Delivered if !defeated && slayer_pos.is_none() => {
            ui.label(lang::tr("ui.hud.crossbow_arrived_please_place_furniture"));
        }
        _ => {}
    }
    if !defeated && let Some(pos) = slayer_pos {
        let text = if active {
            if device.firing > 0.0 {
                lang::tr("ui.hud.positioning_amberstone_crossbow_launching").to_string()
            } else {
                lang::trf("ui.hud.positioning_amberstone_crossbow_energy", &[format_args!("{}", device.percent())])
            }
        } else {
            lang::tr("ui.hud.positioning_amberstone_crossbow_energy_after").to_string()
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
            let label = lang::trf("ui.hud.positioning", &[format_args!("{}", crisis.name)]);
            if skin_button(ui, tex, assets, &label, Vec2::new(full_w, 31.0), false)
                .on_hover_text(label.as_str())
                .clicked()
            {
                actions.focus_pos = Some(m.pos.into());
                actions.small_click = true;
            }
        }
        if let Some((label, pos)) = world.titan_nearest_objective(owner)
            && skin_button(ui, tex, assets, label, Vec2::new(action_w, 31.0), false)
                .on_hover_text(label)
                .clicked()
        {
            actions.focus_pos = Some(pos);
            actions.small_click = true;
        }
        //与模拟端发射校验保持一致，泰坦未现身、已倒下或发射期间禁用按钮并提示原因。
        if slayer_pos.is_some() && (device.ready() || device.firing > 0.0) {
            let can_fire = device.ready() && live_titan.is_some();
            let fire_label = if device.firing > 0.0 { lang::tr("ui.hud.amberstone_crossbow_motion") } else { lang::tr("ui.hud.fire_amberstone_crossbow") };
            let tip = if device.firing > 0.0 {
                lang::tr("ui.hud.crossbows_being_launched_when_they")
            } else if crisis.arriving() {
                lang::tr("ui.hud.titan_hasn_t_shown_up")
            } else {
                lang::tr("ui.hud.titan_s_down_we_don")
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
            let label = lang::trf("ui.hud.positioning", &[format_args!("{}", target.objective(world))]);
            if skin_button(ui, tex, assets, &label, Vec2::new(full_w, 31.0), false)
                .on_hover_text(label.as_str())
                .clicked()
            {
                actions.focus_pos = Some(target.pos);
                actions.select_target = Some(crate::ui::SelectedTarget::Hostile(target.unit));
                actions.small_click = true;
            }
        } else {
            let label = lang::trf("ui.hud.cleared", &[format_args!("{}", target.target_name)]);
            ui.add_enabled_ui(false, |ui| {
                skin_button(ui, tex, assets, &label, Vec2::new(full_w, 31.0), false)
            })
            .inner
            .on_disabled_hover_text(lang::tr("ui.hud.tentacle_s_gone_we_don"));
        }
    }
}

use sh_assets::i18n::ExpectText as _;
use super::{RunningState, dispatch_player_command};
use crate::audio::SfxKind;
use crate::ui::{SelectedTarget, ToolMode};
use glam::Vec3;
use sh_assets::AssetDatabase;
use sh_sim::PlayerCommand;

impl RunningState {
    //只有选中己方战士或小队时，地图右键才是战斗指令。
    pub(super) fn combat_selection(&self) -> Option<(u8, Option<u32>)> {
        if self.tool != ToolMode::Select || self.ui_state.mod_picker.is_some()
            || self.ui_state.editing_draft(self.tool, self.selected) { return None; }
        let selected = self.selected?;
        let party = selected.combat_party(&self.world, self.world.viewer)?;
        let citizen = if let SelectedTarget::Citizen(id) = selected { Some(id) } else { None };
        Some((party, citizen))
    }

    //右键快令和进攻工具按各自选定的单兵或小队检查猎手。
    pub(super) fn aiming_hunter(&self) -> bool {
        let (party, citizen) = if self.tool == ToolMode::PartyAttack {
            (self.ui_state.selected_party_idx, self.ui_state.ordering_citizen)
        } else if let Some(selection) = self.combat_selection() {
            selection
        } else { return false };
        self.world.can_order_hunt(self.world.viewer, party, citizen)
    }

    //友军和队旗不挡瞄准射线，地形和敌营围墙仍会挡住后方的目标。
    pub(super) fn aim_attack(&self, assets: &AssetDatabase, origin: Vec3, dir: Vec3) -> Option<SelectedTarget> {
        let limit = self.hover_hit.map_or(self.camera.far, |hit| hit.distance);
        self.pick_attack_target(assets, origin, dir, limit).map(|(target, _)| target)
    }

    //点名目标失效时取消本次下令，避免把一次锁敌误发成向后方地面进攻。
    pub(super) fn issue_order(&mut self, party_idx: u8, citizen_id: Option<u32>, mode: ToolMode, target: Option<SelectedTarget>) {
        if let (ToolMode::PartyAttack, Some(SelectedTarget::EnemyCampPiece(camp_id, part))) = (mode, target) {
            let data = self.world.resources.vanilla.as_ref().expect_text("client.app.camp_needs_battle_data");
            if !self.world.camp_scenery().any(|c| c.id == camp_id && c.attackable_piece(data, part)) {
                self.audio.play_ui(SfxKind::UiCancel);
                return;
            }
            let part = (!super::held(&self.keys_down, super::Hold::AttackGroup)).then_some(part);
            self.submit_order(party_idx, citizen_id, PlayerCommand::AttackCamp { party_idx, citizen_id, camp_id, part });
            return;
        }
        let entity = match (mode, target) {
            (ToolMode::PartyAttack, Some(SelectedTarget::Hostile(id))) => {
                let Some(enemy) = self.world.hostiles.iter().find(|m| m.id == id && self.world.can_target_enemy(m)) else {
                    self.audio.play_ui(SfxKind::UiCancel);
                    return;
                };
                Some((id, enemy.pos))
            }
            (ToolMode::PartyAttack, Some(SelectedTarget::WildCritter(id))) => {
                let Some(prey) = self.world.wild_critters.iter().find(|w| w.id == id && self.world.can_target_prey(w))
                    .filter(|_| self.aiming_hunter()) else {
                    self.audio.play_ui(SfxKind::UiCancel);
                    return;
                };
                Some((id, prey.pos))
            }
            (ToolMode::PartyDefend, Some(SelectedTarget::Citizen(id))) => self.world.citizens.iter()
                .find(|c| c.id == id && c.owner == self.world.viewer).map(|c| (id, c.pos.to_array())),
            _ => None,
        };
        let ground = self.hover_hit.map(|hit| {
            let cell = self.world.terrain.water_stand(hit.cell + hit.normal);
            (cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5)).to_array()
        });
        let Some(target_pos) = entity.map(|(_, pos)| pos).or(ground) else { return };
        let order_kind = match mode {
            ToolMode::PartyDefend => 1,
            ToolMode::PartyAttack if matches!(target, Some(SelectedTarget::WildCritter(_))) => 5,
            ToolMode::PartyAttack => 2,
            ToolMode::PartyMove => 4,
            _ => unreachable!(),
        };
        self.submit_order(party_idx, citizen_id, PlayerCommand::SetPartyOrder {
            party_idx, citizen_id, order_kind, target_pos, target_id: entity.map(|(id, _)| id),
        });
    }

    //显式进攻保留瞄准状态，右键退出时不会把刚下达的进攻覆盖成移动。
    fn submit_order(&mut self, party_idx: u8, citizen_id: Option<u32>, command: PlayerCommand) {
        dispatch_player_command(self, command);
        self.selected = Some(citizen_id.map(SelectedTarget::Citizen).unwrap_or(SelectedTarget::Party(party_idx)));
        if self.tool != ToolMode::PartyAttack {
            self.ui_state.ordering_citizen = None;
            self.tool = ToolMode::Select;
        }
        self.audio.play_ui(SfxKind::BannerGrab);
    }
}

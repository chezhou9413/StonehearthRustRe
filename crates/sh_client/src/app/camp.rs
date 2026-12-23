use sh_assets::i18n as lang;
use glam::{IVec3, Mat4};
use sh_sim::{PlayerCommand, PropKind, VoxelRayHit};

use super::{RunningState, dispatch_player_command, placement};
use crate::audio::SfxKind;
use crate::renderer::{CampPreview, OverlayBox};
use crate::ui::{SelectedTarget, ToolMode};

impl RunningState {
    //预览和确认使用同一套落营或单件搬迁判定。
    pub(super) fn camp_target(&self, hit: VoxelRayHit) -> Result<CampPreview, &'static str> {
        if hit.normal != IVec3::Y { return Err(lang::tr("client.app.please_point_surface")); }
        let cell = hit.cell + hit.normal;
        let turns = self.ui_state.placement_rot_steps.rem_euclid(4) as u8;
        if let ToolMode::MoveCampProp(id) = self.tool {
            let prop = self.world.props.iter().find(|p| p.id == id).ok_or(lang::tr("client.app.facility_longer_room"))?;
            if let Some(reason) = self.world.camp_move_error(self.world.viewer, prop, cell, turns) {
                return Err(reason);
            }
            Ok(CampPreview::Move { id, cell, turns })
        } else {
            let hearth = self.world.camp_hearth_cell(cell, turns)?;
            Ok(CampPreview::Land { cell, hearth, turns })
        }
    }

    //落营等服务器确认后再释放工具，搬迁后继续选中原来的实体。
    pub(super) fn submit_camp(&mut self) {
        let Some(hit) = self.hover_hit else { return };
        match self.camp_target(hit) {
            Err(reason) => placement::show_error(self, reason),
            Ok(CampPreview::Land { cell, turns, .. }) => {
                let cell = cell.to_array();
                let cmd = if self.world.viewer == 0 {
                    PlayerCommand::PlaceCampBanner {
                        cell, turns,
                        banner_style: self.world.pending_embark.as_ref().map_or(0, |p| p.banner_buff_idx),
                    }
                } else {
                    PlayerCommand::PlaceGuestCamp {
                        cell, turns,
                        loadout_key: self.embark.loadout_key.clone(), members: self.embark.guest_members(),
                        supplies: self.embark.supplies.clone(),
                    }
                };
                dispatch_player_command(self, cmd);
                if self.world.viewer == 0 && self.world.is_camp_placed {
                    self.tool = ToolMode::Select;
                    self.audio.play_ui(SfxKind::UiConfirm);
                }
            }
            Ok(CampPreview::Move { id, cell, turns }) => {
                dispatch_player_command(self, PlayerCommand::MoveCampProp { id, cell: cell.to_array(), turns });
                self.ui_state.placement_notice = None;
                self.tool = ToolMode::Select;
                self.selected = Some(SelectedTarget::CampProp(id));
                self.audio.play_ui(SfxKind::UiConfirm);
            }
        }
    }

    //直接选中时只旋转本城的这件设施，不影响另一件的位置和方向。
    pub(super) fn rotate_camp_prop(&mut self, id: u32, step: i32) {
        if !self.world.props.iter().any(|p| p.id == id && p.owner == self.world.viewer) { return; }
        dispatch_player_command(self, PlayerCommand::RotateCampProp { id, left: step > 0 });
        self.audio.play_ui(SfxKind::BuildRotate);
    }

    //蓝色标出营旗，金色标出整个火塘。无效目标显示实际受阻的占地。
    pub(super) fn camp_overlays(&self, cell: IVec3, result: Result<CampPreview, &'static str>, overlays: &mut Vec<OverlayBox>) {
        let mut draw = |kind: PropKind, cell: IVec3| {
            let (lo, hi) = kind.bounds(cell);
            let color = if result.is_err() { [1.0, 0.12, 0.07, 0.62] }
                else if kind == PropKind::Firepit { [0.95, 0.78, 0.22, 0.36] }
                else { [0.30, 0.85, 1.0, 0.45] };
            for z in lo.z..hi.z {
                for x in lo.x..hi.x {
                    overlays.push(OverlayBox { transform: Mat4::from_translation(IVec3::new(x, cell.y, z).as_vec3()), color });
                }
            }
        };
        if let ToolMode::MoveCampProp(id) = self.tool {
            if let Some(prop) = self.world.props.iter().find(|p| p.id == id) { draw(prop.kind, cell); }
        } else {
            draw(PropKind::CampStandard, cell);
            if let Ok(CampPreview::Land { hearth, .. }) = result { draw(PropKind::Firepit, hearth); }
        }
    }
}

use egui::vec2;
use glam::IVec3;
use sh_assets::building_template::BlockKind;

use super::*;
use crate::audio::SfxKind;
use crate::ui_build::WallHint;

//原版的三个单选项共用一份方块材质。只有选中墙块时才可以依次切换四个朝向。
pub(super) fn draw(layout: &Layout, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase,
                   state: &mut UiState, selected: Option<BlockKind>, actions: &mut UiActions, bounds: Rect) {
    let draft = &mut state.active_draft;
    let kind = selected.unwrap_or(draft.block_kind);
    let mut next = kind;
    layout.area(ctx, "building3_blocks", bounds, 4.0, |ui| {
        let area = ui.max_rect();
        skin::picture(ui, tex, assets, &format!("{BD3}/blocks_tool_context/images/tool-context-linework.png"), area);
        let rect = |x, y, w| Rect::from_min_size(area.min + vec2(x, y), vec2(w, 32.0));
        let wall = if matches!(kind, BlockKind::Wall(_)) { kind } else { BlockKind::Wall(IVec3::NEG_Z) };
        for (n, (value, text)) in [(BlockKind::Solid, "普通方块"), (BlockKind::Roof, "屋顶块"), (wall, "墙体块")]
            .into_iter().enumerate() {
            skin::region(ui, rect(5.0, 4.0 + n as f32 * 35.0, 106.0), |ui| {
                let mut active = kind == value;
                let radio = crate::ui_game_skin::radio(ui, tex, assets, text, &mut active, true);
                if layout.triggered(radio, BuildKey::Blocks(n)) { next = value; }
            });
        }
        if selected.is_some() && draft.block_cell_count() > 0 {
            let label = format!("已选 {} 格，拖金色箭头拉出或削减", draft.block_cell_count());
            super::line(ui, rect(124.0, 4.0, 298.0), &label, 15.0, PAPER_GOLD);
            super::line(ui, rect(124.0, 39.0, 298.0), "双击选连续面，按住 Shift 移动整件", 14.0, PAPER_BORDER);
        } else if selected.is_none() {
            skin::region(ui, rect(124.0, 4.0, 298.0), |ui| {
                ui.horizontal(|ui| {
                    ui.colored_label(PAPER_BORDER, "堆叠高度");
                    for h in [1, 2, 4, 6] {
                        if paper_btn(ui, &format!("{h}格"), draft.block_height == h, vec2(40.0, 26.0)).clicked() {
                            draft.block_height = h;
                            actions.sfx.push(SfxKind::BuildButton);
                        }
                    }
                });
            });
        }
        if let BlockKind::Wall(n) = kind {
            let direction = match n {
                IVec3::NEG_Z => "北", IVec3::NEG_X => "东", IVec3::Z => "南", _ => "西",
            };
            skin::region(ui, rect(124.0, 74.0, 154.0), |ui| {
                let cycle = paper_btn(ui, &format!("墙面朝{direction}　切换方向"), false, vec2(154.0, 28.0))
                    .on_hover_text("决定透视模式下从哪一侧隐藏这面墙");
                if layout.triggered(cycle, BuildKey::CycleWall) {
                    next = BlockKind::Wall(IVec3::new(n.z, 0, -n.x));
                }
            });
        }
    });
    if next == kind { return; }
    if selected.is_some() {
        state.custom_build.wall_hint = draft.change_block_kind(next).map(|(center, normal)| WallHint {
            owner: draft.selected_structure.unwrap(), revision: draft.revision,
            until: ctx.input(|i| i.time) + 2.0, center, normal,
        });
    } else {
        draft.block_kind = next;
    }
    state.custom_build.open_drawer(BuildDrawer::Materials);
    actions.sfx.push(SfxKind::BuildButton);
}

use sh_assets::i18n as lang;
use egui::vec2;
use glam::IVec3;
use sh_assets::building_template::BlockKind;

use super::*;
use crate::audio::SfxKind;
use crate::ui_build::WallHint;

pub(super) const WALL_KEYS: [&str; 4] = [
    "ui.build_designer.north", "ui.build_designer.east", "ui.build_designer.south", "ui.build_designer.west",
];

//墙段和墙块共用同一个切换顺序，自动朝向从北开始。
pub(super) fn next_wall(normal: Option<IVec3>) -> IVec3 {
    let normals = BlockKind::WALL_NORMALS;
    let index = normals.iter().position(|&n| Some(n) == normal);
    normals[index.map_or(0, |i| (i + 1) % normals.len())]
}

//三个单选项共用一份方块材质。只有选中墙块时才可以依次切换四个朝向。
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
        for (n, (value, text)) in [(BlockKind::Solid, lang::tr("ui.build_designer.basic_blocks")), (BlockKind::Roof, lang::tr("ui.build_designer.roof_blocks")), (wall, lang::tr("ui.build_designer.wall_blocks"))]
            .into_iter().enumerate() {
            skin::region(ui, rect(5.0, 4.0 + n as f32 * 35.0, 106.0), |ui| {
                let mut active = kind == value;
                let radio = crate::ui_game_skin::radio(ui, tex, assets, text, &mut active, true);
                if layout.triggered(radio, BuildKey::Blocks(n)) { next = value; }
            });
        }
        if selected.is_some() && draft.block_cell_count() > 0 {
            let label = lang::trf("ui.build_designer.selected_gale_drag_gold_arrow", &[format_args!("{}", draft.block_cell_count())]);
            super::line(ui, rect(124.0, 4.0, 298.0), &label, 15.0, PAPER_GOLD);
            super::line(ui, rect(124.0, 39.0, 298.0), lang::tr("ui.build_designer.double_click_continuous_side_hold"), 14.0, PAPER_BORDER);
        } else if selected.is_none() {
            skin::region(ui, rect(124.0, 4.0, 298.0), |ui| {
                ui.horizontal(|ui| {
                    ui.colored_label(PAPER_BORDER, lang::tr("ui.build_designer.stack_height"));
                    for h in [1, 2, 4, 6] {
                        if paper_btn(ui, &lang::trf("ui.build_designer.blocks", &[format_args!("{h}")]), draft.block_height == h, vec2(40.0, 26.0)).clicked() {
                            draft.block_height = h;
                            actions.sfx.push(SfxKind::BuildButton);
                        }
                    }
                });
            });
        }
        if let BlockKind::Wall(n) = kind {
            let index = BlockKind::WALL_NORMALS.iter().position(|&normal| normal == n).unwrap();
            let direction = lang::tr(WALL_KEYS[index]);
            skin::region(ui, rect(124.0, 74.0, 154.0), |ui| {
                let cycle = paper_btn(ui, &lang::trf("ui.build_designer.face_wall_toggle", &[format_args!("{direction}")]), false, vec2(154.0, 28.0))
                    .on_hover_text(lang::tr("ui.build_designer.determine_which_side_wall_hide"));
                if layout.triggered(cycle, BuildKey::CycleWall) {
                    next = BlockKind::Wall(next_wall(Some(n)));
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

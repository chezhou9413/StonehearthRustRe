use glam::{IVec2, IVec3};
use sh_assets::AssetDatabase;
use sh_assets::building_template::{BrushCache, BuildMaterial, BuildVoxelKind, WallView};

use super::draft::{BuildingDraft, DraftVoxel};

//在拖动预览中追加两端带柱的独立墙，提交预览时统一记录撤销。
#[allow(clippy::too_many_arguments)]
pub fn apply_wall_stroke(
    draft: &mut BuildingDraft,
    brushes: &mut BrushCache,
    assets: &AssetDatabase,
    min_xz: IVec2,
    max_xz: IVec2,
    base_y: i32,
    wall_height: i32,
    wall_brush: &str,
    column_brush: &str,
) {
    draft.select_part(None);
    let structure = draft.next_structure();
    let h = wall_height.clamp(2, 10);
    let span_x = max_xz.x - min_xz.x + 1;
    let span_z = max_xz.y - min_xz.y + 1;
    let normal = if span_x >= span_z { IVec3::Z } else { IVec3::X };
    draft.layout.walls.push(super::layout::Wall {
        a: IVec3::new(min_xz.x, base_y, min_xz.y),
        b: IVec3::new(max_xz.x, base_y, max_xz.y),
        owner: structure, peer: None, peer_side: None, free: true, normal, height: h,
        view_normal: draft.wall_facing,
        brush: wall_brush.into(), column: column_brush.into(),
    });
    let w_mat = assets.brushes.material_for_brush(wall_brush, BuildVoxelKind::Wall);
    let c_mat = assets.brushes.material_for_brush(column_brush, BuildVoxelKind::Column);
    for dy in 0..h {
        for z in min_xz.y..=max_xz.y {
            for x in min_xz.x..=max_xz.x {
                let is_end = (x == min_xz.x || x == max_xz.x) && (z == min_xz.y || z == max_xz.y);
                let (b, kind, mat) = if is_end {
                    (column_brush, BuildVoxelKind::Column, c_mat)
                } else {
                    (wall_brush, BuildVoxelKind::Wall, w_mat)
                };
                let col = brushes.sample_color(
                    &assets.vfs,
                    &assets.registry,
                    b,
                    (x - min_xz.x) + (z - min_xz.y),
                    dy,
                    0,
                    [0.38, 0.30, 0.22],
                );
                draft.voxels.insert(
                    IVec3::new(x, base_y + dy, z),
                    DraftVoxel {
                        structure,
                        color: col,
                        kind,
                        mat,
                        wall: WallView::new(draft.wall_facing.unwrap_or(normal), dy == 0),
                        brush: b.to_string(),
                    },
                );
            }
        }
    }
    draft.mesh_dirty = true;
}

//在预览中铺设地板或可加速的道路。
#[allow(clippy::too_many_arguments)]
pub fn apply_floor_stroke(
    draft: &mut BuildingDraft,
    brushes: &mut BrushCache,
    assets: &AssetDatabase,
    min_xz: IVec2,
    max_xz: IVec2,
    y: i32,
    brush: &str,
    is_road: bool,
) {
    draft.select_part(None);
    let structure = draft.next_structure();
    let kind = if is_road {
        BuildVoxelKind::Road
    } else {
        BuildVoxelKind::Floor
    };
    let mat = assets.brushes.material_for_brush(brush, kind);
    for z in min_xz.y..=max_xz.y {
        for x in min_xz.x..=max_xz.x {
            let col = brushes.sample_color(
                &assets.vfs,
                &assets.registry,
                brush,
                x - min_xz.x,
                0,
                z - min_xz.y,
                [0.28, 0.24, 0.20],
            );
            //接长道路时重叠部分只改花色，保留原路基和材料。
            let cell = IVec3::new(x, y, z);
            if is_road && let Some(old) = draft.voxels.get_mut(&cell) && old.kind == BuildVoxelKind::Road {
                old.color = col;
                old.brush = brush.to_owned();
                continue;
            }
            draft.voxels.insert(
                cell,
                DraftVoxel {
                    structure,
                    color: col,
                    kind,
                    mat,
                    wall: WallView::default(),
                    brush: brush.to_string(),
                },
            );
        }
    }
    draft.mesh_dirty = true;
}

//按当前高度预览自由堆放的普通方块、瓦片或墙格。
pub fn apply_blocks_stroke(
    draft: &mut BuildingDraft,
    brushes: &mut BrushCache,
    assets: &AssetDatabase,
    min_xz: IVec2,
    max_xz: IVec2,
    base_y: i32,
    brush: &str,
) {
    let h = draft.block_height.clamp(1, 10);
    let mat = assets.brushes.material_for_brush(brush, BuildVoxelKind::Block);
    draft.select_part(None);
    let structure = draft.next_structure();
    for dy in 0..h {
        let (kind, wall) = draft.block_kind.voxel(dy == 0);
        for z in min_xz.y..=max_xz.y {
            for x in min_xz.x..=max_xz.x {
                let col = brushes.sample_color(
                    &assets.vfs,
                    &assets.registry,
                    brush,
                    x - min_xz.x,
                    dy,
                    z - min_xz.y,
                    [0.42, 0.38, 0.34],
                );
                draft.voxels.insert(
                    IVec3::new(x, base_y + dy, z),
                    DraftVoxel {
                        structure,
                        color: col,
                        kind,
                        mat,
                        wall,
                        brush: brush.to_string(),
                    },
                );
            }
        }
    }
    draft.join_blocks(structure, draft.block_kind);
    draft.mesh_dirty = true;
}

//按笔画覆盖的方块应用当前选中的画刷，保持墙、柱和瓦的结构类型。
pub fn apply_paint_stroke(
    draft: &mut BuildingDraft,
    brushes: &mut BrushCache,
    assets: &AssetDatabase,
    cells: &std::collections::HashSet<IVec3>,
    target_brush: &str,
) {
    let mut started = false;
    //旧模板的自定义色按平面和立面区分默认材质，整笔只需各查一次。
    let flat = assets.brushes.material_for_brush(target_brush, BuildVoxelKind::Floor);
    let upright = assets.brushes.material_for_brush(target_brush, BuildVoxelKind::Wall);
    for &p in cells {
        let Some(dv) = draft.voxels.get(&p).filter(|v| v.brush != target_brush) else { continue };
        let color = if dv.kind == BuildVoxelKind::Roof {
            let Some(color) = brushes.sample_roof_color(&assets.vfs, &assets.registry, target_brush, p.x, p.z, dv.color)
                else { continue };
            color
        } else {
            brushes.sample_color(&assets.vfs, &assets.registry, target_brush, p.x, p.y, p.z, dv.color)
        };
        //整笔都落在透明格上时保留撤销和重做历史。
        if !started { draft.push_undo(); started = true; }
        let dv = draft.voxels.get_mut(&p).unwrap();
        dv.color = color;
        dv.mat = match dv.kind {
            BuildVoxelKind::Road => dv.mat,
            BuildVoxelKind::Floor | BuildVoxelKind::Block => flat,
            _ => upright,
        };
        dv.brush = target_brush.to_string();
        if let Some(roof) = draft.roofs.iter_mut().find(|r| r.structure == dv.structure) {
            roof.record_edit(p, dv, true);
        }
    }
    if !started { return; }
    draft.feedback = None;
    draft.mesh_dirty = true;
}

//读取实际命中体素的颜色和材质，避免把整幅墙纹复制到地板或立柱。
pub fn apply_eyedropper_click(
    draft: &BuildingDraft,
    hit_cell: IVec3,
    assets: &AssetDatabase,
) -> Option<String> {
    let dv = draft.voxels.get(&hit_cell)?;
    let rgb = dv.color.map(egui::ecolor::gamma_u8_from_linear_f32);
    Some(color_brush(assets, dv.kind, dv.mat, rgb))
}

//同一色号可能同时出现在木材和石材中。只复用能还原所选原料的画刷。
pub(crate) fn color_brush(assets: &AssetDatabase, kind: BuildVoxelKind, mat: BuildMaterial, rgb: [u8; 3]) -> String {
    if let Some(b) = assets.brushes.palette(kind, mat).iter().find(|b| {
        b.color_srgb == Some(rgb) && assets.brushes.material_for_brush(&b.uri, kind) == mat
    }) {
        return b.uri.clone();
    }
    let [r, g, b] = rgb;
    let tag = &assets.resources.building_resource(mat).tag;
    format!("#{r:02X}{g:02X}{b:02X}@{tag}")
}

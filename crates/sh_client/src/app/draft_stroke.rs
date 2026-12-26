use sh_assets::i18n as lang;
use sh_assets::{AssetDatabase, building_template::{BrushCache, BuildVoxelKind as Kind}};

use crate::build_editor::{self as editor, BuildingDraft};
use crate::ui_build::CustomBuildConfig;
use super::{SfxKind, ToolMode, area::MapArea};

//起笔位置决定楼层，量尺的两端决定实际覆盖范围。预览和最终草图使用相同的体素、开孔和音效选择。
#[allow(clippy::too_many_arguments)]
pub(super) fn stroke(draft: &mut BuildingDraft, before: &BuildingDraft, tool: ToolMode, area: MapArea, cfg: &CustomBuildConfig,
                     door: &str, terrain: &sh_sim::VoxelWorld, assets: &AssetDatabase, cache: &mut BrushCache)
                     -> Result<SfxKind, &'static str> {
    use ToolMode::*;
    let min = area.start.min(area.end);
    let max = area.start.max(area.end);
    let h = cfg.wall_height.clamp(2, 10);
    let (wall, column, floor, roof) = (&cfg.wall_brush, &cfg.column_brush, &cfg.floor_brush, &cfg.roof_brush);
    let first = draft.base_ground_y.is_none();
    draft.ensure_base_ground_y(area.min.y);
    let y = if first { draft.active_y(area.min.y) } else { area.min.y };
    let (brush, kind) = match tool {
        BuildCustomRoom => {
            editor::apply_room_stroke(draft, cache, assets, min, max, y, h, wall, column, floor,
                cfg.with_door, door, cfg.fuse_room, terrain)?;
            if cfg.with_roof {
                editor::apply_roof_stroke(draft, cache, assets, min, max, y + h + 1, wall, column, roof, terrain)?;
            }
            (wall, Kind::Wall)
        }
        BuildCustomWall => {
            if draft.voxels.iter().any(|(p,v)| (min.x..=max.x).contains(&p.x)
                && (min.y..=max.y).contains(&p.z) && (y+1..=y+h).contains(&p.y)
                && v.kind != Kind::Roof)
            {
                return Err(lang::tr("client.app.stand_alone_wall_cannot_cover"));
            }
            editor::apply_wall_stroke(draft, cache, assets, min, max, y + 1, h, wall, column);
            (wall, Kind::Wall)
        }
        BuildCustomFloor | BuildRoad => {
            editor::apply_floor_stroke(draft, cache, assets, min, max, y, floor, tool == BuildRoad);
            (floor, Kind::Floor)
        }
        BuildBlocks => {
            editor::apply_blocks_stroke(draft, cache, assets, min, max, y + 1, &cfg.block_brush);
            (&cfg.block_brush, Kind::Block)
        }
        BuildRoof => {
            let roof_y = if first { draft.roof_plane(y, h) } else { y + 1 };
            editor::apply_roof_stroke(draft, cache, assets, min, max, roof_y, wall, column, roof, terrain)?;
            (roof, Kind::Roof)
        }
        _ => return Err(lang::tr("client.app.current_tool_cannot_check_architecture")),
    };
    if matches!(tool, BuildCustomWall | BuildCustomFloor | BuildRoad | BuildBlocks) {
        draft.reflow_preview(before, cache, assets, terrain)?;
    }
    editor::check_geometry(&draft.voxels, &draft.fixtures, terrain, &assets.resources)?;
    if tool == BuildRoad { return Ok(SfxKind::BuildRoad); }
    Ok(SfxKind::BuildSurface(assets.brushes.material_for_brush(brush, kind)))
}

use std::collections::{HashMap, HashSet};

use glam::{IVec3, Vec3};
use sh_assets::vanilla::geomancy::{Geomancy, TerrainShape};
use sh_sim::{GameWorld, ResourceId};

use super::{MapMarks, MarkFace, Paint};

//每个方向只提取一次画刷外表面，切换地图或模组时随场景索引释放。
#[derive(Default)]
pub(crate) struct TerrainPreviews {
    shells: HashMap<(ResourceId, i32), Vec<MarkFace>>,
}

impl TerrainPreviews {
    //待施法订单和鼠标共用原版轮廓色，无法落地时标红。
    pub(crate) fn draw(&mut self, marks: &mut MapMarks, world: &GameWorld, kind: ResourceId,
        cell: IVec3, degrees: i32, owner: Option<u8>) {
        let meta = &world.resources.get(kind).meta;
        let Some(shape) = &meta.terrain_shape else { return; };
        let angle = degrees.rem_euclid(360);
        let rgb = match owner {
            None => [210, 40, 28],
            Some(owner) if world.players.len() > 1 => world.players.iter()
                .find(|p| p.player_id == owner).map_or([32, 96, 32], |p| p.color_rgb),
            Some(_) => [32, 96, 32],
        };
        let paint = Paint::new(rgb, 48, 200, 0.0);
        if matches!(meta.geomancy, Some(Geomancy::Block { .. })) && let Some(spec) = &meta.furniture {
            let (lo, hi) = spec.fixture_bounds(angle);
            marks.draft_box(cell + lo, cell + hi - IVec3::ONE, paint);
            return;
        }
        let faces = self.shells.entry((kind, angle)).or_insert_with(|| {
            let cells: HashSet<_> = shape.cells().map(|p| TerrainShape::turn(p, angle)).collect();
            let mut shell = MapMarks::default();
            shell.voxel_shell(shape.cells().map(|p| TerrainShape::turn(p, angle)),
                |p| cells.contains(&p), paint, None, 0.006);
            shell.visible
        });
        let offset = cell.as_vec3();
        marks.visible.extend(faces.iter().copied().map(|mut face| {
            face.origin = (Vec3::from_array(face.origin) + offset).to_array();
            face.fill = paint.fill;
            face.line = paint.line;
            face
        }));
    }
}

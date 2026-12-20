use sh_assets::i18n as lang;
use std::collections::{BTreeSet, HashSet};

use glam::IVec3;
use sh_assets::{AssetDatabase, building_template::BrushCache};
use sh_sim::VoxelWorld;

use super::BuildingDraft;

impl BuildingDraft {
    //按住 Shift 时连同上层和无其他支撑的侧附方块移除，红框和提交采用相同集合。
    pub fn removal_parts(&self, root: u32, include_supported: bool, terrain: &VoxelWorld) -> HashSet<u32> {
        let mut parts = if include_supported {
            self.supported_parts(root, |_| true, true, Some(terrain))
        } else { HashSet::new() };
        parts.insert(root);
        parts
    }

    //保留邻室的公共墙和楼板。先取下被移除构件上的配件，避免留下悬空门窗或丢掉原有涂色。
    pub fn remove_parts(&mut self, root: u32, include_supported: bool, terrain: &VoxelWorld, floor: &str,
                        assets: &AssetDatabase, cache: &mut BrushCache) -> Result<(), &'static str> {
        let parts = self.removal_parts(root, include_supported, terrain);
        let mut base = self.preview_copy();
        for (index, f) in self.fixtures.iter().enumerate().rev() {
            let spec = assets.resources.find(&f.uri).and_then(|id| assets.resources.get(id).meta.furniture.as_ref())
                .ok_or(lang::tr("client.build_editor.lack_positioning_data_accessories"))?;
            let cut_removed = f.wall_mounted && spec.portal_cut.is_some() && spec.fixture_cells(f.rotation_deg)
                .any(|d| self.layout.portal_fill.get(&(f.local_pos + d)).is_some_and(|v| parts.contains(&v.structure)));
            if cut_removed || self.fixture_loses_support(f, &parts, assets) {
                base.detach_fixture(index, &assets.resources)?;
            }
        }
        let mut next = base.snapshot();
        let mut levels = BTreeSet::new();
        next.layout.tiles.retain(|p, id| {
            if !parts.contains(id) { return true; }
            levels.insert(p.y);
            false
        });
        next.layout.stairs.retain(|id, _| !parts.contains(id));
        next.layout.walls.retain(|w| !w.free || !parts.contains(&w.owner));
        next.roofs.retain(|r| !parts.contains(&r.structure));
        for y in levels {
            let hint = base.layout.walls.iter().find(|w| w.a.y == y && !w.free)
                .ok_or(lang::tr("client.build_editor.find_outline_outer_wall_remove"))?;
            next.layout.outline(y, hint);
            base.rebuild_floors(&mut next, y, floor, assets, cache)?;
            base.rebuild_walls(&mut next, y, None, assets, cache)?;
        }
        next.voxels.retain(|_, v| !parts.contains(&v.structure));

        //跨越两件构件的家具可能失去一部分底面，直接落在地形上的家具继续保留。
        next.fixtures.retain(|f| {
            if f.wall_mounted { return true; }
            let Some(spec) = assets.resources.find(&f.uri).and_then(|id| assets.resources.get(id).meta.furniture.as_ref())
                else { return true };
            spec.fixture_support(f.rotation_deg, IVec3::Y)
                .all(|d| next.voxels.contains_key(&(f.local_pos + d)) || terrain.fixture_support_at(f.local_pos + d))
        });
        let before = self.fixtures.len();
        self.finish_part_edit(next, root, terrain, assets, cache)?;
        self.select_part(None);
        if self.voxels.is_empty() {
            self.layout = Default::default();
            self.roofs.clear();
            self.base_ground_y = None;
            self.floor_offset = 0;
        }
        self.feedback = Some(lang::trf("client.build_editor.removed_components_spare_parts_recoverable", &[format_args!("{}", parts.len()), format_args!("{}", before - self.fixtures.len())]));
        Ok(())
    }
}

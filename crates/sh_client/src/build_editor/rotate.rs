use sh_assets::i18n as lang;
use std::collections::{HashMap, HashSet};

use glam::IVec3;
use sh_assets::{AssetDatabase, building_template::{BrushCache, GridTransform}};
use sh_sim::GameWorld;

use super::{BuildingDraft, check_geometry, layout::Wall};

impl BuildingDraft {
    //周墙的旋转单位是所属房间。共墙优先采用点选时记录的一侧。
    fn turn_owner(&self, wall: &Wall) -> u32 {
        self.selected_structure.filter(|&id| wall.belongs(id)).unwrap_or(wall.owner)
    }

    //按各自的墙线或楼梯范围确定中心。挑檐、门窗和突出墙面的装饰不影响旋转轴。
    fn selected_turns(&self, steps: i32) -> HashMap<u32, GridTransform> {
        let mut ids: HashSet<_> = self.whole_parts().collect();
        for &i in &self.selected_walls {
            let wall = &self.layout.walls[i];
            if !wall.free { ids.insert(self.turn_owner(wall)); }
        }
        if ids.is_empty() { return HashMap::new(); }
        let mut bounds = HashMap::new();
        let corner = IVec3::X + IVec3::Z;
        for (&p, &id) in &self.layout.tiles {
            if !ids.contains(&id) { continue; }
            let (min, max) = bounds.entry(id).or_insert((p, p + corner));
            *min = (*min).min(p);
            *max = (*max).max(p + corner);
        }
        for roof in &self.roofs {
            if !ids.contains(&roof.structure) { continue; }
            for cell in &roof.cells {
                let p = IVec3::new(cell.x, roof.y, cell.y);
                let (min, max) = bounds.entry(roof.structure).or_insert((p, p));
                *min = (*min).min(p);
                *max = (*max).max(p);
            }
        }
        for (&id, flight) in &self.layout.stairs {
            if ids.contains(&id) { bounds.insert(id, (flight.shape.min, flight.shape.max - corner)); }
        }
        bounds.into_iter().map(|(id, (lo, hi))| (id, GridTransform::around_bounds(steps, lo, hi))).collect()
    }

    //同一物件既被直接选中又属于选中房间时，只跟房间转一次。
    pub fn rotate_selection(&mut self, steps: i32, world: &GameWorld, replacing: Option<u32>,
                            assets: &AssetDatabase, cache: &mut BrushCache) -> Result<(), &'static str> {
        let turns = self.selected_turns(steps);
        if turns.is_empty() && self.selected_fixtures.is_empty() {
            return Err(lang::tr("client.build_editor.please_select_room_room_wall"));
        }
        //禁止混选独立墙、独立楼板或自由方块时只转部分选区。
        let has_unrotatable = self.selected_walls.iter().any(|&i| {
            let wall = &self.layout.walls[i];
            wall.free || !turns.contains_key(&self.turn_owner(wall))
        }) || self.whole_parts().any(|id| !turns.contains_key(&id));
        if has_unrotatable {
            return Err(lang::tr("client.build_editor.selection_consists_independent_wall_floor"));
        }
        if steps.rem_euclid(4) == 0 { return Ok(()); }
        let independent: Vec<_> = self.selected_fixtures.iter().copied().filter(|&index| {
            self.fixture_transform(&self.fixtures[index], &turns, assets).is_none()
        }).collect();
        let mut next = self.snapshot();
        if !turns.is_empty() {
            self.transform_parts(&mut next, &turns, assets, cache)?;
            next.reflow_fixtures(self, cache, assets, &world.terrain)?;
            if next.fixtures.len() != self.fixtures.len() {
                return Err(lang::tr("client.build_editor.rotation_will_take_out_doors"));
            }
        }
        let mut preview = self.preview_from(next);
        preview.rotate_fixtures(&independent, steps, &world.resources)?;
        check_geometry(&preview.voxels, &preview.fixtures, &world.terrain, &world.resources)?;
        for (f, old) in preview.fixtures.iter().zip(&self.fixtures) {
            if f.local_pos == old.local_pos && f.rotation_deg == old.rotation_deg { continue; }
            let spec = world.resources.find(&f.uri).and_then(|id| world.resources.get(id).meta.furniture.as_ref())
                .ok_or(lang::tr("client.build_editor.lack_positioning_data_accessories"))?;
            if !(f.wall_mounted && spec.portal_cut.is_some()) && spec.fixture_cells(f.rotation_deg).any(|d| {
                let p = f.local_pos + d;
                world.terrain.is_blocked(p.x, p.y, p.z)
            }) {
                return Err(lang::tr("client.build_editor.when_rotated_furniture_would_pass"));
            }
            if let Some(reason) = world.draft_item_error(f, replacing, |p| preview.voxels.contains_key(&p)) { return Err(reason); }
        }
        //墙段编号可能被重新分配，按新端点找回共墙、分段柱两边的选区。
        preview.selected_walls.clear();
        for &i in &self.selected_walls {
            let mut edge = self.layout.walls[i].clone();
            let owner = self.turn_owner(&edge);
            if let Some(t) = turns.get(&owner) { t.wall(&mut edge); }
            preview.layout.matching_segments(owner, &edge, &mut preview.selected_walls);
        }
        if let Some((cfg, _, _)) = preview.selected_roof() { preview.roof_cfg = cfg.clone(); }
        let count = turns.len() + independent.len();
        preview.feedback = Some(lang::trf("client.build_editor.rotated_auxiliary_parts_transferred_components", &[format_args!("{count}")]));
        self.accept_preview(preview);
        Ok(())
    }
}

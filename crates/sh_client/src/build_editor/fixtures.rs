use sh_assets::i18n as lang;
use std::collections::{BTreeSet, HashMap, HashSet};
use glam::IVec3;
use sh_assets::{building_template::BlueprintFixture, defs::ResourceCatalog, vanilla::{fixtures::{WindowFrame, wall_rotation}, items::FurnitureSpec}};
use sh_sim::{VoxelRayHit, VoxelWorld};

use super::{BuildingDraft, draft::DraftVoxel};

//挂件可以横跨墙体与同向窗框，其他配件仍需要完整的墙面或底面。
pub(super) fn supported(voxels: &HashMap<IVec3, DraftVoxel>, terrain: &VoxelWorld, p: IVec3,
    normal: IVec3, spec: &FurnitureSpec, windows: &[WindowFrame]) -> bool {
    voxels.contains_key(&p) || terrain.supports_fixture(p, normal, spec)
        || spec.placeable_on_windows && windows.iter().any(|w| w.axis == normal.abs() && w.contains(p))
}

//楼板被移除时，之前被挡住的挑檐也需要重新检查地图边界和家具占地。
pub(crate) fn check_geometry(voxels: &HashMap<IVec3, DraftVoxel>, fixtures: &[BlueprintFixture],
    terrain: &VoxelWorld, catalog: &ResourceCatalog) -> Result<(), &'static str> {
    if voxels.keys().any(|p| !terrain.in_bounds(p.x, p.y, p.z)) {
        return Err(lang::tr("client.build_editor.structure_stench_will_get_out"));
    }
    let windows: Vec<_> = fixtures.iter().filter_map(|f| f.window_frame(catalog)).collect();
    for f in fixtures {
        let spec = catalog.find(&f.uri).and_then(|id| catalog.get(id).meta.furniture.as_ref())
            .ok_or(lang::tr("client.build_editor.lack_positioning_data_accessories"))?;
        check_fixture(voxels, f, spec, terrain, &windows)?;
    }
    check_fixture_overlap(fixtures, catalog)
}

//普通草图禁止配件重叠，带冲突导入的图纸需要标记每一对重叠的配件。
pub(super) fn check_fixture_overlap<'a>(fixtures: impl IntoIterator<Item = &'a BlueprintFixture>,
    catalog: &ResourceCatalog) -> Result<(), &'static str> {
    if overlapping_fixtures(fixtures, catalog).is_empty() { Ok(()) }
    else { Err(lang::tr("client.build_editor.overlay_spare_parts_existing_doors")) }
}

//沿横轴扫描原始方盒，贴边允许相邻，同一件家具的多个方盒可以相交。
fn overlapping_fixtures<'a>(fixtures: impl IntoIterator<Item = &'a BlueprintFixture>,
    catalog: &ResourceCatalog) -> BTreeSet<usize> {
    let mut conflicts = BTreeSet::new();
    let mut regions = Vec::new();
    for (i, f) in fixtures.into_iter().enumerate() {
        let Some(spec) = catalog.find(&f.uri).and_then(|id| catalog.get(id).meta.furniture.as_ref()) else { continue };
        let pos = f.local_pos.as_vec3();
        regions.extend(spec.exact_regions(f.rotation_deg).map(|(a, b)| (pos + a, pos + b, i, spec, f.local_pos.y)));
    }
    regions.sort_unstable_by(|a, b| a.0.x.total_cmp(&b.0.x));
    for (index, &(lo, hi, i, spec, y)) in regions.iter().enumerate() {
        for &(a, b, j, other, other_y) in &regions[index + 1..] {
            if a.x >= hi.x { break; }
            if y == other_y && spec.shares_floor(other) { continue; }
            if i != j && a.cmplt(hi).all() && b.cmpgt(lo).all() {
                conflicts.extend([i, j]);
            }
        }
    }
    conflicts
}

//门窗占开口内部，普通配件按实际接触面检查背板或底面。
fn check_fixture(voxels: &HashMap<IVec3, DraftVoxel>, f: &BlueprintFixture,
    spec: &FurnitureSpec, terrain: &VoxelWorld, windows: &[WindowFrame],
) -> Result<(), &'static str> {
    let normal = f.support_normal();
    if !(f.wall_mounted && spec.portal_cut.is_some())
        && !spec.fixture_support(f.rotation_deg, normal).all(|d|
            supported(voxels, terrain, f.local_pos + d, normal, spec, windows))
    {
        return Err(if f.wall_mounted { lang::tr("client.build_editor.back_wall_enough_carry_whole") } else { lang::tr("client.build_editor.continuous_floor_floor_bottom_furniture") });
    }
    for d in spec.fixture_cells(f.rotation_deg) {
        let p = f.local_pos + d;
        if !terrain.in_bounds(p.x, p.y, p.z) { return Err(lang::tr("client.build_editor.parts_beyond_map")); }
        if voxels.contains_key(&p) { return Err(lang::tr("client.build_editor.structure_will_pass_through_doors")); }
    }
    Ok(())
}

//翻转门扇时保持原洞口不变，双扇门的挂点可能需要移动一格。
fn flip_door(f: &mut BlueprintFixture, spec: &FurnitureSpec) {
    let old_min = spec.fixture_bounds(f.rotation_deg).0;
    f.rotation_deg = (f.rotation_deg + 180).rem_euclid(360);
    f.local_pos += old_min - spec.fixture_bounds(f.rotation_deg).0;
}

impl BuildingDraft {
    //只重查带冲突导入的图纸，移动、拆除、撤销和补墙后按新占格更新标记。
    pub fn refresh_conflicts(&mut self, world: &sh_sim::GameWorld) {
        let Some(conflicts) = &mut self.fixture_conflicts else { return };
        let catalog = &world.resources;
        let windows: Vec<_> = self.fixtures.iter().filter_map(|f| f.window_frame(catalog)).collect();
        *conflicts = overlapping_fixtures(&self.fixtures, catalog);
        for (i, f) in self.fixtures.iter().enumerate() {
            let spec = catalog.find(&f.uri).and_then(|id| catalog.get(id).meta.furniture.as_ref());
            if spec.is_none_or(|s| check_fixture(&self.voxels, f, s, &world.terrain, &windows).is_err()) {
                conflicts.insert(i);
            }
        }
    }

    //预览和正式下单都不允许带着标红配件开工。
    pub fn has_fixture_conflicts(&self) -> bool {
        self.fixture_conflicts.as_ref().is_some_and(|set| !set.is_empty())
    }

    //从实际命中的楼板或墙面计算摆放点，悬停与落笔使用相同的旋转、支撑和占用规则。
    pub fn fixture_at(&self, hit: VoxelRayHit, uri: &str, rotation: i32,
                      world: &sh_sim::GameWorld, replacing: Option<u32>) -> Result<BlueprintFixture, &'static str> {
        let (terrain, catalog) = (&world.terrain, &world.resources);
        let spec = catalog.find(uri).and_then(|id| catalog.get(id).meta.furniture.as_ref())
            .ok_or(lang::tr("client.build_editor.lack_placement_data_selected_furniture"))?;
        let check_site = |f: BlueprintFixture| {
            if let Some(reason) = world.draft_item_error(&f, replacing, |p| self.voxels.contains_key(&p)) { Err(reason) } else { Ok(f) }
        };
        if spec.portal_cut.is_some() && hit.normal.y == 0 {
            if !self.voxels.contains_key(&hit.cell) { return Err(lang::tr("client.build_editor.open_doors_windows_need_installed")); }
            let mut f = self.portal_at(hit, uri, spec, catalog)?;
            if spec.door.is_some() && rotation.rem_euclid(180) == 90 { flip_door(&mut f, spec); }
            return check_site(f);
        }
        let angle = if hit.normal == IVec3::Y && spec.placeable_on_ground {
            rotation
        } else if spec.placeable_on_walls {
            wall_rotation(hit.normal).ok_or(lang::tr("client.build_editor.please_select_wall_install_fittings"))?
        } else {
            return Err(lang::tr("client.build_editor.furniture_only_placed_horizontal_surface"));
        };
        let mut backing = hit.cell;
        if spec.placeable_on_windows && let Some(frame) = self.fixtures.iter().filter_map(|f| f.window_frame(catalog))
            .find(|w| w.contains(hit.cell)).or_else(|| terrain.window_at(hit.cell)) {
            backing = frame.align(hit.cell, hit.normal, spec);
        }
        let f = BlueprintFixture {
            local_pos: backing + hit.normal, uri: uri.into(), rotation_deg: angle,
            quality: self.fixture_quality, wall_mounted: hit.normal.y == 0,
        };
        //单件预览只核对本件与周边的冲突，避免旧模板里不相关的配件锁死整栋楼。
        let mut windows = Vec::new();
        for placed in &self.fixtures {
            if spec.placeable_on_windows && let Some(frame) = placed.window_frame(catalog) { windows.push(frame); }
            let Some(other) = catalog.find(&placed.uri).and_then(|id| catalog.get(id).meta.furniture.as_ref()) else { continue };
            if placed.local_pos.y == f.local_pos.y && spec.shares_floor(other) { continue; }
            let delta = (placed.local_pos - f.local_pos).as_vec3();
            if other.exact_regions(placed.rotation_deg).any(|(a, b)| spec.exact_regions(angle)
                .any(|(lo, hi)| (delta + a).cmplt(hi).all() && (delta + b).cmpgt(lo).all())) {
                return Err(lang::tr("client.build_editor.overlay_spare_parts_existing_doors"));
            }
        }
        check_fixture(&self.voxels, &f, spec, terrain, &windows)?;
        for d in spec.fixture_cells(angle) {
            let p = f.local_pos + d;
            if terrain.is_blocked(p.x, p.y, p.z) { return Err(lang::tr("client.build_editor.furniture_will_pass_through_terrain")); }
        }
        check_site(f)
    }

    //山墙沿屋檐伸缩时，开口和挂件都跟着承托它的墙面走。
    pub(super) fn slide_gable(&self, fixtures: &mut [BlueprintFixture], fill: &mut HashMap<IVec3, DraftVoxel>,
        id: u32, follows: impl Fn(IVec3) -> bool, delta: IVec3) -> Result<(), &'static str> {
        for f in fixtures.iter_mut().filter(|f| f.wall_mounted) {
            let p = f.local_pos;
            let backing = p - f.support_normal();
            let moves = match self.layout.portal_fill.get(&p) {
                Some(v) => v.structure == id && follows(p),
                None => follows(backing) && self.voxels.get(&backing).is_some_and(|v| v.structure == id),
            };
            if moves { f.local_pos += delta; }
        }
        let mut moved = HashMap::with_capacity(fill.len());
        for (p, v) in fill.drain() {
            let dest = if v.structure == id && follows(p) { p + delta } else { p };
            if moved.insert(dest, v).is_some() { return Err(lang::tr("client.build_editor.push_wall_make_doors_windows")); }
        }
        *fill = moved;
        Ok(())
    }

    //移出门窗时恢复原墙格，包括画刷和手绘颜色。山墙还要同步记录到屋面轮廓。
    pub(super) fn detach_fixture(&mut self, index: usize, catalog: &ResourceCatalog)
        -> Result<BlueprintFixture, &'static str> {
        let f = self.fixtures.get(index).ok_or(lang::tr("client.build_editor.please_re_select_accessories"))?;
        let spec = catalog.find(&f.uri).and_then(|id| catalog.get(id).meta.furniture.as_ref())
            .ok_or(lang::tr("client.build_editor.lack_positioning_data_accessories"))?;
        if f.wall_mounted && spec.portal_cut.is_some() {
            //先校验实际切口的全部原墙格都存在，避免失败时半回填。
            let cells: HashSet<_> = spec.fixture_cells(f.rotation_deg).map(|d| f.local_pos + d).collect();
            if cells.iter().any(|p| !self.layout.portal_fill.contains_key(p)) {
                return Err(lang::tr("client.build_editor.i_couldn_t_find_walls"));
            }
            for p in cells {
                let wall = self.layout.portal_fill.remove(&p).unwrap();
                if let Some(roof) = self.roofs.iter_mut().find(|r| r.structure == wall.structure) {
                    roof.uncover_wall(p, &wall, None);
                }
                self.voxels.insert(p, wall);
            }
        }
        Ok(self.fixtures.remove(index))
    }

    //移动或重开门窗后恢复原下标，其他已选配件不随数组增删而错位。
    fn reinsert_fixture(&mut self, index: usize, fixture: BlueprintFixture, catalog: &ResourceCatalog) -> bool {
        let portal = self.insert_fixture(fixture, catalog);
        self.fixtures[index..].rotate_right(1);
        portal
    }

    //拖动只移动按下的那一件，保留其品质和其他配件的选中状态。
    pub fn move_fixture(&mut self, index: usize, hit: VoxelRayHit, world: &sh_sim::GameWorld, replacing: Option<u32>)
        -> Result<Option<bool>, &'static str> {
        let old = self.detach_fixture(index, &world.resources)?;
        let rotation = if old.wall_mounted && world.resources.find(&old.uri)
            .and_then(|id| world.resources.get(id).meta.furniture.as_ref()).is_some_and(|s| s.door.is_some()) {
            90 * i32::from(wall_rotation(-hit.normal) == Some(old.rotation_deg))
        } else { old.rotation_deg };
        let mut new = self.fixture_at(hit, &old.uri, rotation, world, replacing)?;
        if old.local_pos == new.local_pos && old.rotation_deg == new.rotation_deg && old.wall_mounted == new.wall_mounted {
            return Ok(None);
        }
        new.quality = old.quality;
        Ok(Some(self.reinsert_fixture(index, new, &world.resources)))
    }

    //没有随房间转动的配件绕自身摆放点转向。门窗先一起回填，再按新朝向开孔。
    pub(super) fn rotate_fixtures(&mut self, indices: &[usize], step: i32, catalog: &ResourceCatalog)
        -> Result<(), &'static str> {
        let mut openings = Vec::new();
        for &index in indices.iter().rev() {
            let f = &mut self.fixtures[index];
            let spec = catalog.find(&f.uri).and_then(|id| catalog.get(id).meta.furniture.as_ref())
                .ok_or(lang::tr("client.build_editor.lack_positioning_data_accessories"))?;
            let angle = (f.rotation_deg + step * 90).rem_euclid(360);
            if f.wall_mounted && spec.door.is_some() {
                if step % 2 != 0 { flip_door(f, spec); }
            } else if f.wall_mounted && spec.portal_cut.is_some() {
                let old = self.detach_fixture(index, catalog)?;
                openings.push((index, old, spec, angle));
            } else {
                f.rotation_deg = angle;
            }
        }
        for (index, old, spec, angle) in openings.into_iter().rev() {
            let normal = sh_assets::vanilla::fixtures::wall_normal(angle);
            let hit = VoxelRayHit { cell: old.local_pos, normal, distance: 0.0 };
            let mut f = self.portal_at(hit, &old.uri, spec, catalog)?;
            f.quality = old.quality;
            self.reinsert_fixture(index, f, catalog);
        }
        Ok(())
    }

    //按倒序取下选中的配件，所有墙面和山墙回填共用一步撤销。
    pub fn remove_selected_fixtures(&mut self, catalog: &ResourceCatalog) -> Result<(), &'static str> {
        let mut next = self.preview_copy();
        for &index in self.selected_fixtures.iter().rev() {
            next.detach_fixture(index, catalog)?;
        }
        next.select_part(None);
        next.feedback = Some(lang::trf("client.build_editor.removed_spare_parts_removed_once", &[format_args!("{}", self.selected_fixtures.len())]));
        self.accept_preview(next);
        Ok(())
    }

    //确认落位后才写入撤销记录。
    pub fn place_fixture(&mut self, fixture: BlueprintFixture, catalog: &ResourceCatalog) -> bool {
        self.push_undo();
        self.insert_fixture(fixture, catalog)
    }
}

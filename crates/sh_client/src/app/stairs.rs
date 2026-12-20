use sh_assets::i18n as lang;
use glam::{IVec2, IVec3};
use sh_assets::{AssetDatabase, building_template::{BuildVoxelKind, stairs::{StairShape, StairStyle}}};
use super::{RunningState, SfxKind, area::MapArea, draft_tools};

impl RunningState {
    //贴墙时台阶朝向命中面，沿墙面外侧向下找到实际支点。平地使用三格宽、五格深的默认形状。
    pub(super) fn stair_target(&self) -> Result<StairShape, &'static str> {
        let draft = &self.ui_state.active_draft;
        let bad = lang::tr("client.app.point_surface_side_wall");
        let (o, d) = self.cursor_ray().ok_or(bad)?;
        let hit = draft_tools::surface_hit(draft, o, d, self.draft_ray_limit())
            .or(self.hover_hit).ok_or(bad)?;
        let n = hit.normal;
        if n.y < 0 { return Err(bad); }
        let terrain = &self.world.terrain;
        let occupied = |p: IVec3| draft.voxels.contains_key(&p) || terrain.is_blocked(p.x, p.y, p.z);
        let top = hit.cell + n;
        if occupied(top) { return Err(lang::tr("client.app.top_ladder_structure_ground_cover")); }
        let mut base = top;
        while base.y > 0 && !occupied(base - IVec3::Y) { base.y -= 1; }
        if base.y == 0 { return Err(lang::tr("client.app.s_support_below_stairs")); }
        let facing = if n.y == 0 { -n } else { draft.stairs_facing };
        let height = if base == top { 6 } else { top.y - base.y + 1 };
        let (a, b) = if base == top {
            let run = if facing.x != 0 { IVec3::new(5, 0, -3) } else { IVec3::new(3, 0, -5) };
            (base + IVec3::Z, base + IVec3::Z + run)
        } else {
            let adj = if facing.x != 0 { IVec3::Z } else { IVec3::ZERO };
            let upper = top.with_y(base.y) + facing.max(IVec3::ZERO) + adj;
            let cross = if facing.x == 0 { IVec3::X } else { -IVec3::Z };
            (upper - facing * height + cross * 3, upper)
        };
        let shape = StairShape {
            min: a.min(b), max: a.max(b), facing, height, stride: 1,
            style: if draft.stairs_hollow { StairStyle::Free } else { StairStyle::Block },
        };
        let mut conflict = false;
        shape.voxels(|p| { conflict |= occupied(p); });
        if conflict { return Err(lang::tr("client.app.steps_overlap_existing_structures_terrain")); }
        //逐列检查踏步与旋转后的配件。扶梯下的镂空处及矮踏步上方仍可容纳家具。
        for f in &draft.fixtures {
            let spec = self.world.resources.find(&f.uri)
                .and_then(|id| self.world.resources.get(id).meta.furniture.as_ref())
                .ok_or(lang::tr("client.app.lack_positioning_data_accessories"))?;
            for (lo, hi) in spec.rotated_regions(f.rotation_deg) {
                let (lo, hi) = (lo + f.local_pos, hi + f.local_pos);
                if lo.x >= shape.max.x || hi.x <= shape.min.x || lo.z >= shape.max.z || hi.z <= shape.min.z
                    || hi.y <= shape.min.y || lo.y >= shape.min.y + shape.depth() { continue; }
                shape.columns(|a, b| {
                    conflict |= (lo.x..hi.x).contains(&a.x) && (lo.z..hi.z).contains(&a.z)
                        && a.y < hi.y && b.y >= lo.y;
                });
                if conflict { return Err(lang::tr("client.app.parts_stairwell")); }
            }
        }
        Ok(shape)
    }

    //楼梯量尺与预览使用同一对边界，显示实际宽度和水平长度。
    pub(super) fn stair_area(&self) -> Option<MapArea> {
        if !self.pointer_in_world() { return None; }
        let shape = self.stair_target().ok()?;
        let min = shape.min - IVec3::Y;
        let max = shape.max - IVec3::ONE;
        Some(MapArea { min, max, start: IVec2::new(min.x, min.z), end: IVec2::new(max.x, max.z) })
    }

    //松开时保留工具以便连续放置，音效只在落笔成功后按材质选择。
    pub(super) fn place_stair(&mut self, assets: &AssetDatabase) {
        self.clear_marquee();
        let t = &self.world.terrain;
        let brush = &self.ui_state.custom_build.stairs_brush;
        let result = self.stair_target().and_then(|shape| self.ui_state.active_draft.set_stairs(
            None, shape, brush, t, assets, &mut self.brush_cache));
        let draft = &mut self.ui_state.active_draft;
        match result {
            Ok(()) => {
                draft.select_part(None);
                let material = assets.brushes.material_for_brush(brush, BuildVoxelKind::Stairs);
                self.audio.play_ui(SfxKind::BuildSurface(material));
            }
            Err(reason) => {
                draft.feedback = Some(reason.into());
                self.audio.play_ui(SfxKind::BuildError);
            }
        }
    }
}

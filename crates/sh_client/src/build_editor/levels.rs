use std::collections::{BTreeSet, HashMap};

use glam::IVec3;
use sh_assets::building_template::BuildVoxelKind as Kind;

use super::BuildingDraft;
use super::draft::DraftVoxel;

impl BuildingDraft {
    //楼板占一格，下一层落在墙顶之上。中间楼层沿用已有楼板和立柱的实际高度。
    fn levels(&self) -> BTreeSet<i32> {
        let mut levels = BTreeSet::from([0]);
        let Some(base) = self.base_ground_y else { return levels };
        let mut tops = HashMap::<u32, i32>::new();
        for (p, v) in &self.voxels {
            if v.kind == Kind::Floor {
                levels.insert(p.y - base);
            } else if v.kind == Kind::Column {
                let top = p.y + 1 - base;
                tops.entry(v.structure).and_modify(|h| *h = (*h).max(top)).or_insert(top);
            }
        }
        levels.extend(tops.into_values());
        levels
    }

    //键盘和高度菜单都按已绘楼层跳转，新楼层才使用当前画笔的墙高。
    pub fn step_floor(&mut self, direction: i32, wall_height: i32) {
        let levels = self.levels();
        let y = self.floor_offset;
        let stride = wall_height.clamp(2, 10) + 1;
        let next = if direction > 0 {
            levels.range(y + 1..).next().copied().unwrap_or(y + stride)
        } else if y > *levels.last().unwrap() {
            (y - stride).max(*levels.last().unwrap())
        } else {
            levels.range(..y).next_back().copied().unwrap_or(y - stride)
        };
        if next > 24 && !levels.contains(&next) { return; }
        self.floor_offset = next.max(-4);
        self.mesh_dirty = true;
        self.select_part(None);
    }

    //已有楼层按实际高度编号，未落笔的空层按当前墙高计数。
    pub fn floor_level_number(&self, wall_height: i32) -> i32 {
        let y = self.floor_offset;
        if y < 0 { return -1; }
        let levels = self.levels();
        let last = *levels.last().unwrap();
        let unbuilt = (y - last - 1).max(0) / (wall_height.clamp(2, 10) + 1);
        1 + levels.range(0..y).count() as i32 + unbuilt
    }

    //隐藏屋顶时一并裁去本层上方的房间，预览、拾取、开孔共用这个高度。
    pub fn ceiling(&self) -> i32 {
        if !self.hide_roof { return i32::MAX; }
        let Some(base) = self.base_ground_y else { return i32::MAX };
        self.levels().range(self.floor_offset + 1..).next().map_or(i32::MAX, |y| base + y)
    }

    //山墙和雉堞属于屋顶结构，隐藏时不拦截鼠标。
    pub fn visible_voxel(&self, p: IVec3, v: &DraftVoxel, ceiling: i32) -> bool {
        !self.hide_roof || (p.y < ceiling && v.kind != Kind::Roof
            && !self.roofs.iter().any(|r| r.structure == v.structure))
    }

    //门窗随开孔前的墙格裁剪，其他配件随背板或底面裁剪。地形上的独立家具只看高度。
    pub fn visible_fixture(&self, f: &sh_assets::building_template::BlueprintFixture, ceiling: i32) -> bool {
        if !self.hide_roof { return true; }
        if f.local_pos.y >= ceiling { return false; }
        if let Some(v) = self.layout.portal_fill.get(&f.local_pos) {
            return self.visible_voxel(f.local_pos, v, ceiling);
        }
        let support = f.local_pos - f.support_normal();
        self.voxels.get(&support).is_none_or(|v| self.visible_voxel(support, v, ceiling))
    }

    //手动画屋顶时优先落在当前房间的柱顶。
    pub fn roof_plane(&self, floor: i32, height: i32) -> i32 {
        self.levels().range(self.floor_offset + 1..).next()
            .map_or_else(|| floor + height.clamp(2, 10) + 1, |y| floor + y - self.floor_offset)
    }
}

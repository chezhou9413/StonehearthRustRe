use glam::IVec3;
use crate::GameWorld;
use crate::voxel_world::VoxelMaterial;

//单层矿带按起点和末端的闭区间铺设，直角处向后多铺一个半径。
struct Vein {
    lo: IVec3,
    hi: IVec3,
}

impl Vein {
    //折线段的终点也是下一段的起点。
    fn segment(start: IVec3, dir: IVec3, side: IVec3, length: i32, radius: i32, connect: bool) -> (Self, IVec3) {
        let end = start + dir * (length - 1);
        let a = start - side * radius - if connect { dir * radius } else { IVec3::ZERO };
        let b = end + side * radius;
        (Self { lo: a.min(b), hi: a.max(b) }, end)
    }
}

impl GameWorld {
    //原版短矿脉的折段上限可能小于十二，按两个端点之间的整数取值。
    fn ore_range(&mut self, a: i32, b: i32) -> i32 {
        a.min(b) + (self.next_rand_u32() % (a.abs_diff(b) + 1)) as i32
    }

    //把主矿体及水平分支埋进放置点下的四格采矿层，空洞、建筑、水体和基岩保持原状。
    pub(super) fn summon_ore(&mut self, cell: IVec3, mat: VoxelMaterial, count: [u32; 2],
        length: [u32; 2], radius: i32, lode: [u32; 2]) -> bool
    {
        let origin = cell - IVec3::Y * 4;
        let rx = self.ore_range(lode[0] as i32, lode[1] as i32);
        let rz = self.ore_range(lode[0] as i32, lode[1] as i32);
        let mut slices = vec![
            Vein { lo: IVec3::new(-rx, 0, -rz), hi: IVec3::new(rx, 3, rz) },
            Vein { lo: IVec3::new(-rx - 1, 1, -rz - 1), hi: IVec3::new(rx + 1, 2, rz + 1) },
        ];
        let n = self.ore_range(count[0] as i32, count[1] as i32);
        for _ in 0..n {
            let bent = self.next_rand_f32() < 0.5;
            let len = self.ore_range(length[0] as i32, length[1] as i32);
            let turn = self.ore_range(0, 3);
            let dir = super::rotate(IVec3::X, turn);
            let side = super::rotate(IVec3::Z, turn) * (2 * self.ore_range(0, 1) - 1);
            let start = IVec3::Y * self.ore_range(1, 2);
            if bent {
                let half = (length[0] / 2) as i32;
                let bend_at = self.ore_range(half, len - radius);
                let offset = self.ore_range(12, half);
                let (a, corner) = Vein::segment(start, dir, side, bend_at, radius, false);
                let (b, corner) = Vein::segment(corner, side, dir, offset, radius, true);
                let (c, _) = Vein::segment(corner, dir, side, len - bend_at + 1, radius, true);
                slices.extend([a, b, c]);
            } else {
                slices.push(Vein::segment(start, dir, side, len, radius, false).0);
            }
        }

        let mut placed = false;
        for slice in slices {
            for y in slice.lo.y..=slice.hi.y {
                for z in slice.lo.z..=slice.hi.z {
                    for x in slice.lo.x..=slice.hi.x {
                        let p = origin + IVec3::new(x, y, z);
                        if self.terrain.get(p.x, p.y, p.z).is_solid() {
                            placed |= self.cast_cell(p, mat, None);
                        }
                    }
                }
            }
        }
        placed
    }
}

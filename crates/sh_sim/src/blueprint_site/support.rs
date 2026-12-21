use std::collections::{HashMap, HashSet};

use glam::IVec3;
use sh_assets::building_template::{BuildVoxelKind, CompiledBlueprint};

use crate::{VoxelWorld, build_scheduler::fixed_support};

const SIDES: [IVec3; 4] = [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z];

//共面连接的结构只需一个固定支点。斜接的楼梯和屋面只能由低处承托高处。
#[derive(Default)]
struct Group {
    cells: Vec<(IVec3, BuildVoxelKind, bool)>,
    above: Vec<usize>,
}

//平移不改变蓝图内部的连接关系，切换模板或转向时才重新分组。
pub(super) struct SupportGroups(Vec<Group>);

impl SupportGroups {
    //先按面连通分块，再记录跨块的单向斜接。
    pub fn new(bp: &CompiledBlueprint, removed: &HashSet<IVec3>) -> Self {
        let index: HashMap<_, _> = bp.voxels.iter().enumerate().map(|(i, v)| (v.local, i)).collect();
        let mut labels = vec![usize::MAX; bp.voxels.len()];
        let mut groups = Vec::new();
        let mut stack = Vec::new();
        for start in 0..bp.voxels.len() {
            if labels[start] != usize::MAX { continue; }
            let mut group = Group::default();
            labels[start] = groups.len();
            stack.push(start);
            while let Some(i) = stack.pop() {
                let v = &bp.voxels[i];
                group.cells.push((v.local, v.kind, !removed.contains(&(v.local - IVec3::Y))));
                for d in SIDES.into_iter().chain([IVec3::Y, IVec3::NEG_Y]) {
                    if let Some(&j) = index.get(&(v.local + d)) && labels[j] == usize::MAX {
                        labels[j] = groups.len();
                        stack.push(j);
                    }
                }
            }
            groups.push(group);
        }
        for (i, v) in bp.voxels.iter().enumerate() {
            if !matches!(v.kind, BuildVoxelKind::Roof | BuildVoxelKind::Stairs) { continue; }
            for d in SIDES {
                if let Some(&j) = index.get(&(v.local + d - IVec3::Y)) && labels[i] != labels[j] {
                    groups[labels[j]].above.push(labels[i]);
                }
            }
        }
        for g in &mut groups {
            g.above.sort_unstable();
            g.above.dedup();
            g.cells.sort_unstable_by_key(|&(p, _, ground)| (!ground, p.y));
        }
        Self(groups)
    }

    //只用现场仍会保留的地形及永久建筑作支点，接地后跳过整块其余体素。
    pub fn unsupported(&self, terrain: &VoxelWorld, origin: IVec3, excluded: impl Fn(IVec3) -> bool)
        -> impl Iterator<Item = IVec3> + '_ {
        let mut supported = vec![false; self.0.len()];
        let mut stack = Vec::new();
        for (i, group) in self.0.iter().enumerate() {
            if supported[i] || !group.cells.iter().any(|&(p, kind, ground)|
                fixed_support(terrain, origin + p, kind, ground, &excluded)) { continue; }
            supported[i] = true;
            stack.push(i);
            while let Some(j) = stack.pop() {
                for &next in &self.0[j].above {
                    if !supported[next] {
                        supported[next] = true;
                        stack.push(next);
                    }
                }
            }
        }
        self.0.iter().zip(supported).filter(|(_, ok)| !ok)
            .flat_map(move |(group, _)| group.cells.iter().map(move |(p, _, _)| origin + *p))
    }
}

use glam::{IVec2, IVec3};
use serde::{Deserialize, Serialize};
use crate::GameWorld;
use crate::voxel_world::{FEATURE_BLOCK_SIZE, SETTLEMENT_WIDTH, scenery::{Scenery, Site}};

const STEP: i32 = FEATURE_BLOCK_SIZE as i32;
const SIDE: usize = SETTLEMENT_WIDTH.div_ceil(FEATURE_BLOCK_SIZE);
const _: () = assert!(SIDE <= u128::BITS as usize);

//每个场景只保存一份，多格占地通过索引共用同一个编号。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(super) enum Scenario {
    Landmark(Site),
    Ore(u32),
}

//每行的位图只标出仍需检查的地貌格，居民反复走过已探索区域时不再读取场景列表。
#[derive(Clone, Debug, Default)]
pub(super) struct Grid {
    rows: Vec<u128>,
    cells: Vec<Vec<usize>>,
    remaining: usize,
}

//起点包含、终点不包含，保留一行中与探索范围相交的地貌格。
fn mask(lo: i32, hi: i32) -> u128 {
    (u128::MAX << lo) & (u128::MAX >> (128 - hi))
}

impl super::Wildlife {
    //存档只复制还在等待发现的内容，展开后的地貌格索引留在运行中的世界。
    pub(crate) fn snapshot(&self) -> Self {
        Self {
            pending: self.pending.iter().copied().filter(Option::is_some).collect(),
            grid: Grid::default(),
            eggs: self.eggs.clone(),
            poll: self.poll,
            searches: self.searches.clone(),
        }
    }

    //取走同一场景的首个命中，其余地貌格的编号随后自然失效。
    fn visit(&mut self, center: IVec3, radius: i32, mut found: impl FnMut(Scenario)) {
        if self.grid.remaining == 0 { return; }
        let p = IVec2::new(center.x, center.z);
        let lo = (p - IVec2::splat(radius)).max(IVec2::ZERO) / STEP;
        let hi = ((p + IVec2::splat(radius + STEP)) / STEP).min(IVec2::splat(SIDE as i32));
        if lo.cmpge(hi).any() { return; }
        let range = mask(lo.x, hi.x);
        for z in lo.y as usize..hi.y as usize {
            let mut bits = self.grid.rows[z] & range;
            self.grid.rows[z] &= !range;
            while bits != 0 {
                let x = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                for id in std::mem::take(&mut self.grid.cells[z * SIDE + x]) {
                    if let Some(scene) = self.pending[id].take() {
                        self.grid.remaining -= 1;
                        found(scene);
                    }
                }
            }
        }
        if self.grid.remaining == 0 {
            self.pending = Vec::new();
            self.grid = Grid::default();
        }
    }
}

impl GameWorld {
    //新局只生成地表实体，矿床和需探索的场景先按地貌格登记。
    pub(crate) fn start_scenery(&mut self, scenery: Scenery) {
        let data = self.resources.vanilla.clone().expect("新局需要场景目录");
        self.place_landmark_entities(0, scenery.markers);
        self.wildlife.pending.extend((0..self.terrain.deposits.len()).map(|i| Some(Scenario::Ore(i as u32))));
        for site in scenery.sites {
            let spec = &data.landmarks.entries[site.index];
            if data.landmarks.categories[spec.category].revealed {
                self.wildlife.pending.push(Some(Scenario::Landmark(site)));
            } else {
                self.activate_scenario(site, 0);
            }
        }
        self.index_scenery().expect("新局场景应与当前地形及场景目录一致");
    }

    //存档只保存尚未激活的场景，索引在读档时重建。
    pub(crate) fn index_scenery(&mut self) -> Result<(), &'static str> {
        let catalog = &self.resources.vanilla.as_ref().expect("探索需要场景目录").landmarks;
        if self.wildlife.pending.is_empty() { return Ok(()); }
        let grid = &mut self.wildlife.grid;
        grid.remaining = self.wildlife.pending.len();
        grid.cells.resize_with(SIDE * SIDE, Vec::new);
        grid.rows.resize(SIDE, 0);
        for (id, scene) in self.wildlife.pending.iter().enumerate() {
            let (lo, hi) = match scene.ok_or("待发现场景缺失")? {
                Scenario::Ore(id) => {
                    let deposit = self.terrain.deposits.get(id as usize).and_then(Option::as_ref)
                        .ok_or("待发现矿床编号无效或已被激活")?;
                    (deposit.lo, deposit.hi)
                }
                Scenario::Landmark(site) => {
                    let spec = catalog.entries.get(site.index).ok_or("待发现场景编号无效")?;
                    let lo = site.origin / STEP;
                    (lo, lo + (spec.size + IVec2::splat(STEP - 1)) / STEP)
                }
            };
            if lo.min_element() < 0 || lo.cmpge(hi).any() || hi.max_element() > SIDE as i32 {
                return Err("待发现场景范围超出地图");
            }
            for z in lo.y as usize..hi.y as usize {
                grid.rows[z] |= mask(lo.x, hi.x);
                for x in lo.x as usize..hi.x as usize { grid.cells[z * SIDE + x].push(id); }
            }
        }
        Ok(())
    }

    //落旗时移除安全区重叠的休眠场景，已激活的地形和实体保持原状。
    pub(crate) fn exclude_camp_scenery(&mut self, cell: IVec3) {
        self.wildlife.visit(cell, STEP, |_| {});
    }

    //玩家共享探索进度，场景实体归最先进入范围的居民所属城镇。
    pub(crate) fn discover_scenery(&mut self) {
        if self.wildlife.grid.remaining == 0 { return; }
        let sight = self.resources.vanilla.as_ref().expect("探索需要地形规则").constants.battle.terrain_sight;
        let mut found = Vec::new();
        for c in &self.citizens {
            if self.on_expedition(c) { continue; }
            self.wildlife.visit(c.cell_pos(), sight as i32 + 8, |scene| found.push((scene, c.owner)));
        }
        if found.is_empty() { return; }
        for (scene, owner) in found {
            match scene {
                Scenario::Ore(id) => self.reveal_ore(id).expect("探索索引中的矿床只能激活一次"),
                Scenario::Landmark(site) => self.activate_scenario(site, owner),
            }
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }
}

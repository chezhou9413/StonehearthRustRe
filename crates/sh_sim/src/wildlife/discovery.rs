use sh_assets::i18n::{self as lang, ExpectText as _};
use std::collections::HashSet;
use glam::{IVec2, IVec3};
use serde::{Deserialize, Serialize};
use crate::GameWorld;
use crate::voxel_world::{FEATURE_BLOCK_SIZE, ore::Deposit, scenery::{Scenery, Site}};

const STEP: i32 = FEATURE_BLOCK_SIZE as i32;
const BITS: usize = u128::BITS as usize;

//每个场景只保存一份，多格占地通过索引共用同一个编号。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(super) enum Scenario {
    Landmark(Site),
    Ore(u32),
    Cavern(IVec2),
}

//每行的位图只标出仍需检查的地貌格，居民反复走过已探索区域时不再读取场景列表。
#[derive(Clone, Debug, Default)]
pub(super) struct Grid {
    side: usize,
    rows: Vec<u128>,
    cells: Vec<Vec<usize>>,
    remaining: usize,
}

//将半开区间按位图字切分，大地图跨越第 128 格时分两次检查。
fn masks(lo: usize, hi: usize) -> impl Iterator<Item = (usize, u128)> {
    (lo / BITS..hi.div_ceil(BITS)).map(move |word| {
        let x = word * BITS;
        (word, (u128::MAX << lo.saturating_sub(x)) & (u128::MAX >> (x + BITS).saturating_sub(hi)))
    })
}

impl super::Wildlife {
    //没有岩层标记的存档按探索记录辨认矿床布局。落营会移除矿床，编号可以有空缺。
    pub(crate) fn matches_ore_plan(&self, deposits: &[Option<Deposit>], known: &[u32]) -> bool {
        let mut pending = vec![false; deposits.len()];
        let mut unexplored = HashSet::new();
        for scene in self.pending.iter().flatten() {
            let Scenario::Ore(id) = *scene else { continue };
            let Some(Some(d)) = deposits.get(id as usize) else { return false };
            if std::mem::replace(&mut pending[id as usize], true) { return false; }
            for z in d.lo.y..d.hi.y {
                for x in d.lo.x..d.hi.x { unexplored.insert((x, z)); }
            }
        }
        if known.iter().any(|&id| pending.get(id as usize) != Some(&false)) { return false; }
        //同一格的场景会一起触发，已发现或落营移除的矿床至少有一格不再覆盖待发现矿床。
        deposits.iter().zip(pending).all(|(d, waiting)| waiting || d.as_ref().is_some_and(|d| {
            (d.lo.y..d.hi.y).any(|z| (d.lo.x..d.hi.x).any(|x| !unexplored.contains(&(x, z))))
        }))
    }

    //存档只复制还在等待发现的内容，展开后的地貌格索引留在运行中的世界。
    pub(crate) fn snapshot(&self) -> Self {
        Self {
            pending: self.pending.iter().copied().filter(Option::is_some).collect(),
            grid: Grid::default(),
            eggs: self.eggs.clone(),
            roe: self.roe.clone(),
            hives: self.hives.clone(),
            poll: self.poll,
            searches: self.searches.clone(),
        }
    }

    //取走同一场景的首个命中，其余地貌格的编号随后自然失效。
    fn visit(&mut self, center: IVec3, radius: i32, mut found: impl FnMut(Scenario)) {
        if self.grid.remaining == 0 { return; }
        let p = IVec2::new(center.x, center.z);
        let lo = (p - IVec2::splat(radius)).max(IVec2::ZERO) / STEP;
        let side = self.grid.side;
        let hi = ((p + IVec2::splat(radius + STEP)) / STEP).min(IVec2::splat(side as i32));
        if lo.cmpge(hi).any() { return; }
        for (word, range) in masks(lo.x as usize, hi.x as usize) {
            for z in lo.y as usize..hi.y as usize {
                let row = &mut self.grid.rows[z * side.div_ceil(BITS) + word];
                let mut bits = *row & range;
                *row &= !range;
                while bits != 0 {
                    let x = word * BITS + bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    for id in std::mem::take(&mut self.grid.cells[z * side + x]) {
                        if let Some(scene) = self.pending[id].take() {
                            self.grid.remaining -= 1;
                            found(scene);
                        }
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
        let data = self.resources.vanilla.clone().expect_text("sim.wildlife.new_bureau_needs_scene_catalogues");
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
        if self.resources.biomes[self.biome.slot as usize].cavern.is_some() {
            self.plan_cavern_nests();
        }
        self.index_scenery().expect_text("sim.wildlife.new_scenario_should_consistent_current");
    }

    //存档只保存尚未激活的场景，索引在读档时重建。
    pub(crate) fn index_scenery(&mut self) -> Result<(), &'static str> {
        let catalog = &self.resources.vanilla.as_ref().expect_text("sim.wildlife.exploration_needs_scene_catalogue").landmarks;
        if self.wildlife.pending.is_empty() { return Ok(()); }
        let grid = &mut self.wildlife.grid;
        grid.remaining = self.wildlife.pending.len();
        let side = (self.terrain.size_x() as usize).div_ceil(FEATURE_BLOCK_SIZE);
        grid.side = side;
        grid.cells.resize_with(side * side, Vec::new);
        grid.rows.resize(side * side.div_ceil(BITS), 0);
        for (id, scene) in self.wildlife.pending.iter().enumerate() {
            let (lo, hi) = match scene.ok_or(lang::tr("sim.wildlife.discover_missing_scene"))? {
                Scenario::Ore(id) => {
                    let deposit = self.terrain.deposits.get(id as usize).and_then(Option::as_ref)
                        .ok_or(lang::tr("sim.wildlife.found_invalid_activated"))?;
                    (deposit.lo, deposit.hi)
                }
                Scenario::Cavern(at) => (at / STEP, at / STEP + IVec2::ONE),
                Scenario::Landmark(site) => {
                    let spec = catalog.entries.get(site.index).ok_or(lang::tr("sim.wildlife.scene_number_valid_until_discovered"))?;
                    let lo = site.origin / STEP;
                    (lo, lo + (spec.size + IVec2::splat(STEP - 1)) / STEP)
                }
            };
            if lo.min_element() < 0 || lo.cmpge(hi).any() || hi.max_element() > side as i32 {
                return Err(lang::tr("sim.wildlife.discovered_scene_beyond_map"));
            }
            for z in lo.y as usize..hi.y as usize {
                for (word, range) in masks(lo.x as usize, hi.x as usize) {
                    grid.rows[z * side.div_ceil(BITS) + word] |= range;
                }
                for x in lo.x as usize..hi.x as usize { grid.cells[z * side + x].push(id); }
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
        let sight = self.resources.vanilla.as_ref().expect_text("sim.wildlife.exploration_requires_rules_terrain").constants.battle.terrain_sight;
        let mut found = Vec::new();
        for c in &self.citizens {
            if self.on_expedition(c) { continue; }
            self.wildlife.visit(c.cell_pos(), sight as i32 + 8, |scene| found.push((scene, c.owner)));
        }
        if found.is_empty() { return; }
        for (scene, owner) in found {
            match scene {
                Scenario::Ore(id) => self.reveal_ore(id).expect_text("sim.wildlife.mineral_deposits_exploration_index_only"),
                Scenario::Landmark(site) => self.activate_scenario(site, owner),
                Scenario::Cavern(at) => self.reveal_cavern_nest(at, owner),
            }
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }
}

use glam::{IVec2, IVec3};
use sh_assets::defs::ResourceCatalog;

use super::{ConstructionPhase, ConstructionSite, SiteVoxel};
use crate::nav::{EntityIndex, SpatialLayer};
use crate::{GameWorld, MAX_TOWNS};

//建筑按编号和水平占地查询，未竣工下标保持原数组顺序。
pub(crate) struct BuildingIndex {
    ids: EntityIndex,
    cells: SpatialLayer,
    pub(crate) open: Vec<usize>,
    pub(crate) worth: [u32; MAX_TOWNS],
}

impl Default for BuildingIndex {
    //所有城镇的建筑净值从零累计。
    fn default() -> Self {
        Self { ids: Default::default(), cells: Default::default(), open: Vec::new(), worth: [0; MAX_TOWNS] }
    }
}

//每个构件独立计价，竣工后只保留总额。
#[derive(Debug, Default, Clone, PartialEq)]
pub(super) struct BuildingValue {
    areas: Vec<u32>,
    total: u32,
}

//与造价规则一致，先按构件取整再相加。
fn value(n: u32, resources: &ResourceCatalog) -> u32 {
    let multiplier = resources.vanilla.as_ref().map_or(2.0, |v| v.constants.structure_worth);
    (f64::from(n) * multiplier).powf(0.7).round() as u32
}

//把同一地格上的所有楼层合并，再压成连续矩形。凹形建筑的空地和中庭仍保留空缺。
pub(super) fn projection(voxels: &[SiteVoxel]) -> std::sync::Arc<[(IVec2, IVec2)]> {
    if voxels.is_empty() { return Default::default(); }
    let (lo, hi) = voxels.iter().fold((IVec3::MAX, IVec3::MIN),
        |(a, b), v| (a.min(v.world_cell), b.max(v.world_cell)));
    let width = (hi.x - lo.x + 1) as usize;
    let mut occupied = vec![false; width * (hi.z - lo.z + 1) as usize];
    for v in voxels {
        let p = v.world_cell - lo;
        occupied[p.z as usize * width + p.x as usize] = true;
    }
    let mut rectangles: Vec<(IVec2, IVec2)> = Vec::new();
    for (row, cells) in occupied.chunks_exact(width).enumerate() {
        let z = lo.z + row as i32;
        let mut left = lo.x;
        for span in cells.chunk_by(|a, b| a == b) {
            let right = left + span.len() as i32 - 1;
            if span[0] {
                if let Some((a, b)) = rectangles.last_mut() && a.x == left && b.x == right && b.y + 1 == z {
                    b.y = z;
                } else {
                    rectangles.push((IVec2::new(left, z), IVec2::new(right, z)));
                }
            }
            left = right + 1;
        }
    }
    rectangles.into()
}

impl ConstructionSite {
    //拆除时只保留尚在现场的水平投影。
    pub(crate) fn refresh_territory(&mut self) {
        self.territory = projection(&self.voxels);
    }

    //首次载入和拆除后按仍在原位的格子重算这栋建筑。
    pub(crate) fn recount_structure(&mut self, resources: &ResourceCatalog) {
        if self.territory.is_empty() || self.phase == ConstructionPhase::Demolishing {
            self.refresh_territory();
        }
        let areas = &mut self.value.areas;
        areas.clear();
        for voxel in self.voxels.iter().filter(|v| v.placed) {
            let id = voxel.structure as usize;
            if areas.len() <= id { areas.resize(id + 1, 0); }
            areas[id] += 1;
        }
        self.value.total = areas.iter().filter(|&&n| n != 0).map(|&n| value(n, resources)).sum();
        if self.phase == ConstructionPhase::Completed { self.release_work_data(); }
    }

    //收架和撤离完成后不再保留临时通道、工单和地基明细。
    fn release_work_data(&mut self) {
        self.plan = Default::default();
        self.unveil = None;
        self.paused_resume_phase = None;
        self.value.areas = Vec::new();
        self.scaffolds = Vec::new();
        self.ladders = Vec::new();
        self.clear_nodes = Vec::new();
        self.excavation = Vec::new();
        self.unreachable_cells = Vec::new();
        self.missing_reason = None;
    }
}

impl BuildingIndex {
    //联机增量保留原下标和城镇归属时，只替换这一栋的账面金额。
    pub(crate) fn replace_value(&mut self, old: &ConstructionSite, new: &ConstructionSite) {
        let total = &mut self.worth[new.owner as usize];
        *total = *total - old.value.total + new.value.total;
    }

    //一次连续砌筑只涉及同一个构件，只结算新旧面积的差额。
    pub(crate) fn built(&mut self, site: &mut ConstructionSite, structure: u32, count: u32, resources: &ResourceCatalog) {
        let areas = &mut site.value.areas;
        let id = structure as usize;
        if areas.len() <= id { areas.resize(id + 1, 0); }
        let prev = areas[id];
        areas[id] += count;
        let delta = value(areas[id], resources) - value(prev, resources);
        site.value.total += delta;
        self.worth[site.owner as usize] += delta;
    }

    //跨多个网格的建筑在覆盖的每个桶内只出现一次。
    fn insert(&mut self, i: usize, site: &ConstructionSite) {
        self.ids.insert(site.id, i);
        self.cells.insert_span(i, site.origin.as_vec3(), (site.origin + site.size - IVec3::ONE).as_vec3());
        if site.phase != ConstructionPhase::Completed { self.open.push(i); }
        self.worth[site.owner as usize] += site.value.total;
    }
}

impl GameWorld {
    //载入、替换或删除会改变数组下标或占地。普通落锤不重建空间索引。
    pub(crate) fn rebuild_building_index(&mut self) {
        let index = &mut self.spatial.buildings;
        index.ids.clear();
        index.cells.reset(self.terrain.size_x(), self.terrain.size_z());
        index.open.clear();
        index.worth.fill(0);
        for (i, site) in self.buildings.iter().enumerate() { index.insert(i, site); }
        self.spatial.layout.buildings += 1;
    }

    //新图纸只追加一条记录，第一栋同时初始化网格。
    pub(crate) fn register_blueprint(&mut self, i: usize) {
        if i == 0 { self.spatial.buildings.cells.reset(self.terrain.size_x(), self.terrain.size_z()); }
        self.spatial.buildings.insert(i, &self.buildings[i]);
        self.spatial.layout.buildings += 1;
    }

    //瞬间建造或逐层拆除时，只修正目标建筑的净值。
    pub(crate) fn recount_building(&mut self, i: usize) {
        let site = &mut self.buildings[i];
        let total = &mut self.spatial.buildings.worth[site.owner as usize];
        *total -= site.value.total;
        site.recount_structure(&self.resources);
        *total += site.value.total;
    }

    //普通收尾和即时竣工共用同一条退出施工队列的路径。
    pub(crate) fn complete_building(&mut self, i: usize) {
        let site = &mut self.buildings[i];
        site.phase = ConstructionPhase::Completed;
        site.release_work_data();
        self.spatial.buildings.open.retain(|&j| j != i);
        self.spatial.layout.buildings += 1;
    }

    //设计、在建、暂停和拆除中的建筑仍需要参与现场查询。
    pub fn unfinished_buildings(&self) -> impl Iterator<Item = &ConstructionSite> {
        self.spatial.buildings.open.iter().map(|&i| &self.buildings[i])
    }

    //客户端只同步工地的动态网格，布局变化时再检查竣工街区。
    pub fn unfinished_building_indices(&self) -> &[usize] { &self.spatial.buildings.open }

    //按稳定编号取得可用于分字段借用的数组下标。
    pub fn building_index(&self, id: u32) -> Option<usize> { self.spatial.buildings.ids.get(id) }

    //编号不存在时表示建筑已经被拆除。
    pub fn building(&self, id: u32) -> Option<&ConstructionSite> {
        self.building_index(id).map(|i| &self.buildings[i])
    }

    //取消工单时按编号释放目标建筑上的预约。
    pub(crate) fn building_mut(&mut self, id: u32) -> Option<&mut ConstructionSite> {
        let i = self.building_index(id)?;
        Some(&mut self.buildings[i])
    }

    //只筛选占地覆盖查询范围的桶，精确碰撞仍由调用方按体素或设施判断。
    pub(crate) fn building_candidates(&self, lo: IVec2, hi: IVec2) -> Vec<usize> {
        self.spatial.buildings.cells.in_rect(lo, hi)
    }

    //点选与透视遮罩共用空间索引，重叠时沿用原来的顺序和高度容差。
    pub fn buildings_at(&self, cell: IVec3) -> impl Iterator<Item = &ConstructionSite> {
        self.spatial.buildings.cells.at(cell.x, cell.z).iter().map(|&i| &self.buildings[i]).filter(move |site| {
            let p = cell - site.origin;
            p.x >= 0 && p.x < site.size.x && p.z >= 0 && p.z < site.size.z
                && p.y >= -1 && p.y <= site.size.y + 1
        })
    }
}

use sh_assets::i18n::ExpectText as _;
mod access;
mod demand;
mod gathering;
mod work;
pub use access::HarvestBlock;
pub(crate) use demand::{HarvestChoices, HarvestDemand};

use std::collections::BTreeSet;

use glam::{IVec2, IVec3, Vec3};

use crate::resources::{HarvestKind, HarvestNode};
use crate::world::GameWorld;

//按编号查找采集点。派工按标记的编号排序，交换删除不会改变等距目标的先后次序。
#[derive(Default)]
pub(crate) struct HarvestIndex {
    pub(crate) ids: crate::nav::EntityIndex,
    marked: BTreeSet<u32>,
    regrowing: BTreeSet<u32>,
}

impl HarvestIndex {
    //远端采集点移除或换行时一并撤回标记和再生记录。
    pub(crate) fn unregister(&mut self, id: u32) {
        self.ids.remove(id);
        self.marked.remove(&id);
        self.regrowing.remove(&id);
    }

    //派工时按标记顺序一次取出下标，同轮居民共享候选。
    pub(crate) fn marked_indices(&self) -> impl ExactSizeIterator<Item = usize> {
        self.marked.iter().map(|&id| self.ids.get(id).expect_text("sim.harvest.marked_collection_point_should_exist"))
    }

    //读档或整批替换采集点后，按实际状态重建索引。
    pub(crate) fn rebuild(&mut self, nodes: &[HarvestNode]) {
        self.ids.rebuild(nodes, |n| n.id);
        self.marked.clear();
        self.regrowing.clear();
        for node in nodes {
            if node.harvest_owner.is_some() || node.depleted {
                self.sync_activity(node);
            }
        }
    }

    //联机同步和采集结束共用这一处登记，计时变化不会重复排入队列。
    pub(crate) fn sync_activity(&mut self, node: &HarvestNode) {
        if node.harvest_owner.is_some() {
            self.marked.insert(node.id);
        } else {
            self.marked.remove(&node.id);
        }
        if node.depleted && node.regrow_timer > 0.0 {
            self.regrowing.insert(node.id);
        } else {
            self.regrowing.remove(&node.id);
        }
    }

    //手动框选可以接管本城尚未派工的自动采摘，保留其他城镇和工地的标记。
    pub(crate) fn request_pick(&mut self, node: &mut HarvestNode, owner: u8) -> bool {
        if let Some(town) = node.harvest_owner {
            if town != owner || !node.auto_harvest || node.clear_permanently || node.reserved_by.is_some() { return false; }
            node.auto_harvest = false;
        } else {
            self.set_marked(node, Some(owner));
        }
        true
    }

    //撤销采集时释放预约和永久清除标记，避免后续采摘误拔植株。
    pub(crate) fn set_marked(&mut self, node: &mut HarvestNode, owner: Option<u8>) {
        node.harvest_owner = owner;
        if owner.is_none() {
            node.auto_harvest = false;
            node.reserved_by = None;
            node.clear_permanently = false;
            node.plan = None;
            node.uproot = false;
        }
        self.sync_activity(node);
    }

    //只推进已经枯竭且可再生的植物。
    pub(crate) fn step_regrow(&mut self, nodes: &mut [HarvestNode], dt: f32, requests: &mut [crate::scheduler::LaborRequests]) {
        self.regrowing.retain(|&id| {
            let node = &mut nodes[self.ids.get(id).expect_text("sim.harvest.regenerative_collection_points_should_exist")];
            node.regrow_timer -= dt;
            if node.regrow_timer > 0.0 { return true; }
            node.depleted = false;
            //再生只恢复果实，保留尚未砍完的树干耐久。
            if node.durability <= 0.0 { node.durability = 1.0; }
            node.regrow_timer = 0.0;
            if let Some(owner) = node.harvest_owner {
                requests[owner as usize].harvest += 1;
            }
            false
        });
    }
}

impl HarvestNode {
    //采集物占用自身碰撞体，能穿过的低矮植物只占植株所在格。
    pub(crate) fn occupied_bounds(&self) -> (IVec3, IVec3) {
        self.collision_bounds().unwrap_or((self.cell, self.cell + IVec3::ONE))
    }

    //返回采集物覆盖的地面半开区间，无碰撞体的丝绸草也占一个农田格。
    pub(crate) fn footprint_bounds(&self) -> (IVec2, IVec2) {
        let (min, max) = self.occupied_bounds();
        (IVec2::new(min.x, min.z), IVec2::new(max.x, max.z))
    }

    //枚举需要登记或释放的地面格。
    pub(crate) fn footprint_cells(&self) -> impl Iterator<Item = IVec2> {
        let (min, max) = self.footprint_bounds();
        (min.y..max.y).flat_map(move |z| (min.x..max.x).map(move |x| IVec2::new(x, z)))
    }
}

impl GameWorld {
    //放置搜索从范围内随机一格开始，沿行回绕一周并跳过内圈。
    pub(crate) fn placement_cells(&mut self, origin: IVec3, min: i32, max: i32) -> impl Iterator<Item = IVec3> + use<> {
        let width = max * 2 + 1;
        let x = (self.next_rand_f32() * width as f32) as i32;
        let z = (self.next_rand_f32() * width as f32) as i32;
        let first = x + width * z;
        (first..first + width * width).filter_map(move |idx| {
            let x = idx % width - max;
            let z = idx / width % width - max;
            (x.abs().max(z.abs()) >= min).then_some(origin + IVec3::new(x, 0, z))
        })
    }

    //界面选中和运行中的任务共用编号查找。
    pub fn harvest_node(&self, id: u32) -> Option<&HarvestNode> {
        self.harvest_index.ids.get(id).map(|i| &self.harvest_nodes[i])
    }

    //取消后可能已有其他居民接手，只有当前预约人可以继续赶路或采集。
    pub(crate) fn reserved_harvest(&self, id: u32, worker: &crate::Citizen) -> Option<usize> {
        self.harvest_index.ids.get(id).filter(|&i| {
            let node = &self.harvest_nodes[i];
            node.reserved_by == Some(worker.id) && node.harvest_owner == Some(worker.work_player()) && node.ready_for_work()
        })
    }

    //仅归还指定居民持有的预约。
    pub(crate) fn release_harvest(&mut self, id: u32, worker: u32) {
        if let Some(i) = self.harvest_index.ids.get(id)
            && self.harvest_nodes[i].reserved_by == Some(worker)
        {
            self.harvest_nodes[i].reserved_by = None;
        }
    }

    //已标记的目标包括居民正在处理的采集点。
    pub fn marked_harvest_nodes(&self) -> impl ExactSizeIterator<Item = &HarvestNode> {
        self.harvest_index.marked_indices().map(|i| &self.harvest_nodes[i])
    }

    //预检完整占地，用于一次性布置整片种植区，岩堆的底面还需处于同一高度。
    pub(crate) fn harvest_site_free(&self, kind: HarvestKind, cell: IVec3) -> bool {
        let column = IVec2::new(cell.x, cell.z);
        !self.terrain.scenery_footprints.iter().any(|(min, max)| column.cmpge(*min).all() && column.cmple(*max).all())
            && self.harvest_footprint_free(kind, cell)
    }

    //地标画刷可以在自身预留区内放置植株，仍须检查碰撞和占地。
    pub(crate) fn harvest_footprint_free(&self, kind: HarvestKind, cell: IVec3) -> bool {
        let collision = kind.collision_offsets().map(|(min, max)| (cell + min, cell + max));
        let (min, max) = collision.unwrap_or((cell, cell + IVec3::ONE));
        let is_boulder = kind.uses_pickaxe();
        for z in min.z..max.z {
            for x in min.x..max.x {
                if (min.y..max.y).any(|y| {
                    let p = IVec3::new(x, y, z);
                    self.is_plot_blocked_by_obstacle(p) || self.stockpile_lookup.contains_key(&p)
                        || self.farm_lookup.contains_key(&p)
                })
                {
                    return false;
                }
                if is_boulder && (self.terrain.surface_y(x, z) != Some(cell.y - 1)
                    || !self.terrain.is_walkable(x, cell.y, z))
                {
                    return false;
                }
            }
        }
        if self.dropped_items.iter().any(|item| item.cell.cmpge(min).all() && item.cell.cmplt(max).all()) {
            return false;
        }
        //开局散布时没有工地。开局后生成的植株须避开已预留的家具和房屋。
        (self.furniture.is_empty() && self.buildings.is_empty()) || !self.tree_growth_overlaps_plan(min, max)
    }

    //在空闲的地块登记采集点、阻挡体和可采集范围。
    pub(crate) fn try_spawn_harvest_node(
        &mut self,
        kind: HarvestKind,
        cell: IVec3,
        yaw: f32,
        scale: f32,
    ) -> bool {
        if !self.harvest_site_free(kind, cell) { return false; }
        self.insert_harvest_node(kind, cell, yaw, scale);
        true
    }

    //读档与联机整批换入采集点时，同步重建编号和空间索引。
    pub(crate) fn rebuild_harvest_index(&mut self) {
        self.harvest_index.rebuild(&self.harvest_nodes);
        let layer = &mut self.spatial.harvest_nodes;
        layer.reset(self.terrain.size_x(), self.terrain.size_z());
        for n in &self.harvest_nodes { layer.insert(n.id as usize, n.cell.x, n.cell.z); }
    }

    //空间桶只筛水平范围，采集和美观度各自核对高度与精确距离。
    pub(crate) fn nearby_harvest_nodes(&self, center: Vec3, radius: f32) -> impl Iterator<Item = &HarvestNode> {
        let mut ids = Vec::new();
        self.spatial.harvest_nodes.query_radius(center, radius, &mut ids);
        ids.into_iter().map(|id| self.harvest_node(id as u32).expect_text("sim.harvest.spatial_index_index_numbering_acquisition"))
    }

    //天然采集点和已验过落点的栽种任务共用编号、碰撞与占地登记。
    pub(crate) fn insert_harvest_node(&mut self, kind: HarvestKind, cell: IVec3, yaw: f32, scale: f32) -> u32 {
        let yaw = kind.map_yaw(yaw);
        let collision = kind.collision_offsets().map(|(min, max)| (cell + min, cell + max));
        let pos = if let Some((min, max)) = collision.filter(|_| kind.uses_pickaxe()) {
            Vec3::new(
                (min.x + max.x) as f32 * 0.5,
                cell.y as f32,
                (min.z + max.z) as f32 * 0.5,
            )
        } else {
            cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5)
        };
        let node = HarvestNode {
            id: self.alloc_entity_id(),
            kind,
            cell,
            pos,
            yaw,
            scale,
            durability: kind.durability_in(&self.resources, self.biome),
            renewal_period: self.renewal_period(kind),
            quality: crate::storage::ItemQuality::Normal,
            pollinated_until: 0,
            depleted: false,
            regrow_timer: 0.0,
            spread: None,
            planted_by: None,
            harvest_owner: None,
            auto_harvest: false,
            uproot: false,
            clear_permanently: false,
            plan: None,
            reserved_by: None,
        };
        if let Some((start, end)) = collision {
            self.terrain.add_collision_box(start, end);
        }
        let (lo, hi) = node.occupied_bounds();
        self.terrain.update_harvest_space(lo, hi, true);
        let id = node.id;
        if self.harvest_nodes.is_empty() {
            self.spatial.harvest_nodes.reset(self.terrain.size_x(), self.terrain.size_z());
        }
        self.spatial.harvest_nodes.insert(id as usize, cell.x, cell.z);
        self.harvest_index.ids.insert(id, self.harvest_nodes.len());
        self.harvest_nodes.push(node);
        self.spatial.layout.nodes += 1;
        id
    }

    //收起整株与普通采摘共用派工和取消流程，服务端重新检查植株归属及预约。
    pub(crate) fn request_uproot(&mut self, owner: u8, node_id: u32, target: Option<u32>) {
        let Some(i) = self.harvest_index.ids.get(node_id) else { return; };
        let node = &mut self.harvest_nodes[i];
        if node.harvest_owner.is_some() || node.reserved_by.is_some()
            || node.transplant_item(&self.resources, self.biome, owner).is_none() { return; }
        node.uproot = true;
        node.plan = target.map(crate::resources::HarvestPlan::Transplant);
        self.harvest_index.set_marked(node, Some(owner));
        if !node.depleted { self.labor_requests[owner as usize].harvest += 1; }
    }

    //移除已经解除通行碰撞的采集物并释放占地。
    pub(crate) fn finish_harvest_removals(&mut self, ids: &BTreeSet<u32>) {
        if ids.is_empty() { return; }
        self.growing_saplings.retain(|s| !ids.contains(&s.id));
        for t in &mut self.towns { t.story.gm.alterations.retain(|id, _| !ids.contains(id)); }
        self.spatial.layout.nodes += 1;
        for &id in ids {
            let index = &mut self.harvest_index;
            let i = index.ids.get(id).expect_text("sim.harvest.collection_sites_cleared_should_exist");
            let node = index.ids.swap_remove_at(&mut self.harvest_nodes, i, |n| n.id);
            self.wildlife.roe.remove(&id);
            self.wildlife.hives.remove(&id);
            self.spatial.harvest_nodes.remove(id as usize, node.cell.x, node.cell.z);
            index.marked.remove(&id);
            index.regrowing.remove(&id);
            let (lo, hi) = node.occupied_bounds();
            self.terrain.update_harvest_space(lo, hi, false);
            for cell in node.footprint_cells() {
                for y in lo.y..hi.y {
                    if let Some(id) = self.farm_zone_at(IVec3::new(cell.x, y, cell.y))
                        && let Ok(i) = self.farm_zones.binary_search_by_key(&id, |z| z.id)
                    {
                        self.farm_requests[self.farm_zones[i].owner as usize] = true;
                    }
                }
            }
        }
    }

    //普通采集改成永久清障时，原采集者未必能接这项工作。
    pub(crate) fn mark_for_clearing(&mut self, index: usize, owner: u8) {
        let node = &mut self.harvest_nodes[index];
        if !node.can_clear(owner) || node.uproot { return; }
        node.plan = None;
        if node.harvest_owner.is_none() { self.harvest_index.set_marked(node, Some(owner)); }
        if node.clear_permanently { return; }
        node.clear_permanently = true;
        self.labor_requests[node.harvest_owner.unwrap() as usize].clear += 1;
        if let Some(id) = node.reserved_by && let Some(i) = self.citizens.iter().position(|c| c.id == id) {
            self.interrupt_disabled_work(i);
        }
    }

    //单株命令按编号派发，避免同一列不同高度的其他植株被误清。
    pub(crate) fn request_clear_node(&mut self, owner: u8, id: u32) {
        if let Some(i) = self.harvest_index.ids.get(id) {
            self.mark_for_clearing(i, owner);
        }
    }

    //返回仍需居民清理的障碍，供工地等待指定对象。
    pub(crate) fn clear_matching_harvest(&mut self, owner: u8, matches: impl Fn(&crate::HarvestNode) -> bool) -> Vec<u32> {
        let mut pending = Vec::new();
        for i in 0..self.harvest_nodes.len() {
            let node = &self.harvest_nodes[i];
            if !matches(node) { continue; }
            pending.push(node.id);
            self.mark_for_clearing(i, owner);
        }
        pending
    }

    //按地面格查询自然障碍，供派工、农田面板和渲染共用。
    pub fn is_plot_blocked_by_obstacle(&self, plot_cell: IVec3) -> bool {
        self.terrain.harvest_at(plot_cell)
    }
}

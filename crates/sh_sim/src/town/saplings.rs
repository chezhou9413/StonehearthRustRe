use sh_assets::i18n::ExpectText as _;
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::landmarks::GrowthStep;

use crate::calendar::SIM_SECONDS_PER_HOUR;
use crate::farming::GrowthDeadline;
use crate::{GameWorld, HarvestKind, HarvestNode, ResourceId};

//从播种或栽下树苗起沿用同一个采集点编号，物种、朝向和采集进度由采集点保管。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GrowingSapling {
    pub id: u32,
    pub owner: Option<u8>,
    pub cell: IVec3,
    timer: GrowthDeadline,
}

impl GameWorld {
    //种子和树苗共用加载时编译的首阶段编号。
    pub(crate) fn sapling_species(&self, id: ResourceId) -> Option<u16> {
        self.resources.vanilla.as_ref()?.landmarks.saplings.get(&id).copied()
    }

    //已栽植株的下一阶段直接读取实际到期时间。
    pub fn next_plant_growth(&self, node: &HarvestNode) -> Option<(&str, f32)> {
        let HarvestKind::Flora { species, .. } = node.kind else { return None };
        let flora = &self.resources.vanilla.as_ref()?.landmarks.flora;
        let step = flora[species as usize].growth.as_ref()?;
        let sapling = self.growing_saplings.iter().find(|s| s.id == node.id)?;
        Some((&flora[step.next_for(node.id) as usize].node.name, sapling.timer.remaining_hours(self.tick_count)))
    }

    //按实体定义抽取本阶段的模拟秒数，固定周期不消耗随机数。
    fn tree_period(&mut self, growth: &GrowthStep) -> f32 {
        let fraction = if growth.spread > 0.0 { self.next_rand_f32() } else { 0.0 };
        growth.duration(fraction) * SIM_SECONDS_PER_HOUR
    }

    //工人交付后才开始生长，交付前只有安装预约。
    pub(crate) fn plant_sapling(&mut self, owner: u8, species: u16, cell: IVec3, yaw: f32, quality: crate::storage::ItemQuality) {
        let resources = self.resources.clone();
        let plant = &resources.vanilla.as_ref().unwrap().landmarks.flora[species as usize];
        let kind = HarvestKind::flora(species, plant, yaw);
        let growth = plant.growth.as_ref();
        let id = self.insert_harvest_node(kind, cell, yaw, plant.scale);
        let node = self.harvest_nodes.last_mut().expect_text("sim.town.new_plant_already_list");
        node.planted_by = Some(owner);
        node.quality = quality;
        if let Some(step) = growth { self.schedule_plant_growth(id, cell, Some(owner), step); }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //天然幼株沿用群系与天气的生长速度，只有人工种植才应用城镇加成。
    pub(crate) fn schedule_plant_growth(&mut self, id: u32, cell: IVec3, owner: Option<u8>, step: &GrowthStep) {
        let rate = self.crop_clock_rate() * owner.map_or(1.0, |p| self.town(p).crop_growth_mult());
        let timer = GrowthDeadline::after(self.tick_count as f64, self.tree_period(step), rate);
        self.growing_saplings.push(GrowingSapling { id, owner, cell, timer });
    }

    //新树干只能覆盖旧树自己的碰撞区，避开建筑、活物、其他植株和地上的货物。
    fn tree_fits(&self, tree: &HarvestNode, next: HarvestKind) -> bool {
        let cell = tree.cell;
        let (lo, hi) = next.collision_offsets().unwrap_or((IVec3::ZERO, IVec3::ONE));
        let (min, max) = (cell + lo, cell + hi);
        if !self.terrain.fixture_support_at(cell - IVec3::Y) || self.tree_growth_overlaps_plan(min, max) {
            return false;
        }
        let old = tree.collision_bounds();
        let (old_min, old_max) = tree.occupied_bounds();
        for z in min.z..max.z {
            for x in min.x..max.x {
                for y in min.y..max.y {
                    let p = IVec3::new(x, y, z);
                    let own = p.cmpge(old_min).all() && p.cmplt(old_max).all();
                    if !own && self.is_plot_blocked_by_obstacle(p) { return false; }
                    if self.terrain.blocked_for_move(p, usize::from(own && old.is_some())) { return false; }
                }
            }
        }
        let inside = |p: IVec3| p.cmpge(min).all() && p.cmplt(max).all();
        let person = |cell: IVec3| inside(cell) || inside(cell + IVec3::Y);
        !self.citizens.iter().any(|c| person(c.cell_pos()))
            && !self.travelers.iter().any(|t| person(t.pos.floor().as_ivec3()))
            && !self.livestock.iter().any(|a| inside(Vec3::from_array(a.pos).floor().as_ivec3()))
            && !self.wild_critters.iter().any(|a| inside(Vec3::from_array(a.pos).floor().as_ivec3()))
            && !self.dropped_items.iter().any(|d| inside(d.cell))
    }

    //在原位更新碰撞与再生周期。树木保留砍伐进度，腐烂和落种会撤销旧产物的采集标记。
    fn advance_tree(&mut self, index: usize, next: u16) {
        let node = &self.harvest_nodes[index];
        let resources = self.resources.clone();
        let plant = &resources.vanilla.as_ref().unwrap().landmarks.flora[next as usize];
        let kind = HarvestKind::flora(next, plant, node.yaw);
        if !self.tree_fits(node, kind) { return; }
        //果树在两轮结果之间仍会长大，保留本轮剩余等待时间和采摘标记。
        let fruit_tree = plant.node.timber.is_some()
            && node.kind.landscape(&resources, self.biome).is_some_and(|p| p.timber.is_some());
        let growing_tree = fruit_tree || node.kind.is_tree() && kind.is_tree();
        let spent = if growing_tree { node.kind.durability_in(&resources, self.biome) - node.durability } else { 0.0 };
        let renewal_period = self.renewal_period(kind);
        let node = &mut self.harvest_nodes[index];
        let (lo, hi) = node.occupied_bounds();
        self.terrain.update_harvest_space(lo, hi, false);
        if let Some((min, max)) = node.collision_bounds() { self.terrain.remove_collision_box(min, max); }
        if !growing_tree && node.harvest_owner.is_some() { self.harvest_index.set_marked(node, None); }
        node.kind = kind;
        node.renewal_period = renewal_period;
        if !fruit_tree { node.regrow_timer = 0.0; }
        node.durability = (plant.node.durability as f32 - spent).max(1.0);
        node.scale = plant.scale;
        if let Some((min, max)) = node.collision_bounds() { self.terrain.add_collision_box(min, max); }
        let (lo, hi) = node.occupied_bounds();
        self.terrain.update_harvest_space(lo, hi, true);
        self.spatial.layout.nodes += 1;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //清除城镇时一起移除已栽种的植株及其阻挡区，成熟后仍保留归属。
    pub(crate) fn clear_growing_saplings(&mut self, owner: u8) {
        let mut removed = std::collections::BTreeSet::new();
        for node in self.harvest_nodes.iter().filter(|n| n.planted_by == Some(owner)) {
            if let Some((min, max)) = node.collision_bounds() {
                self.terrain.remove_collision_box(min, max);
            }
            removed.insert(node.id);
        }
        if !removed.is_empty() {
            self.finish_harvest_removals(&removed);
        }
    }

    //活力之旗或繁茂日生效时重算本阶段。到期后等候采集完成的树苗不再延后。
    pub(crate) fn recalculate_saplings(&mut self, base: f32, changed: &[bool; crate::MAX_TOWNS]) {
        if self.growing_saplings.is_empty() { return; }
        let mut trees = std::mem::take(&mut self.growing_saplings);
        let resources = self.resources.clone();
        let flora = &resources.vanilla.as_ref().unwrap().landmarks.flora;
        for tree in &mut trees {
            if tree.owner.is_some_and(|p| !changed[p as usize]) || tree.timer.due_by(self.tick_count) { continue; }
            let Some(index) = self.harvest_index.ids.get(tree.id) else { continue };
            let HarvestKind::Flora { species, .. } = self.harvest_nodes[index].kind else { continue };
            let Some(step) = flora[species as usize].growth.as_ref() else { continue };
            let rate = base * tree.owner.map_or(1.0, |p| self.town(p).crop_growth_mult());
            tree.timer.recalculate(self.tick_count as f64, self.tree_period(step), rate);
        }
        self.growing_saplings = trees;
    }

    //生长到期才尝试更换植株，采集中保留站位目标，受阻时按当前天气安排下一次尝试。
    pub(crate) fn step_growing_saplings(&mut self, base: f32) {
        if self.growing_saplings.is_empty() { return; }
        let mut trees = std::mem::take(&mut self.growing_saplings);
        let resources = self.resources.clone();
        let flora = &resources.vanilla.as_ref().unwrap().landmarks.flora;
        trees.retain_mut(|s| {
            if !s.timer.due_by(self.tick_count) { return true; }
            let Some(index) = self.harvest_index.ids.get(s.id) else { return false };
            let node = &self.harvest_nodes[index];
            if node.reserved_by.is_some() || node.clear_permanently || node.uproot { return true; }
            let HarvestKind::Flora { species, .. } = node.kind else { return false };
            let plant = &flora[species as usize];
            if node.depleted && plant.node.timber.is_none() { return false; }
            let Some(step) = &plant.growth else { return false };
            self.advance_tree(index, step.next_for(node.id));
            let kind = self.harvest_nodes[index].kind;
            if kind.landscape_index() != species as usize && let Some(owner) = s.owner
                && self.stop_growth_at(owner, s.id, kind) { return false; }
            let Some(next) = flora[kind.landscape_index()].growth.as_ref() else {
                if let Some(owner) = s.owner { self.town_mut(owner).story.gm.alterations.remove(&s.id); }
                return false;
            };
            let rate = base * s.owner.map_or(1.0, |p| self.town(p).crop_growth_mult());
            s.timer = GrowthDeadline::after(self.tick_count as f64, self.tree_period(next), rate);
            true
        });
        self.growing_saplings = trees;
    }
}

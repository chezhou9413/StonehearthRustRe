use sh_assets::i18n::ExpectText as _;
use super::{FarmPlotState, plot_indices};
use crate::{GameWorld, calendar::TICKS_PER_HOUR, storage::ItemQuality};
use glam::{IVec2, IVec3};
use sh_assets::defs::Pollinator;

//每台设备各自累计授粉成绩和下次出勤时刻，随安装实体存档。
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Pollination {
    pub score: u16,
    pub next: u64,
    pub available: Option<u32>,
}

//同一轮只从全部合格目标中抽取一次，不能给每种目标各一份名额。
enum Target {
    Crop(usize),
    Plant(usize),
    Planter(usize),
}

impl GameWorld {
    //空间桶在移栽和读档后可能重排，以实体编号稳定野生植株的抽取顺序。
    fn pollination_targets(&self, owner: u8, cell: IVec3, rule: &Pollinator, targets: &mut Vec<Target>) {
        let center = IVec2::new(cell.x, cell.z);
        for zone in &self.farm_zones {
            if zone.owner != owner || (zone.y - cell.y).abs() > rule.range { continue; }
            let nearest = center.clamp(zone.origin_xz, zone.origin_xz + zone.size_xz - IVec2::ONE);
            if (nearest - center).abs().max_element() > rule.range { continue; }
            for i in plot_indices(&self.farm_plots, zone.id) {
                let p = &self.farm_plots[i];
                if p.pollinated || (p.cell - cell).abs().max_element() > rule.range { continue; }
                if let FarmPlotState::Growing { crop, .. } | FarmPlotState::Mature { crop, .. }
                    | FarmPlotState::Renewing { crop, .. } = p.state
                    && self.crops.get(crop).pollinatable { targets.push(Target::Crop(i)); }
            }
        }
        if rule.plant_cooldown_hours.is_some() {
            let mut ids = Vec::new();
            self.spatial.harvest_nodes.query_radius(cell.as_vec3(), rule.range as f32, &mut ids);
            ids.retain(|&id| {
                let n = self.harvest_node(id as u32).expect_text("sim.farming.acquisition_point_number_must_consistent");
                n.pollinated_until <= self.tick_count && n.planted_by.is_none_or(|p| p == owner)
                    && (n.cell - cell).abs().max_element() <= rule.range
                    && n.kind.landscape(&self.resources, self.biome).is_some_and(|e| e.pollinatable)
            });
            ids.sort_unstable();
            targets.extend(ids.into_iter().map(|id| Target::Plant(self.harvest_index.ids.get(id as u32).unwrap())));
        }
        if rule.planter_max_gain > 0 {
            targets.extend(self.pollinatable_planters(owner, cell, rule.range).map(Target::Planter));
        }
    }

    //草药盆累积照料值，田间作物只接受一次授粉，地面植株可在状态消退后再次授粉。
    fn pollinate_target(&mut self, target: Target, rule: &Pollinator, grade: usize) -> u16 {
        let improved = !matches!(target, Target::Planter(_)) && self.next_rand_f32() < rule.chances[grade];
        let quality = match target {
            Target::Planter(idx) => {
                let products = self.pollinate_planter(idx, (grade + 1) as u8);
                return if products == 1 { rule.gain } else { products.div_ceil(2).min(rule.planter_max_gain.into()) as u16 };
            }
            Target::Crop(idx) => {
                let p = &mut self.farm_plots[idx];
                p.pollinated = true;
                &mut p.quality
            }
            Target::Plant(idx) => {
                let n = &mut self.harvest_nodes[idx];
                let hours = rule.plant_cooldown_hours.expect_text("sim.farming.plant_pollination_enabled");
                n.pollinated_until = self.tick_count.saturating_add((hours * TICKS_PER_HOUR as f32).ceil() as u64);
                &mut n.quality
            }
        };
        if improved { *quality = ItemQuality::from_u8((*quality as u8 + 1).min(4)); }
        rule.gain.saturating_add(u16::from(improved))
    }

    //设备按各自的出勤时间结算，休眠季不累计失败次数。
    pub(crate) fn step_pollination(&mut self) {
        if self.crops.pollinators.is_empty() || !self.tick_count.is_multiple_of(TICKS_PER_HOUR / 6) { return; }
        let crops = self.crops.clone();
        let now = self.tick_count;
        let mut targets = Vec::new();
        for idx in 0..self.furniture.len() {
            let f = &self.furniture[idx];
            if !f.built || f.should_restock { continue; }
            let Some(rule) = crops.pollinators.get(&f.uri) else { continue };
            let (cell, owner, grade) = (f.cell, f.owner, f.quality as usize - 1);
            let mut state = f.pollination.unwrap_or(Pollination {
                score: if grade == 0 { 0 } else { rule.thresholds[grade - 1] }, next: 0, available: None,
            });
            if !rule.active[self.season as usize] {
                if state.next != 0 {
                    state.next = 0;
                    state.available = None;
                    self.furniture[idx].pollination = Some(state);
                    self.rev_world_state = self.rev_world_state.wrapping_add(1);
                }
                continue;
            }
            if state.next > now { continue; }
            let due = state.next != 0;
            let [base, jitter] = rule.period;
            let hours = if jitter > 0.0 { base + jitter * self.next_rand_f32() } else { base };
            state.next = now.saturating_add((hours * TICKS_PER_HOUR as f32).ceil() as u64);
            if due {
                targets.clear();
                let open = !self.terrain.is_sheltered(cell.x, cell.y + 3, cell.z);
                if open { self.pollination_targets(owner, cell, rule, &mut targets); }
                state.available = open.then_some(targets.len() as u32);
                if targets.is_empty() { state.score = state.score.saturating_sub(rule.loss); }
                let count = self.loot_count([1, rule.targets]).min(targets.len() as u32);
                for _ in 0..count {
                    let n = self.loot_count([0, targets.len() as u32 - 1]);
                    let gain = self.pollinate_target(targets.swap_remove(n as usize), rule, grade);
                    state.score = state.score.saturating_add(gain).min(rule.max_score);
                }
                let rank = 1 + rule.thresholds.partition_point(|&n| n <= state.score) as u8;
                self.furniture[idx].quality = ItemQuality::from_u8(rank);
                if rank as usize != grade + 1 { self.ledger.mark_dirty(); }
            }
            self.furniture[idx].pollination = Some(state);
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }
}

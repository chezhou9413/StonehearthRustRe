use sh_assets::i18n as lang;
use serde::{Deserialize, Serialize};
use crate::{AnimState, CitizenTask, GameWorld, ResourceId, SimEvent, storage::ItemQuality,
    scheduler::{interrupt_citizen_task, release_plot_lock}, work_supplies::{self, Source}};
use super::{FarmPlotState, dispatch::reachable_stands};

//每块田可停用、按肥力选袋，或只接受指定的物品。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FertilizerChoice {
    Off,
    Best,
    Lowest,
    Only(ResourceId),
}

impl FertilizerChoice {
    //小值优先。物品本身的品质用于同档肥力之间的取舍。
    fn priority(self, kind: ResourceId, grade: ItemQuality, rank: u8) -> Option<u16> {
        let score = u16::from(rank) * 5 + grade as u16;
        match self {
            Self::Best => Some(u16::MAX - score),
            Self::Lowest => Some(score),
            Self::Only(id) if id == kind => Some(0),
            _ => None,
        }
    }
}

//只有第一次实际施用才开袋，剩余剂量随农夫保存，不能当成新袋入库。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct FertilizerBag {
    pub item: ResourceId,
    pub quality: ItemQuality,
    pub doses: u16,
}

//取件与施肥共用同一格的独占预约。开袋后每次只预约下一株。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FertilizeWork {
    pub(crate) plot_idx: usize,
    kind: ResourceId,
    pickup: Option<Source>,
    remaining: f32,
}

impl GameWorld {
    //选肥只影响未施肥的植株，中途切换时走统一的归还实物流程。
    pub(crate) fn set_farm_fertilizer(&mut self, owner: u8, zone: u32, choice: FertilizerChoice) {
        if self.crops.fertilizers.is_empty() || matches!(choice, FertilizerChoice::Only(id) if !self.crops.fertilizers.contains_key(&id)) { return; }
        let Some(z) = self.farm_zones.iter_mut().find(|z| z.owner == owner && z.id == zone) else { return };
        if z.fertilizer == choice || !z.underground && self.crops.layouts.get(z.layout as usize)
            .is_some_and(|layout| !layout.allow_fertilizing) { return; }
        z.fertilizer = choice;
        for i in 0..self.citizens.len() {
            if let CitizenTask::Fertilize(work) = self.citizens[i].task
                && self.farm_plots[work.plot_idx].zone_id == zone {
                interrupt_citizen_task(self, i, false);
            }
        }
        self.farm_requests[owner as usize] = true;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //同轮只按田格距离挑选能抵达的地块。缺少指定肥料时继续考虑其他偏好的田。
    pub(crate) fn dispatch_fertilizer(&mut self, i: usize, choices: &[(usize, usize)], budget: &mut usize) -> bool {
        let c = &self.citizens[i];
        if c.carrying.is_some() || c.carrying_reserve.is_some() { return false; }
        let (start, who, owner) = (c.cell_pos(), c.id, c.owner);
        let mut candidates = Vec::new();
        for &(idx, zone) in choices {
            let plot = &self.farm_plots[idx];
            if plot.reserved_by.is_some() { continue; }
            let choice = self.farm_zones[zone].fertilizer;
            let distance = (start - plot.cell).length_squared();
            if candidates.iter().any(|&(d, _, pref)| pref == choice && d <= distance) { continue; }
            if reachable_stands(self, start, plot.cell).is_empty() { continue; }
            candidates.retain(|&(_, _, pref)| pref != choice);
            candidates.push((distance, idx, choice));
        }
        candidates.sort_unstable_by_key(|&(d, idx, _)| (d, idx));
        let crops = self.crops.clone();
        for (_, plot_idx, choice) in candidates {
            if *budget == 0 { break; }
            let score = |id, grade| choice.priority(id, grade, crops.fertilizers.get(&id)?.rank);
            let opened = self.citizens[i].fertilizer_bags.iter()
                .filter_map(|b| score(b.item, b.quality).map(|s| (s, b.item))).min();
            let (kind, pickup, path) = if let Some((_, id)) = opened {
                let goals = reachable_stands(self, start, self.farm_plots[plot_idx].cell);
                let Some(path) = self.site_path(start, &goals) else { continue };
                (id, None, path)
            } else {
                let Some((source, id, _, _, path)) = work_supplies::route_preferred(self, i, owner, None, false, score)
                    else { continue };
                (id, Some(source), path)
            };
            *budget -= 1;
            self.farm_plots[plot_idx].reserved_by = Some(who);
            let c = &mut self.citizens[i];
            c.path = path.into();
            c.task = CitizenTask::Fertilize(FertilizeWork { plot_idx, kind, pickup, remaining: c.fiddle_seconds(&self.resources) });
            return true;
        }
        false
    }
}

impl FertilizeWork {
    //箱柜按同种同品质的一整袋预约。
    pub(crate) fn box_pickup(self) -> Option<(u32, ResourceId, ItemQuality)> {
        if let Some(Source::Container(id, grade)) = self.pickup { Some((id, self.kind, grade)) } else { None }
    }

    //居民详情显示当前环节。
    pub(crate) fn label(self) -> &'static str {
        if self.pickup.is_some() { lang::tr("sim.farming.get_fertilizer") } else { lang::tr("sim.farming.fertilizing_crops") }
    }

    //中断时释放地面物品和田格，未开封的手持肥料由搬运流程接管。
    pub(crate) fn release(self, w: &mut GameWorld, who: u32) {
        work_supplies::release_source(w, self.pickup.map(|s| (s, self.kind)), who);
        release_plot_lock(&mut w.farm_plots, self.plot_idx, who);
    }

    //取料前确认还有作物和可走的路，动作完成后才从手中或开封袋扣一剂。
    pub(crate) fn step(mut self, w: &mut GameWorld, i: usize, dt: f32, budget: &mut usize) {
        let c = &w.citizens[i];
        let (who, owner, feet) = (c.id, c.owner, c.cell_pos());
        let Some(plot) = w.farm_plots.get(self.plot_idx).filter(|p| p.owner == owner && p.reserved_by == Some(who)
            && p.fertilizer.is_none() && w.job_benefits(c).fertilize) else { return interrupt_citizen_task(w, i, false) };
        let FarmPlotState::Growing { crop, .. } = plot.state else { return interrupt_citizen_task(w, i, false) };
        let (cell, pos) = (plot.cell, plot.world_center());
        if let Some(source) = self.pickup {
            let Some(at) = source.contact(w, owner, feet) else { return interrupt_citizen_task(w, i, false) };
            if c.anim_state != AnimState::CarryPickup {
                work_supplies::face(&mut w.citizens[i], at);
                w.citizens[i].set_anim(AnimState::CarryPickup, true);
                return;
            }
            if c.anim_time < w.resources.animal_work.pickup_seconds || *budget == 0 { return; }
            if let Source::Container(id, grade) = source && !w.reserved_unit_in_box(c, id, self.kind, grade) {
                return interrupt_citizen_task(w, i, false);
            }
            *budget -= 1;
            let goals = reachable_stands(w, feet, cell);
            let Some(path) = w.site_path(feet, &goals) else { return interrupt_citizen_task(w, i, false) };
            let Some(bag) = work_supplies::take_unit(w, source, self.kind, who) else { return interrupt_citizen_task(w, i, false) };
            let c = &mut w.citizens[i];
            crate::hauling::hold(c, bag);
            self.pickup = None;
            c.task = CitizenTask::Fertilize(self);
            c.path = path.into();
            c.set_anim(AnimState::CarryIdle, true);
            w.events.push(SimEvent::ItemPickedUp { pos: c.pos });
            return;
        }
        if !super::work::within_reach(feet, cell) { return interrupt_citizen_task(w, i, false); }
        let c = &mut w.citizens[i];
        work_supplies::face(c, pos);
        c.set_anim(AnimState::Fiddle, c.anim_state != AnimState::Fiddle);
        self.remaining -= dt;
        if self.remaining > 0.0 { c.task = CitizenTask::Fertilize(self); return; }
        let crops = w.crops.clone();
        let rule = &crops.fertilizers[&self.kind];
        if c.carrying == Some(self.kind) {
            let item = c.take_hand_cargo().unwrap();
            c.fertilizer_bags.push(FertilizerBag { item: self.kind, quality: item.quality, doses: rule.doses });
            w.ledger.mark_dirty();
        }
        let Some(n) = c.fertilizer_bags.iter().position(|b| b.item == self.kind && b.doses > 0)
            else { return interrupt_citizen_task(w, i, false) };
        let bag = &mut c.fertilizer_bags[n];
        let chances = rule.quality[bag.quality as usize - 1];
        bag.doses -= 1;
        if bag.doses == 0 { c.fertilizer_bags.swap_remove(n); }
        c.task = CitizenTask::Idle;
        c.set_anim(AnimState::Idle, true);
        let roll = w.next_rand_f32();
        let plot = &mut w.farm_plots[self.plot_idx];
        if let Some(index) = chances.iter().position(|&p| roll < p) {
            plot.quality = plot.quality.max(ItemQuality::from_u8(4 - index as u8));
        }
        plot.fertilizer = Some(self.kind);
        plot.reserved_by = None;
        //沿用播种时的随机值，倍率作用于原概率，不能重复抽取或越过等级门槛。
        if let Some(giant) = &crops.get(crop).giant && plot.giant_scale == 1.0
            && plot.giant_roll.is_some_and(|r| r < giant.chance * rule.giant) {
            w.farm_plots[self.plot_idx].giant_scale = giant.scale + w.next_rand_f32() * 0.1 - 0.05;
        }
        w.award_job_action(i, "base_exp_per_fertilize");
        w.farm_requests[owner as usize] = true;
        w.rev_world_state = w.rev_world_state.wrapping_add(1);
    }
}

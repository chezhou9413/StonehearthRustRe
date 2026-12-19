use glam::IVec3;
use crate::{Citizen, CitizenTask, GameWorld, ResourceId, SimEvent};
use crate::entity::MedicinePickup;
use crate::pathfinder::find_path_to_any;
use crate::storage::ItemQuality;
use crate::work_supplies::{Offer, PickupTarget, Source, take_unit, visit_sources};

//同一件药给不同病人使用时，只计算当前能恢复的属性。
pub(super) fn effective(world: &GameWorld, medic: &Citizen, kind: ResourceId, downed: bool) -> bool {
    effective_at(world, medic, kind, medic.treatment_grade(), downed)
}

//拣选前可能有多批同名药品，库存提示与派工按同一批实物的品质判定。
fn effective_at(world: &GameWorld, medic: &Citizen, kind: ResourceId, grade: ItemQuality, downed: bool) -> bool {
    world.resources.get(kind).meta.consumable_heal.as_ref().is_some_and(|spec| {
        spec.effect(grade as u8, downed, medic.herbalist_heal_mult(world)) > 0.0
    })
}

//单件药对当前伤员的有效恢复量和超过缺口的部分。
#[derive(Clone, Copy)]
struct Dose {
    restored: f32,
    wasted: f32,
}

impl Dose {
    //只计算病人当前能恢复的属性。
    fn for_need(effect: f32, missing: f32) -> Option<Self> {
        if !(effect > 0.0 && missing > 0.0) {
            return None;
        }
        let restored = effect.min(missing);
        Some(Self { restored, wasted: (effect - restored).max(0.0) })
    }

    //先比较实际药效，恢复量相同时优先少浪费的药品。
    fn compare(self, other: Self) -> std::cmp::Ordering {
        other
            .restored
            .total_cmp(&self.restored)
            .then_with(|| self.wasted.total_cmp(&other.wasted))
    }
}

impl MedicinePickup {
    //供活动栏定位货源，不向客户端暴露模拟内部的货位预约。
    pub fn target(self) -> PickupTarget {
        match self.source {
            Source::Ground(id) => PickupTarget::Ground(id),
            Source::Container(id, _) => PickupTarget::Container(id),
        }
    }

    //交接前检查同一件散货或同品质的箱内余量。
    pub(super) fn available(self, world: &GameWorld, c: &Citizen) -> bool {
        match self.source {
            Source::Ground(id) => world.dropped_items.iter().any(|d| d.id == id && d.kind == self.kind && d.quality == self.grade
                && d.reserved_by == Some(c.id) && world.drop_owner(d) == c.owner && world.intact_unit(d)),
            Source::Container(id, grade) => world.reserved_unit_in_box(c, id, self.kind, grade),
        }
    }
}

//一次接诊只涉及一个城镇。候选医护人员和床位共用同一批可领实物，预约成功后即结束本轮。
#[derive(Default)]
pub(in crate::survival_tasks) struct Medicines {
    stock: Option<Vec<Offer>>,
}

impl Medicines {
    //先核对床边通路，有可达患者后才清点地面和箱柜。
    fn stock(&mut self, world: &GameWorld, owner: u8) -> &[Offer] {
        self.stock.get_or_insert_with(|| {
            let mut result = Vec::new();
            visit_sources(world, owner, false, |kind, _| world.resources.get(kind).meta.consumable_heal.is_some(), |offer| {
                result.push(offer);
                false
            });
            result
        })
    }
}

//按当前缺口和草药师专长挑选药品，效果相同时优先估计绕路较少的货位。
pub(super) fn route(world: &GameWorld, i: usize, patient: usize, bed_id: Option<u32>,
                    medicines: &mut Medicines) -> Option<(MedicinePickup, Vec<IVec3>)> {
    let c = &world.citizens[i];
    let start = c.cell_pos();
    let p = &world.citizens[patient];
    let downed = p.is_incapacitated();
    let missing = if downed { world.resources.max_guts() - p.guts } else { p.max_hp - p.hp };
    let bedside = if let Some(id) = bed_id {
        let bed = super::recovery_bed(world, patient)?;
        if bed.id != id || bed.should_restock || world.dismantling_fixture(bed) {
            return None;
        }
        let goals = world.installation_stands(bed);
        if !world.topology.any_connected(start, &goals) { return None; }
        Some(goals)
    } else { None };
    let mut offers = Vec::new();
    let multiplier = c.herbalist_heal_mult(world);
    for &offer in medicines.stock(world, c.owner) {
        let spec = world.resources.get(offer.kind).meta.consumable_heal.as_ref().unwrap();
        let effect = spec.effect(offer.grade as u8, downed, multiplier);
        if let Some(dose) = Dose::for_need(effect, missing) {
            let mut distance = (offer.cell - start).abs().element_sum();
            if bedside.is_some() { distance += (offer.cell - p.cell_pos()).abs().element_sum(); }
            offers.push((dose, distance, offer));
        }
    }
    offers.sort_by(|a, b| a.0.compare(b.0).then(a.1.cmp(&b.1)).then(a.2.id().cmp(&b.2.id())));
    let mut checked = std::collections::HashSet::new();
    for (_, _, offer) in offers {
        //同柜不同药品共用取货点。箱柜和地面物品的编号可能相同。
        if let Source::Container(id, _) = offer.source && !checked.insert(id) { continue; }
        let goals = offer.stands(world);
        if !world.topology.any_connected(start, &goals) { continue; }
        let path = if goals.contains(&start) { Vec::new() }
            else if let Some(path) = find_path_to_any(&world.terrain, start, &goals) { path }
            else { continue };
        let stand = path.last().copied().unwrap_or(start);
        if bedside.as_ref().is_some_and(|bed| !bed.contains(&stand)
            && find_path_to_any(&world.terrain, stand, bed).is_none()) { continue; }
        return Some((MedicinePickup { source: offer.source, kind: offer.kind, grade: offer.grade, stand }, path));
    }
    None
}

//到货位再核对床边路径。拾取后保留实物资料，动作完成后才动身。
pub(super) fn collect(world: &mut GameWorld, i: usize, pickup: MedicinePickup, bed: Option<Vec<IVec3>>) -> bool {
    let c = &world.citizens[i];
    if c.cell_pos() != pickup.stand || !pickup.available(world, c) { return false; }
    let Some(pos) = pickup.source.contact(world, c.owner, pickup.stand) else { return false };
    let path = if let Some(goals) = bed {
        let Some(path) = find_path_to_any(&world.terrain, pickup.stand, &goals) else { return false; };
        path
    } else { Vec::new() };
    let Some(item) = take_unit(world, pickup.source, pickup.kind, c.id) else { return false };
    let c = &mut world.citizens[i];
    c.pick_up_item(item, pos);
    c.path = path.into();
    if let CitizenTask::HealPatient { pickup, .. } = &mut c.task { *pickup = None; }
    world.events.push(SimEvent::ItemPickedUp { pos });
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    true
}

impl GameWorld {
    //自疗只需到达药品，卧床护理还要确认同一位医护人员能到床边。
    pub fn treatment_issue(&self, patient: &Citizen) -> Option<&'static str> {
        let i = self.citizens.iter().position(|c| c.id == patient.id)?;
        let own = self.can_self_treat(patient) && !self.town(patient.owner).medic_requests.contains(&patient.id);
        let mut medics = Vec::new();
        if own {
            let Some(start) = self.departure_cell(i) else { return Some("无法起身取药，请清理周围的落脚点。"); };
            medics.push((patient, start));
        } else {
            let bed = super::recovery_bed(self, i)?;
            let bedside = self.installation_stands(bed);
            if bedside.is_empty() { return Some("床边没有落脚点，请清空床的外围。"); }
            if !self.town(patient.owner).medic_requests.contains(&patient.id)
                || !super::needs_treatment(self, patient) {
                return None;
            }
            let mut staff = false;
            for (i, c) in self.citizens.iter().enumerate() {
                if c.id == patient.id || c.owner != patient.owner || self.medic_slots(c) == 0 { continue; }
                staff = true;
                if let Some(start) = self.departure_cell(i)
                    && self.topology.any_connected(start, &bedside) {
                    medics.push((c, start));
                }
            }
            if !staff { return Some("没有其他在岗的草药师或牧师可以接手。"); }
            if medics.is_empty() { return Some("医护人员到不了病床，请检查门和楼层通道。"); }
        }
        let downed = patient.is_incapacitated();
        let (mut has_item, mut reachable) = (false, false);
        visit_sources(self, patient.owner, false, |kind, grade| {
            medics.iter().any(|(c, _)| effective_at(self, c, kind, grade, downed))
        }, |offer| {
            has_item = true;
            let goals = offer.stands(self);
            reachable = medics.iter().any(|(c, start)| effective_at(self, c, offer.kind, offer.grade, downed)
                && self.topology.any_connected(*start, &goals));
            reachable
        });
        if reachable { None }
        else if has_item && own { Some("有合适的药品，但伤员到不了取药点。") }
        else if has_item { Some("有合适的药品，能到床边的医护人员却到不了取药点。") }
        else if downed { Some("没有可领取的恢复意志药品。") }
        else { Some("没有可领取的恢复生命药品。") }
    }
}

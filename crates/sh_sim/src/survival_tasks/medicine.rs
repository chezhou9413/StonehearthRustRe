use sh_assets::i18n::ExpectText as _;
mod supplies;
mod bedside;
mod triage;
pub(super) use supplies::Medicines;
pub(super) use triage::end_visit;

use crate::entity::{AnimState, Citizen, CitizenRace, CitizenTask};
use sh_assets::vanilla::TaskGroupMask;
use crate::pathfinder::find_path_to_any;
use crate::resources::SimEvent;
use crate::scheduler::interrupt_citizen_task;
use crate::work_supplies::Source;
use crate::world::GameWorld;

use super::recovery_bed;

impl Citizen {
    //领到药品后以手中实物为准，领药前显示已预约的品种。
    pub fn treatment_item(&self) -> Option<crate::ResourceId> {
        let CitizenTask::HealPatient { pickup, .. } = self.task else { return None };
        pickup.map(|p| p.kind).or(self.carrying)
    }

    //候诊和取药阶段使用预约品质，交接后使用手中药品的实际品质。
    fn treatment_grade(&self) -> crate::storage::ItemQuality {
        match self.task {
            CitizenTask::HealPatient { pickup: Some(pickup), .. } => pickup.grade,
            _ => self.carrying_quality,
        }
    }

    //发药、改派和进度条使用同一名医护人员的动作时长。
    fn treatment_duration(&self, world: &GameWorld, kind: crate::ResourceId) -> f32 {
        let spec = world.resources.get(kind).meta.consumable_heal.as_ref().expect_text("sim.survival_tasks.drugs_selected_should_defined_therapeutic");
        self.fiddle_seconds(&world.resources) * spec.work_units as f32
    }

    //按病人当前缺口显示预计实得量，已恢复部分不重复计入。
    pub fn expected_treatment(&self, world: &GameWorld, patient: &Citizen) -> Option<f32> {
        let CitizenTask::HealPatient { patient_id, magic, .. } = self.task else { return None; };
        if patient_id != patient.id { return None; }
        let downed = patient.is_incapacitated();
        let missing = if downed { world.resources.max_guts() - patient.guts } else { patient.max_hp - patient.hp };
        let multiplier = self.herbalist_heal_mult(world);
        let amount = if magic {
            let spell = world.job_benefits(self).magic_medic?;
            if downed { spell.guts } else { spell.hp * multiplier }
        } else {
            let spec = world.resources.get(self.treatment_item()?).meta.consumable_heal.as_ref()?;
            spec.effect(self.treatment_grade() as u8, downed, multiplier)
        };
        let scale = if downed { 1.0 } else { patient.healing_received(&world.resources, &world.mod_state) };
        Some((amount * scale).min(missing).max(0.0))
    }

    //只保护已起手的战场和床旁法术，赶路时仍可改派。
    pub(crate) fn casting_heal(&self) -> bool {
        self.anim_state == AnimState::ClericCast && matches!(self.task,
            CitizenTask::ClericCare { casting: true, .. } | CitizenTask::HealPatient { magic: true, .. })
    }

    //救援与包扎进度按实际任务剩余量计算，移动时不播放进度。
    pub fn care_progress(&self, world: &GameWorld) -> Option<f32> {
        if self.picking_supply() && matches!(self.task, CitizenTask::HealPatient { .. }) {
            return Some(self.anim_time / crate::work_supplies::TRANSFER_TIME);
        }
        if !self.path.is_empty() { return None; }
        if self.casting_heal() {
            let active = world.resources.vanilla.as_ref()?.constants.cleric_spell.active;
            return (self.anim_time < active).then_some((self.anim_time / active).clamp(0.0, 1.0));
        }
        let rules = &world.resources.sleep_rules().rescue;
        let (left, duration) = match self.task {
            CitizenTask::Rescue { stage, bed_id, remaining, .. } => {
                (remaining, if stage == 0 { rules.pickup_seconds } else { rules.lowering_seconds(bed_id.is_some()) })
            }
            CitizenTask::HealPatient { pickup: None, remaining, .. } if self.anim_state == AnimState::Fiddle => {
                (remaining, self.treatment_duration(world, self.carrying?))
            }
            _ => return None,
        };
        (duration > 0.0).then(|| (1.0 - left / duration).clamp(0.0, 1.0))
    }
}

impl GameWorld {
    //按当前王国和级别查询个人接诊名额，离岗或倒地后立即停止接诊。
    pub fn medic_slots(&self, c: &Citizen) -> usize {
        if c.race == CitizenRace::Construct { return 0; }
        let slots = self.job_benefits(c).patients;
        if slots == 0 || c.is_incapacitated() || self.campaigns.titan.snared(c.id)
            || !crate::ai::JobCapabilities::for_citizen(self, c).heal {
            return 0;
        }
        usize::from(slots)
    }

    //只计入本城在岗的草药师和牧师，关闭职业工作后不提供名额。
    pub fn medic_capacity(&self, owner: u8) -> usize {
        self.citizens.iter().filter(|m| m.owner == owner).map(|m| self.medic_slots(m)).sum()
    }

    //自疗属于个人养伤需求，不受职业工作开关和床旁给药间隔限制。
    pub fn can_self_treat(&self, c: &Citizen) -> bool {
        c.race != CitizenRace::Construct && !c.is_incapacitated() && c.hp > 0.0
            && (c.hp < c.max_hp * self.resources.sleep_rules().rest_when_injured || c.needs_condition_care(self))
            && self.job_work(c).groups.has(TaskGroupMask::HEALING)
    }

    //普通伤员出发前申请名额，已经登记的居民不会被后来者挤掉。
    pub(crate) fn can_request_medic(&self, i: usize) -> bool {
        let c = &self.citizens[i];
        if c.race == CitizenRace::Construct { return false; }
        let requests = &self.town(c.owner).medic_requests;
        //医护人员可以自行取药，不与普通伤员竞争空床和接诊名额。
        requests.contains(&c.id) || (self.medic_slots(c) == 0 && requests.len() < self.medic_capacity(c.owner))
    }

    //救援送达和已卧床时可超额登记，同一居民只占一个名额。
    pub(crate) fn commit_medic_request(&mut self, i: usize) {
        let c = &self.citizens[i];
        if c.race == CitizenRace::Construct { return; }
        let requests = &mut self.towns[c.owner as usize].medic_requests;
        if !requests.contains(&c.id) {
            requests.push(c.id);
            let owner = c.owner;
            self.request_medics(owner);
            if self.ace_enabled() && self.town(owner).preferences.auto_queue_medicine {
                self.order_medicine(i, owner);
            }
        }
    }

    //登记新患者时查一次库存和在制药品，不让同一批候诊者反复下单。
    fn order_medicine(&mut self, i: usize, owner: u8) {
        let job = crate::JobId::Herbalist;
        let (members, level) = self.job_staff_stats(owner, job);
        if members == 0 || self.workshops[job.index()].paused_for(owner, false) { return; }
        let patient = &self.citizens[i];
        let downed = patient.is_incapacitated();
        if !downed && patient.hp >= patient.max_hp { return; }
        let stock = self.physical_stock(owner);
        let mut best = None;
        for recipe in self.workshop_recipes(owner, job) {
            if recipe.min_level > level { continue; }
            for &(kind, _) in &recipe.produces {
                let Some(med) = self.resources.get(kind).meta.consumable_heal.as_ref() else { continue };
                if med.required_level > level || med.effect(1, downed, 1.0) <= 0.0 { continue; }
                if stock[kind.0 as usize] > 0 || self.workshops[job.index()].visible_orders(owner)
                    .any(|o| !o.paused && o.recipe_id == recipe.id) { return; }
                if best.as_ref().is_none_or(|(min, _)| recipe.min_level < *min) {
                    best = Some((recipe.min_level, recipe.id.clone()));
                }
            }
        }
        if let Some((_, recipe)) = best
            && let Err(reason) = self.queue_with_supplies(owner, job, recipe, crate::CraftOrderMode::Make(1), false) {
            log::warn!("自动安排药品失败 {reason}");
        }
    }

    //普通预约需要有人接诊。已躺下的伤员可继续休养，离床或康复后释放名额。
    pub(crate) fn refresh_medic_requests(&mut self) {
        let rules = self.resources.sleep_rules();
        let start = rules.rest_when_injured;
        let max_guts = self.resources.max_guts();
        let mut staff = [false; crate::town::MAX_TOWNS];
        for c in &self.citizens {
            if self.medic_slots(c) > 0 { staff[c.owner as usize] = true; }
        }
        //预约中的居民核对床号，已经抵达的还要核对躺卧位置。
        let mut patients = crate::nav::FastIdMap::default();
        for (i, c) in self.citizens.iter().enumerate() {
            if (c.is_incapacitated() && c.guts < max_guts)
                || ((c.hp < c.max_hp * rules.stop_resting || c.needs_condition_care(self)) && matches!(c.task,
                    CitizenTask::SeekBed { for_injury: true, .. }
                    | CitizenTask::Sleep { in_bed: true, approach: Some(_), .. })) {
                let Some(&fi) = self.spatial.occupied_fixtures.get(&c.id) else { continue };
                let bed = &self.furniture[fi];
                let valid = match c.task {
                    CitizenTask::SeekBed { bed_id, .. } => staff[c.owner as usize] && bed.id == bed_id
                        && bed.built && bed.is_bed && bed.owner == c.owner && !bed.for_travelers,
                    _ => super::resting_on_bed(self, c, bed),
                };
                if valid { patients.insert(c.id, i); }
            }
        }
        //保留原有排队顺序，剩下的卧床者再按居民顺序登记。
        for town in &mut self.towns {
            town.medic_requests.retain(|id| {
                let Some(&i) = patients.get(id) else { return false };
                if self.citizens[i].owner != town.owner { return false; }
                patients.remove(id);
                true
            });
        }
        for i in 0..self.citizens.len() {
            let c = &self.citizens[i];
            //接诊目标已康复或离队时，及时转送或归还药品。
            if matches!(c.task, CitizenTask::HealPatient { .. }) && patient_at_bed(self, i).is_none() {
                end_visit(self, i);
                continue;
            }
            if !staff[c.owner as usize] && matches!(c.task, CitizenTask::SeekBed { for_injury: true, .. }) {
                interrupt_citizen_task(self, i, false);
                continue;
            }
            if (c.is_incapacitated() || c.hp < c.max_hp * start || c.needs_condition_care(self))
                && !matches!(c.task, CitizenTask::SeekBed { .. })
                && patients.contains_key(&c.id) {
                self.commit_medic_request(i);
            }
        }
    }
}

//普通伤员必须已经躺下，正在被搬运的倒地者也要等救援者交接床位。
fn needs_treatment(world: &GameWorld, p: &Citizen) -> bool {
    let stop = world.resources.sleep_rules().stop_resting;
    p.race != CitizenRace::Construct && (p.tonic_cd_hours <= 0.0 || (world.resources.sleep_rules().health.special.is_some()
        && p.buffs.magic_treated_until <= world.tick_count))
        && ((p.is_incapacitated() && p.guts < world.resources.max_guts()) || ((p.hp < p.max_hp * stop || p.needs_condition_care(world))
            && matches!(p.task, CitizenTask::Sleep { in_bed: true, approach: Some(_), .. })))
}

//主动派工与空闲接诊共用候诊顺序，普通卧床伤员也能召回正在做杂活的医护人员。
pub(super) fn bedside_patients(world: &GameWorld) -> Vec<(usize, u32)> {
    world.towns.iter().filter(|t| !t.town_alert && !t.medic_requests.is_empty() && world.medic_capacity(t.owner) > 0)
        .flat_map(|t| triage::waiting(world, t.owner)).collect()
}

//选好药品并确认两段通路后才中断原工作，避免缺药时反复丢下正在制作的药物。
pub(super) fn fetch_medicine(world: &mut GameWorld, i: usize, patient: usize, bed_id: Option<u32>,
                            medicines: &mut Medicines) -> bool {
    let c = &world.citizens[i];
    if c.carrying.is_some() || c.carrying_reserve.is_some() { return false; }
    if let Some(bed) = bed_id {
        if bedside::dispatch(world, i, patient, bed) { return true; }
        if world.citizens[patient].tonic_cd_hours > 0.0 { return false; }
    }
    let c = &world.citizens[i];
    let patient_id = world.citizens[patient].id;
    let Some((pickup, path)) = supplies::route(world, i, patient, bed_id, medicines) else { return false };
    let medic = c.id;
    if let Source::Ground(id) = pickup.source {
        let Some(d) = world.dropped_items.by_id_mut(id).filter(|d| d.reserved_by.is_none()) else { return false };
        d.reserved_by = Some(medic);
    }
    if !matches!(world.citizens[i].task, CitizenTask::Idle) {
        interrupt_citizen_task(world, i, false);
    }
    let remaining = world.citizens[i].treatment_duration(world, pickup.kind);
    let c = &mut world.citizens[i];
    c.path = path.into();
    c.task = CitizenTask::HealPatient {
        patient_id, bed_id, pickup: Some(pickup), remaining, magic: false,
    };
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    true
}

//医护人员受伤后能自行取药包扎，不占病床护理名额。
pub(super) fn try_self_heal(world: &mut GameWorld, i: usize) -> bool {
    let c = &world.citizens[i];
    world.can_self_treat(c)
        && super::aid::aid_rank(world, i, false, false).is_some()
        && fetch_medicine(world, i, i, None, &mut Medicines::default())
}

//优先自救，再按本城接诊顺序找有合适药物、两段道路都可达的患者。
pub(crate) fn try_dispatch_medic(world: &mut GameWorld, i: usize) -> bool {
    if try_self_heal(world, i) { return true; }
    let c = &world.citizens[i];
    if world.medic_slots(c) == 0 { return false; }
    let mut medicines = Medicines::default();
    triage::waiting(world, c.owner).into_iter()
        .any(|(j, bed)| i != j && fetch_medicine(world, i, j, Some(bed), &mut medicines))
}

//取药和送药前共用同一份接诊记录，病人换床、康复或离队后取消本次诊治。
fn patient_at_bed(world: &GameWorld, i: usize) -> Option<(usize, Option<&crate::building::PlacedFurniture>)> {
    let c = &world.citizens[i];
    let CitizenTask::HealPatient { patient_id, bed_id, magic, .. } = c.task else { return None };
    if let Some(bid) = bed_id {
        world.citizen_index_if(patient_id, |p| p.owner == c.owner && needs_treatment(world, p)
            && (if magic { bedside::available(world, c, p).is_some() } else { p.tonic_cd_hours <= 0.0 })
            && world.town(c.owner).medic_requests.contains(&patient_id))
            .and_then(|pi| recovery_bed(world, pi).filter(|f| f.id == bid && !f.should_restock
                && !world.dismantling_fixture(f)).map(|f| (pi, Some(f))))
    } else {
        //动身后按实际伤势复核，已经恢复到擦伤时不再消耗药品。
        (c.id == patient_id && (c.injury(&world.resources).is_some() || c.needs_condition_care(world))
            && world.job_work(c).groups.has(TaskGroupMask::HEALING))
            .then_some((i, None))
    }
}

//路被堵住时，空手的医护人员重新挑选药品，手中已有药的只改道去原病床。
pub(crate) fn reroute_medic(world: &mut GameWorld, i: usize) {
    let CitizenTask::HealPatient { pickup, bed_id, .. } = world.citizens[i].task else { return };
    world.topology.ensure_fresh(&mut world.terrain);
    if let Some((pi, bed)) = patient_at_bed(world, i) {
        if pickup.is_some() || world.citizens[i].carrying.is_none() {
            interrupt_citizen_task(world, i, false);
            fetch_medicine(world, i, pi, bed_id, &mut Medicines::default());
            return;
        }
        if let Some(bed) = bed && let Some(path) = find_path_to_any(&world.terrain,
            world.citizens[i].cell_pos(), &world.installation_stands(bed)) {
            world.citizens[i].path = path.into();
            return;
        }
    }
    end_visit(world, i);
}

//同柜药品变质时只重派超出库存的草药师，先保留离货位近的预约。
pub(super) fn reconcile_medicine(world: &mut GameWorld, affected: &std::collections::HashSet<u32>) {
    if affected.is_empty() { return; }
    let mut waiting: Vec<_> = world.citizens.iter().enumerate().filter_map(|(i, c)| {
        let CitizenTask::HealPatient { pickup: Some(p), .. } = c.task else { return None };
        let Source::Container(id, _) = p.source else { return None };
        affected.contains(&id).then_some((i, c.path.len(), c.id, p))
    }).collect();
    waiting.sort_unstable_by_key(|&(_, distance, cid, _)| (distance, cid));
    for (i, _, _, pickup) in waiting.into_iter().rev() {
        if !pickup.available(world, &world.citizens[i]) { reroute_medic(world, i); }
    }
}

//先到货位实际领药，抵达床旁且包扎完成后才消耗手中的药品。
pub(crate) fn step_medication(world: &mut GameWorld, i: usize, dt: f32) {
    let c = &world.citizens[i];
    let CitizenTask::HealPatient { patient_id, bed_id, pickup, remaining, magic } = c.task else { return };
    let Some((pi, bed)) = patient_at_bed(world, i) else {
        end_visit(world, i);
        return;
    };
    if let Some(pickup) = pickup {
        let stands = bed.map(|f| world.installation_stands(f));
        if !supplies::effective(world, c, pickup.kind, &world.citizens[pi])
            || !supplies::collect(world, i, pickup, stands) {
            reroute_medic(world, i);
        }
        return;
    }
    if bed.is_some_and(|f| !world.installation_stands(f).contains(&c.cell_pos())) {
        reroute_medic(world, i);
        return;
    }
    if magic { return bedside::cast(world, i, pi, dt); }
    let Some(kind) = c.carrying.filter(|&k| !c.carrying_food.expired(world.tick_count)
        && supplies::effective(world, c, k, &world.citizens[pi])) else {
        interrupt_citizen_task(world, i, false);
        fetch_medicine(world, i, pi, bed_id, &mut Medicines::default());
        return;
    };
    let delta = world.citizens[pi].pos - c.pos;
    let period = c.fiddle_seconds(&world.resources);
    let elapsed = (c.anim_state != AnimState::Fiddle).then(|| c.treatment_duration(world, kind) - remaining);
    let c = &mut world.citizens[i];
    if pi != i { c.yaw = delta.x.atan2(delta.z); }
    if let Some(elapsed) = elapsed {
        c.set_anim(AnimState::Fiddle, true);
        c.anim_time = elapsed.rem_euclid(period);
        return;
    }
    let remaining = remaining - dt;
    if remaining > 0.0001 {
        //每轮都从第一帧重新包扎，跨过响应时刻的零头留给下一轮。
        if c.anim_time + 0.0001 >= period { c.anim_time = (c.anim_time - period).max(0.0); }
        c.task = CitizenTask::HealPatient { patient_id, bed_id, pickup: None, remaining, magic };
        return;
    }
    let Some(amount) = world.citizens[i].expected_treatment(world, &world.citizens[pi]) else {
        end_visit(world, i);
        return;
    };
    let c = &mut world.citizens[i];
    let grade = c.carrying_quality as u8;
    c.take_hand_cargo();
    c.task = CitizenTask::Idle;
    c.set_anim(AnimState::Idle, true);
    c.idle_timer = 0.4;
    let owner = c.owner;
    world.workshop_item_used(owner, kind);
    world.ledger.mark_dirty();
    world.award_job_action(i, "heal_entity");
    let patient = &mut world.citizens[pi];
    //自疗可以在计时期间继续，首次用药开启的床旁护理间隔不重置。
    if patient.tonic_cd_hours <= 0.0 {
        patient.tonic_cd_hours = world.resources.sleep_rules().health.treatment_hours;
    }
    bedside::apply_dose(world, pi, kind, grade);
    let patient = &mut world.citizens[pi];
    let downed = patient.is_incapacitated();
    world.events.push(SimEvent::MedicineUsed { pos: patient.pos, downed, amount });
    if downed {
        super::restore_guts(world, pi, amount);
    } else {
        patient.hp = (patient.hp + amount).min(patient.max_hp);
    }
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
}

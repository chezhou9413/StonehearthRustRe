use crate::{Citizen, CitizenTask, AnimState, GameWorld, SimEvent};
use crate::medicine::ticks;
use crate::pathfinder::find_path_to_any;
use crate::scheduler::interrupt_citizen_task;
use sh_assets::vanilla::medicine::Magic;

//施法者和接受者的间隔分别检查，普通用药和战斗治疗不占用床旁魔法。
pub(super) fn available(world: &GameWorld, medic: &Citizen, patient: &Citizen) -> Option<Magic> {
    if medic.id == patient.id || medic.buffs.magic_ready > world.tick_count
        || patient.buffs.magic_treated_until > world.tick_count { return None; }
    let rules = world.resources.sleep_rules().health.special.as_ref()?;
    let spell = world.job_benefits(medic).magic_medic?;
    let recover = if patient.is_incapacitated() { spell.guts > 0.0 && patient.guts < world.resources.max_guts() }
        else { spell.hp > 0.0 && patient.hp < patient.max_hp && patient.healing_received(&world.resources, &world.mod_state) > 0.0 };
    (recover || (spell.count > 0 && patient.first_cure(&world.resources, rules, &spell.cures).is_some())).then_some(spell)
}

//成功占到一处可达的床边位置后才中断原有工作。
pub(super) fn dispatch(world: &mut GameWorld, i: usize, patient: usize, bed_id: u32) -> bool {
    let p = &world.citizens[patient];
    let c = &world.citizens[i];
    if available(world, c, p).is_none() { return false; }
    let Some(bed) = super::recovery_bed(world, patient).filter(|b| b.id == bed_id && !b.should_restock && !world.dismantling_fixture(b))
        else { return false; };
    let goals = world.installation_stands(bed);
    let start = c.cell_pos();
    if !world.topology.any_connected(start, &goals) { return false; }
    let Some(path) = find_path_to_any(&world.terrain, start, &goals) else { return false; };
    let patient_id = p.id;
    let remaining = world.resources.vanilla.as_ref().unwrap().constants.cleric_spell.active;
    if !matches!(c.task, CitizenTask::Idle) { interrupt_citizen_task(world, i, false); }
    let c = &mut world.citizens[i];
    c.path = path.into();
    c.task = CitizenTask::HealPatient { patient_id, bed_id: Some(bed_id), pickup: None, remaining, magic: true };
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    true
}

//每次净化后重新评估病情，允许多次处理同一种重伤。施法中断不消耗冷却。
pub(super) fn cast(world: &mut GameWorld, i: usize, pi: usize, dt: f32) {
    let Some(spell) = available(world, &world.citizens[i], &world.citizens[pi]) else {
        super::end_visit(world, i);
        return;
    };
    let pos = world.citizens[pi].pos;
    let c = &mut world.citizens[i];
    if c.anim_state != AnimState::ClericCast {
        let delta = pos - c.pos;
        c.yaw = delta.x.atan2(delta.z);
        c.set_anim(AnimState::ClericCast, true);
        return;
    }
    let CitizenTask::HealPatient { remaining, .. } = &mut c.task else { return };
    *remaining -= dt;
    if *remaining > 0.0001 { return; }
    c.task = CitizenTask::Idle;
    c.set_anim(AnimState::Idle, true);
    c.idle_timer = 0.4;
    c.buffs.magic_ready = world.tick_count + ticks(spell.cooldown);
    let resources = world.resources.clone();
    let rules = resources.sleep_rules().health.special.as_ref().unwrap();
    for _ in 0..spell.count {
        let Some(k) = world.citizens[pi].first_cure(&resources, rules, &spell.cures) else { break };
        let mut strengths = [0; sh_assets::vanilla::medicine::DIAGNOSES.len()];
        strengths[k] = spell.cures[k];
        world.cure_conditions(pi, &strengths);
    }
    let hp = spell.hp * world.citizens[i].herbalist_heal_mult(world);
    let p = &mut world.citizens[pi];
    p.buffs.magic_treated_until = world.tick_count + ticks(rules.magic_hours);
    let (owner, citizen_id) = (p.owner, p.id);
    let amount = if p.is_incapacitated() {
        let restored = spell.guts.min(resources.max_guts() - p.guts);
        super::super::restore_guts(world, pi, restored);
        restored
    } else {
        let restored = (hp * p.healing_received(&resources, &world.mod_state)).min(p.max_hp - p.hp);
        p.hp += restored;
        restored
    };
    world.award_job_action(i, "heal_entity");
    world.events.push(SimEvent::ClericHealed { owner, citizen_id, pos, aura: false, amount });
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
}

//药品只有交付成功才按实物品质结算净化、再次施药机会和副作用。
pub(super) fn apply_dose(world: &mut GameWorld, pi: usize, kind: crate::ResourceId, grade: u8) {
    let resources = world.resources.clone();
    let spec = resources.get(kind).meta.consumable_heal.as_ref().unwrap();
    if let Some(rules) = resources.sleep_rules().health.special.as_ref() {
        if spec.cures.iter().any(|&v| v > 0) { world.cure_conditions(pi, &spec.cures); }
        for (uri, &chance) in &spec.doses[usize::from(grade) - 1].effects {
            if chance <= 0.0 || (chance < 1.0 && world.next_rand_f32() >= chance) { continue; }
            if *uri == rules.remover { world.citizens[pi].tonic_cd_hours = 0.0; }
            else if let Some(id) = rules.condition(uri) { world.apply_condition(pi, id); }
        }
    } else if world.citizens[pi].can_cure_cold_wound(spec.cures[sh_assets::vanilla::medicine::COLD]) {
        world.citizens[pi].buffs.cold_wound = None;
        world.refresh_citizen_health(pi);
    }
}

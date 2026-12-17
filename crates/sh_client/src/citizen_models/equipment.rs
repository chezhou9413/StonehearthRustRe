use sh_assets::vanilla::items::EquipmentModels;
use sh_sim::{AnimState, Citizen, CitizenRace, CitizenTask, GameWorld, GearSlot, HeldTool};

use crate::model_cache::CitizenRigKind;

//巡逻、交战和牧师施法使用战斗装备。切换到搬运、攀爬或作业时同时收起武器和随身效果。
pub(crate) fn weapons_drawn(c: &Citizen, anim: AnimState, carrying: bool) -> bool {
    if carrying || c.is_incapacitated()
        || matches!(anim, AnimState::ClimbUp | AnimState::ClimbDown | AnimState::Swim | AnimState::CarriedPanic)
        || c.held_tool.is_some_and(|t| !matches!(t, HeldTool::Blade | HeldTool::Bow | HeldTool::Mace))
    { return false; }
    matches!(c.task, CitizenTask::Fight { .. } | CitizenTask::PatrolDuty { .. } | CitizenTask::ClericCare { .. })
        || matches!(anim, AnimState::CombatIdle | AnimState::CombatShieldIdle | AnimState::ArcherIdle
            | AnimState::CombatHit | AnimState::ClericCast | AnimState::ClericHeal)
        || anim.is_melee_action() || anim.is_bow_action() || anim.is_defense()
}

//穿戴的实物优先，只有没有升级物品的槽位才使用职业配装。
pub(super) fn models_for<'a>(world: &'a GameWorld, c: &Citizen, slot: GearSlot) -> Option<&'a EquipmentModels> {
    if let Some(item) = c.gear.slot(slot) {
        Some(&world.resources.get(item.resource).meta.equipment.as_ref()?.models)
    } else {
        Some(&world.issued_gear(c, slot)?.models)
    }
}

//兔人与兽人使用实体指定的模型，缺少专属外观时沿用基础人形。
pub(super) fn variant(models: &EquipmentModels, race: CitizenRace, female: bool) -> Option<&str> {
    let specific = match (race, female) {
        (CitizenRace::Rabbit, true) => &models.rabbit_female,
        (CitizenRace::Rabbit, false) => &models.rabbit_male,
        (CitizenRace::Orc, true) => &models.orc_female,
        (CitizenRace::Orc, false) => &models.orc_male,
        _ => &None,
    };
    specific.as_deref().or(if female { models.female.as_deref() } else { None }).or(models.standard.as_deref())
}

//护甲已按部件合入人物模板，这里只返回单个骨骼携带的装备。
pub(crate) fn equipment_parts<'a>(world: &'a GameWorld, c: &Citizen, rig: CitizenRigKind,
    anim: AnimState, carrying: bool) -> impl Iterator<Item = (&'a str, u8, &'static str)> + use<'a> {
    let armed = weapons_drawn(c, anim, carrying);
    let female = sh_sim::HumanAppearanceSpec::decode(c.appearance_id).is_female;
    let race = c.race;
    let locked = c.gear.offhand_locked();
    [
        (GearSlot::MainHand, 0, "mainHand"),
        (GearSlot::LeftArm, 0, "leftArm"),
        (GearSlot::Helmet, rig.equip_head_mode(), "head"),
        (GearSlot::Accessory, rig.equip_torso_mode(), "torso"),
    ].map(|(slot, mode, bone)| {
        if !armed && matches!(slot, GearSlot::MainHand | GearSlot::LeftArm) { return None; }
        if slot == GearSlot::LeftArm && locked { return None; }
        let model = variant(models_for(world, c, slot)?, race, female)?;
        Some((model, mode, bone))
    }).into_iter().flatten()
}

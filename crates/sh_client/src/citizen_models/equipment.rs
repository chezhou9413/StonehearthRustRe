use sh_assets::vanilla::items::EquipmentModels;
use sh_assets::vanilla::recipes::work::{Action, Tool};
use sh_sim::{AnimState, Citizen, CitizenRace, CitizenTask, GameWorld, GearSlot, HeldTool};

use crate::model_cache::CitizenRigKind;

//动作定义可以直接挂载道具，也能使用本职业当前的主手或副手装备。
pub(crate) fn work_parts<'a>(world: &'a GameWorld, c: &'a Citizen, action: &'a Action, age: f32)
    -> impl Iterator<Item = (&'a str, &'a str)> + 'a {
    let female = sh_sim::HumanAppearanceSpec::decode(c.appearance_id).is_female;
    let (_, phase) = action.cycle(female, age);
    action.attachments.iter().filter_map(move |item| {
        if phase < item.start || item.end.is_some_and(|end| phase >= end) { return None; }
        let models = match &item.tool {
            Tool::Item(models) => models,
            Tool::MainHand => models_for(world, c, GearSlot::MainHand)?,
            Tool::OffHand => models_for(world, c, GearSlot::LeftArm)?,
        };
        Some((variant(models, c.race, female)?, item.bone.as_str()))
    })
}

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
    if matches!(slot, GearSlot::Helmet | GearSlot::Mask)
        && let Some(hat) = c.attachments(world, GearSlot::BeeHat) && world.harvesting_hive(c) {
        return if slot == GearSlot::Helmet { hat.helmet.as_ref().map(|piece| &piece.models) } else { hat.mask.as_deref() };
    }
    if slot == GearSlot::Helmet && c.gear.helmet_locked() { return None; }
    if slot == GearSlot::Pavise && let Some(p) = c.pavise(world) { return Some(&p.models); }
    if let Some(item) = c.gear.slot(slot) {
        Some(&world.resources.get(item.resource).meta.equipment.as_ref()?.models)
    } else {
        if matches!(slot, GearSlot::RightArm | GearSlot::Mask)
            && let Some(armor) = c.attachments(world, GearSlot::Torso) {
            let model = match slot {
                GearSlot::RightArm => armor.right_arm.as_deref(),
                _ => armor.mask.as_deref(),
            };
            if model.is_some() { return model; }
        }
        Some(&world.issued_gear(c, slot)?.models)
    }
}

//先按种族和性别选定整套部件，避免在不同款式间混用衣服和配饰。
pub(super) fn layers(models: &EquipmentModels, race: CitizenRace, female: bool) -> &[String] {
    let specific: &[String] = match (race, female) {
        (CitizenRace::Rabbit, true) => &models.rabbit_female,
        (CitizenRace::Rabbit, false) => &models.rabbit_male,
        (CitizenRace::Orc, true) => &models.orc_female,
        (CitizenRace::Orc, false) => &models.orc_male,
        _ => &[],
    };
    if !specific.is_empty() { specific }
    else if female && !models.female.is_empty() { &models.female }
    else { &models.standard }
}

//手持工具和单骨骼挂件使用主模型。
pub(super) fn variant(models: &EquipmentModels, race: CitizenRace, female: bool) -> Option<&str> {
    layers(models, race, female).first().map(String::as_str)
}

//护甲已按部件合入人物模板，这里只返回单个骨骼携带的装备。
pub(crate) fn equipment_parts<'a>(world: &'a GameWorld, c: &Citizen, rig: CitizenRigKind,
    anim: AnimState, carrying: bool) -> impl Iterator<Item = (&'a str, u8, &'static str)> + use<'a> {
    let armed = weapons_drawn(c, anim, carrying);
    //护甲和蜂帽能在其他槽位显示配件，其余空槽无需再解析模型。
    let mut slots = world.default_gear_slots(c);
    if c.gear.slot(GearSlot::Torso).is_some() {
        slots |= GearSlot::Helmet.bit() | GearSlot::RightArm.bit() | GearSlot::Mask.bit();
    }
    if c.gear.slot(GearSlot::BeeHat).is_some() {
        slots |= GearSlot::Helmet.bit() | GearSlot::Mask.bit();
    }
    let female = sh_sim::HumanAppearanceSpec::decode(c.appearance_id).is_female;
    let race = c.race;
    let locked = c.gear.offhand_locked();
    let deployed = c.pavise(world).is_some();
    //研钵占用饰品槽，但使用手持模型坐标，只有研磨时才显示整套工具。
    let pestle = c.attachments(world, GearSlot::Accessory).and_then(|kit| kit.pestle.as_deref());
    let grinding = pestle.filter(|_| anim == AnimState::HerbalistGrind && !carrying
        && c.held_tool == Some(HeldTool::Pestle)).and_then(|p| {
        let mortar = models_for(world, c, GearSlot::Accessory)?;
        Some([(variant(mortar, race, female)?, 0, "offHand"), (variant(p, race, female)?, 0, "mainHand")])
    });
    let tool = c.held_tool.filter(|_| grinding.is_none()).and_then(|t| c.kit_tool(world, t))
        .and_then(|item| variant(&item.models, race, female));
    [
        (GearSlot::MainHand, 0, "mainHand"),
        (GearSlot::LeftArm, 0, "leftArm"),
        (GearSlot::Helmet, rig.equip_head_mode(), "head"),
        (GearSlot::Accessory, rig.equip_torso_mode(), "torso"),
        (GearSlot::Cape, rig.equip_torso_mode(), "torso"),
        (GearSlot::Backpack, rig.equip_torso_mode(), "torso"),
        (GearSlot::RightArm, 0, "rightArm"),
        (GearSlot::Mask, 0, "head"),
        if deployed { (GearSlot::Pavise, 0, "pavise") } else { (GearSlot::Pavise, rig.equip_torso_mode(), "torso") },
    ].map(|(slot, mode, bone)| {
        if !armed && matches!(slot, GearSlot::MainHand | GearSlot::LeftArm) { return None; }
        if slot == GearSlot::Accessory && pestle.is_some() { return None; }
        if slots & slot.bit() == 0 && c.gear.slot(slot).is_none() { return None; }
        if slot == GearSlot::LeftArm && locked { return None; }
        let model = variant(models_for(world, c, slot)?, race, female)?;
        Some((model, mode, bone))
    }).into_iter().flatten().chain(tool.map(|model| (model, 0, "mainHand")))
        .chain(grinding.into_iter().flatten())
}

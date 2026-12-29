use sh_assets::i18n as lang;
use std::collections::HashMap;

use glam::{Mat4, Quat, Vec3};
use sh_assets::AssetDatabase;
use sh_assets::rig::{BonePose, RigAnimation, RigSkeleton};
use std::ops::Range;

use crate::model_cache::RiggedPart;
mod body;

const ACE_DRAGON_RIG: &str = "stonehearth_ace/data/rigs/entities/monster/dragon/dragon.json";

//生物的共用骨架、动作和按骨骼拆分的网格。
pub struct RiggedCreature {
    pub rig: RigSkeleton,
    pub parts: Vec<RiggedPart>,
    base: Range<usize>,
    variants: Vec<Vec<Range<usize>>>,
    pub anim_idle: RigAnimation,
    pub anim_combat_idle: Option<RigAnimation>,
    pub anim_run: RigAnimation,
    anim_combat_run: Option<RigAnimation>,
    pub anim_attack: Option<RigAnimation>,
    pub melee: HashMap<sh_sim::AnimState, RigAnimation>,
    pub pet_actions: HashMap<&'static str, (RigAnimation, bool)>,
}

//同一生物的所有骨骼共用已经选定的动作和时间。
pub(crate) struct CreaturePose<'a> {
    pub rig: &'a RiggedCreature,
    clip: &'a RigAnimation,
    time: f32,
    looping: bool,
}

impl CreaturePose<'_> {
    //高亮与正常渲染使用相同的部件变换。
    pub fn matrix(&self, base: Mat4, bone: &str) -> Mat4 {
        self.rig.sample_clip(base, bone, self.clip, self.time, self.looping)
    }
}

impl RiggedCreature {
    //按稳定的实体编号逐组选取外观，读档、联机和离场前最后一帧使用同一组合。
    pub fn hostile_parts(&self, id: u32) -> impl Iterator<Item = usize> + '_ {
        let mut index = id as usize;
        self.base.clone().chain(self.variants.iter().flat_map(move |group| {
            let parts = group[index % group.len()].clone();
            index /= group.len();
            parts
        }))
    }

    //来客和动物优先播放当前演出，其余时间按移动状态选择动作。
    pub fn pose<'a>(&'a self, time: f32, moving: bool, gesturing: bool,
        action: Option<(&'a RigAnimation, f32, bool)>) -> CreaturePose<'a> {
        let (clip, time, looping) = action.unwrap_or_else(|| {
            let (clip, looping) = self.motion_clip(moving, gesturing, false);
            (clip, time, looping)
        });
        CreaturePose { rig: self, clip, time, looping }
    }

    //一次性动作结束后恢复普通姿态，进食会持续到实际吃完。
    pub fn pet_clip(&self, name: Option<&str>, time: f32, eating: bool) -> Option<(&RigAnimation, f32, bool)> {
        let (clip, looping) = self.pet_actions.get(name?)?;
        let repeat = eating || *looping;
        (repeat || time < clip.duration_sec()).then_some((clip, time, repeat))
    }

    //敌军身体、手持物和头顶效果共用动作和播放时刻。
    pub fn hostile_clip<'a>(&'a self, m: &sh_sim::HostileUnit, pose: &crate::motion::Pose,
        job: Option<(&'a RigAnimation, f32, bool, bool)>) -> (&'a RigAnimation, f32, bool) {
        //受击覆盖搬运和攻击。没有受击剪辑的物种原地待机，不能误播攻击。
        if pose.anim_state == sh_sim::AnimState::CombatHit {
            return match self.melee.get(&pose.anim_state) {
                Some(clip) => (clip, pose.anim_time, false),
                None => (&self.anim_idle, pose.anim_time, true),
            };
        }
        if let Some((clip, time, looping, _)) = job { return (clip, time, looping); }
        if (m.melee_pose.is_some() || m.panic.is_some()) && let Some(clip) = self.melee.get(&pose.anim_state) {
            return (clip, pose.anim_time, m.panic.is_some());
        }
        let in_combat = m.target_citizen.is_some() || m.siege_aim.is_some();
        let (clip, looping) = self.motion_clip(m.moving, m.attack_anim_timer > 0.0, in_combat);
        (clip, pose.anim_time, looping)
    }

    //基础攻击优先于跑动，接敌时使用本物种的战斗跑动和待机动作。
    fn motion_clip(&self, moving: bool, attacking: bool, in_combat: bool) -> (&RigAnimation, bool) {
        if attacking && let Some(atk) = &self.anim_attack {
            (atk, false)
        } else if moving && in_combat && let Some(run) = &self.anim_combat_run {
            (run, true)
        } else if moving {
            (&self.anim_run, true)
        } else if in_combat && let Some(cidle) = &self.anim_combat_idle {
            (cidle, true)
        } else {
            (&self.anim_idle, true)
        }
    }

    //有专属战斗动作的召唤物按实际出手时刻播放，冷却期间回到战斗待机。
    pub fn summon_clip(&self, w: &sh_sim::WildCritter, world: &sh_sim::GameWorld, time: f32)
        -> Option<(&RigAnimation, f32, bool)> {
        if self.anim_combat_run.is_none() || !w.summon_in_combat() { return None; }
        if let Some(attack) = &self.anim_attack && let Some(age) = w.summon_attack_age(world)
            && age < attack.duration_sec() {
            return Some((attack, age, false));
        }
        let (clip, looping) = self.motion_clip(w.moving, false, true);
        Some((clip, time, looping))
    }

    //演出和常规移动共用骨骼原点及缺省姿态。
    pub fn sample_clip(&self, entity_mat: Mat4, bone_name: &str, anim: &RigAnimation, anim_time: f32, looping: bool) -> Mat4 {
        let pose = anim
            .sample_bone_mode(bone_name, anim_time, looping)
            .unwrap_or_else(|| BonePose {
                pos: self
                    .rig
                    .bones
                    .get(bone_name)
                    .copied()
                    .unwrap_or(self.rig.root_pivot)
                    - self.rig.root_pivot,
                rot: Quat::IDENTITY,
                scale: Vec3::ONE,
            });
        entity_mat * Mat4::from_scale_rotation_translation(pose.scale, pose.rot, pose.pos)
    }

}

//按实体 JSON 的 animation_table 映射每个生物 .qb 到真实骨骼与动画文件
pub fn creature_rig_spec(
    qb_path: &str,
) -> Option<(&'static str, &'static str, &'static str, Option<&'static str>)> {
    if qb_path.contains("/pets/jacko/") || qb_path.contains("/pets/koda/") {
        let rig = if qb_path.contains("/pets/jacko/") {
            "stonehearth/data/rigs/entities/pets/jacko/jacko.json"
        } else {
            "stonehearth/data/rigs/entities/pets/koda/koda.json"
        };
        return Some((
            rig,
            "stonehearth/data/rigs/entities/pets/kitten/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/pets/kitten/animations/run.json",
            None,
        ));
    }
    //各物种使用实体的 animation_table，蛋仍以静态模型绘制。
    if qb_path.contains("/pets/") && !qb_path.contains("/egg/") {
        //ACE 的成熟龙和成龙共用模型，目录名沿用幼龙，但翼根、下颚和躯干的关节不同。
        if matches!(qb_path.strip_prefix("stonehearth_ace/entities/pets/dragon_whelp_"),
            Some("copper/dragon_copper.qb" | "fire/dragon_fire.qb" | "ice/dragon_ice.qb" | "nature/dragon_nature.qb"))
        {
            return Some((
                ACE_DRAGON_RIG,
                "stonehearth_ace/data/rigs/entities/monster/dragon/animations/idle_breathe.json",
                "stonehearth_ace/data/rigs/entities/monster/dragon/animations/run.json",
                Some("stonehearth_ace/data/rigs/entities/monster/dragon/animations/combat_scratch.json"),
            ));
        }
        macro_rules! pet_rig {
            ($species:literal) => {
                if qb_path.contains(concat!("/pets/", $species, "/")) {
                    return Some((
                        concat!("stonehearth/data/rigs/entities/pets/", $species, "/", $species, ".json"),
                        concat!("stonehearth/data/rigs/entities/pets/", $species, "/animations/idle_breathe.json"),
                        concat!("stonehearth/data/rigs/entities/pets/", $species, "/animations/run.json"),
                        None,
                    ));
                }
            };
        }
        pet_rig!("kitten");
        pet_rig!("mammoth");
        pet_rig!("collie");
        pet_rig!("dragon_whelp_copper");
        pet_rig!("dragon_whelp_fire");
        pet_rig!("dragon_whelp_ice");
        pet_rig!("dragon_whelp_nature");
    }
    if qb_path.contains("/corrupt_beetle/") {
        return Some((
            "stonehearth/data/rigs/entities/corruption/corrupt_beetle/corrupt_beetle.json",
            "stonehearth/data/rigs/entities/critters/beetle/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/critters/beetle/animations/run.json",
            Some("stonehearth/data/rigs/entities/critters/beetle/animations/combat_bite.json"),
        ));
    }
    if qb_path.contains("/beetle/") || qb_path.contains("/bitsy_ant/") || qb_path.contains("/doodles/") {
        return Some((
            "stonehearth/data/rigs/entities/critters/beetle/beetle.json",
            "stonehearth/data/rigs/entities/critters/beetle/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/critters/beetle/animations/run.json",
            None,
        ));
    }
    if qb_path.contains("/npc/hestia/") || qb_path.contains("/npc/dragonborn/") {
        return if qb_path.ends_with("emma.qb") || qb_path.ends_with("lily.qb") {
            Some((
                "stonehearth/data/rigs/entities/humans/skeletons/female.json",
                "stonehearth/data/rigs/entities/humans/animations/female/idle_breathe.json",
                "stonehearth/data/rigs/entities/humans/animations/female/run.json",
                Some("stonehearth/data/rigs/entities/humans/animations/female/emote_reservation.json"),
            ))
        } else {
            Some((
                "stonehearth/data/rigs/entities/humans/skeletons/male.json",
                "stonehearth/data/rigs/entities/humans/animations/male/idle_breathe.json",
                "stonehearth/data/rigs/entities/humans/animations/male/run.json",
                qb_path.contains("/npc/hestia/").then_some("stonehearth/data/rigs/entities/humans/animations/male/emote_reservation.json"),
            ))
        };
    }
    if qb_path.contains("/red_fox_wolf/") {
        return Some((
            "stonehearth/data/rigs/entities/critters/red_fox_wolf/red_fox_wolf.json",
            "stonehearth/data/rigs/entities/critters/wolf/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/critters/wolf/animations/run.json",
            None,
        ));
    }
    if qb_path.contains("/rabbit/")
        || qb_path.contains("/red_fox/")
        || qb_path.contains("/racoon/")
        || qb_path.contains("/squirrel/")
    {
        return Some((
            "stonehearth/data/rigs/entities/critters/rabbit/rabbit.json",
            "stonehearth/data/rigs/entities/critters/rabbit/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/critters/rabbit/animations/run.json",
            None,
        ));
    }
    if qb_path.contains("/deer/") || qb_path.contains("/deer_horned/") {
        return Some((
            "stonehearth/data/rigs/entities/critters/deer/deer.json",
            "stonehearth/data/rigs/entities/critters/deer/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/critters/deer/animations/run.json",
            None,
        ));
    }
    if qb_path.contains("/sheep/") {
        return Some((
            "stonehearth/data/rigs/entities/critters/sheep/sheep.json",
            "stonehearth/data/rigs/entities/critters/sheep/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/critters/sheep/animations/run.json",
            None,
        ));
    }
    //受精蛋使用静态模型，不能根据上层目录给它绑定成鸟骨架。
    if qb_path.contains("/egg/") { return None; }
    if qb_path.contains("/poyo/young/") || qb_path.contains("/poyo_sandy/young_sandy/") {
        return Some((
            "stonehearth/data/rigs/entities/critters/poyo_young/poyo_young.json",
            "stonehearth/data/rigs/entities/critters/poyo_young/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/critters/poyo_young/animations/run.json",
            None,
        ));
    }
    if qb_path.contains("/poyo/") {
        return Some((
            "stonehearth/data/rigs/entities/critters/poyo/poyo.json",
            "stonehearth/data/rigs/entities/critters/poyo/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/critters/poyo/animations/run.json",
            None,
        ));
    }
    if qb_path.contains("/corrupt_wolf/") {
        return Some((
            "stonehearth/data/rigs/entities/corruption/corrupt_wolf/corrupt_wolf.json",
            "stonehearth/data/rigs/entities/critters/wolf/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/critters/wolf/animations/run.json",
            Some("stonehearth/data/rigs/entities/critters/wolf/animations/combat_scratch.json"),
        ));
    }
    if qb_path.contains("/corrupt_zilla/") {
        return Some((
            "stonehearth/data/rigs/entities/corruption/corrupt_zilla/corrupt_zilla.json",
            "stonehearth/data/rigs/entities/monster/forest/alligator/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/monster/forest/alligator/animations/run.json",
            Some("stonehearth/data/rigs/entities/monster/forest/alligator/animations/bite.json"),
        ));
    }
    if qb_path.contains("/corrupt_hearthling/") {
        return Some((
            "stonehearth/data/rigs/entities/corruption/corrupt_hearthling/corrupt_hearthling.json",
            "stonehearth/data/rigs/entities/humans/animations/male/idle_breathe.json",
            "stonehearth/data/rigs/entities/humans/animations/male/run.json",
            Some("stonehearth/data/rigs/entities/humans/animations/male/combat_1h_heal_short.json"),
        ));
    }
    if qb_path.contains("/alligator/") {
        return Some((
            "stonehearth/data/rigs/entities/monster/forest/alligator/alligator.json",
            "stonehearth/data/rigs/entities/monster/forest/alligator/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/monster/forest/alligator/animations/run.json",
            Some("stonehearth/data/rigs/entities/monster/forest/alligator/animations/bite.json"),
        ));
    }
    if qb_path.contains("/little_stone_golem/") {
        return Some((
            "stonehearth/data/rigs/entities/monster/forest/little_stone_golem/little_stone_golem.json",
            "stonehearth/data/rigs/entities/monster/goblins/goblin/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/monster/goblins/goblin/animations/run.json",
            Some("stonehearth/data/rigs/entities/monster/goblins/goblin/animations/combat_1h_forehand.json"),
        ));
    }
    if qb_path.contains("/boar/") {
        return Some((
            "stonehearth/data/rigs/entities/critters/boar/boar.json",
            "stonehearth/data/rigs/entities/critters/wolf/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/critters/wolf/animations/run.json",
            Some("stonehearth/data/rigs/entities/critters/wolf/animations/combat_bite.json"),
        ));
    }
    if qb_path.contains("/jacko/") {
        return Some((
            "stonehearth/data/rigs/entities/monster/forest/jacko/jacko.json",
            "stonehearth/data/rigs/entities/critters/wolf/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/critters/wolf/animations/run.json",
            Some("stonehearth/data/rigs/entities/critters/wolf/animations/combat_scratch.json"),
        ));
    }
    if qb_path.contains("/ostrich/") || qb_path.contains("/ostrich_young/") || qb_path.contains("/duckduck/") {
        return Some((
            "stonehearth/data/rigs/entities/monster/avian/ostrich/ostrich.json",
            "stonehearth/data/rigs/entities/monster/avian/ostrich/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/monster/avian/ostrich/animations/run.json",
            Some("stonehearth/data/rigs/entities/monster/avian/ostrich/animations/combat_bite.json"),
        ));
    }
    if qb_path.contains("/monsters/mammoth/mammoth/") {
        return Some((
            "stonehearth/data/rigs/entities/monster/mammoth/mammoth/mammoth.json",
            "stonehearth/data/rigs/entities/monster/mammoth/mammoth/animations/idle_breath.json",
            "stonehearth/data/rigs/entities/monster/mammoth/mammoth/animations/walk.json",
            Some("stonehearth/data/rigs/entities/monster/mammoth/mammoth/animations/bite.json"),
        ));
    }
    if qb_path.contains("/wolf/") || qb_path.contains("/big_wolf/") || qb_path.contains("/goblin_wolf/") || qb_path.contains("/kobold_wolf/") {
        return Some((
            "stonehearth/data/rigs/entities/critters/wolf/wolf.json",
            "stonehearth/data/rigs/entities/critters/wolf/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/critters/wolf/animations/run.json",
            Some("stonehearth/data/rigs/entities/critters/wolf/animations/combat_bite.json"),
        ));
    }
    if qb_path.contains("/wolf_skeleton/") {
        return Some((
            "stonehearth/data/rigs/entities/monster/undead/wolf_skeleton/wolf_skeleton.json",
            "stonehearth/data/rigs/entities/critters/wolf/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/critters/wolf/animations/run.json",
            Some("stonehearth/data/rigs/entities/critters/wolf/animations/combat_bite.json"),
        ));
    }
    if qb_path.contains("/cougar/") {
        return Some((
            "stonehearth/data/rigs/entities/monster/forest/cougar/cougar.json",
            "stonehearth/data/rigs/entities/critters/wolf/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/critters/wolf/animations/run.json",
            Some("stonehearth/data/rigs/entities/critters/wolf/animations/combat_bite.json"),
        ));
    }
    if qb_path.contains("/kobolds/kobold/") || qb_path.contains("/kobolds/outfits/") {
        return Some((
            "stonehearth/data/rigs/entities/humans/skeletons/male.json",
            "stonehearth/data/rigs/entities/humans/animations/male/idle_breathe.json",
            "stonehearth/data/rigs/entities/humans/animations/male/run.json",
            Some("stonehearth/data/rigs/entities/humans/animations/male/archer_1h_shoot.json"),
        ));
    }
    if qb_path.contains("/goblins/goblin/") || qb_path.contains("/goblins/outfits/") || qb_path.contains("/undead/necromancer/") {
        return Some((
            "stonehearth/data/rigs/entities/monster/goblins/goblin/goblin.json",
            "stonehearth/data/rigs/entities/monster/goblins/goblin/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/monster/goblins/goblin/animations/run.json",
            Some("stonehearth/data/rigs/entities/monster/goblins/goblin/animations/combat_1h_forehand.json"),
        ));
    }
    if qb_path.contains("/ogres/ogre/") || qb_path.contains("/ogres/tank_outfit/") {
        return Some((
            "stonehearth/data/rigs/entities/monster/ogre/ogre.json",
            "stonehearth/data/rigs/entities/monster/ogre/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/monster/ogre/animations/run.json",
            Some("stonehearth/data/rigs/entities/monster/ogre/animations/combat_1h_forehand.json"),
        ));
    }
    if qb_path.contains("/entling/") {
        return Some((
            "stonehearth/data/rigs/entities/monster/forest/entling/entling.json",
            "stonehearth/data/rigs/entities/monster/goblins/goblin/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/monster/goblins/goblin/animations/run.json",
            Some("stonehearth/data/rigs/entities/monster/goblins/goblin/animations/combat_1h_forehand.json"),
        ));
    }
    if qb_path.contains("/entling_mage/") {
        return Some((
            "stonehearth/data/rigs/entities/monster/forest/entling_mage/entling_mage.json",
            "stonehearth/data/rigs/entities/monster/forest/entling_mage/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/monster/forest/entling_mage/animations/run.json",
            Some("stonehearth/data/rigs/entities/monster/forest/entling_mage/animations/combat_attack_range.json"),
        ));
    }
    if qb_path.contains("/stone_golem/") {
        return Some((
            "stonehearth/data/rigs/entities/monster/forest/stone_golem/stone_golem.json",
            "stonehearth/data/rigs/entities/monster/forest/stone_golem/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/monster/forest/stone_golem/animations/run.json",
            Some("stonehearth/data/rigs/entities/monster/forest/stone_golem/animations/combat_smash.json"),
        ));
    }
    if qb_path.contains("/zilla/") {
        return Some((
            "stonehearth/data/rigs/entities/monster/forest/zilla/zilla.json",
            "stonehearth/data/rigs/entities/monster/forest/alligator/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/monster/forest/alligator/animations/run.json",
            Some("stonehearth/data/rigs/entities/monster/forest/alligator/animations/bite.json"),
        ));
    }
    if qb_path.contains("/loot_chest_fake/") {
        return Some((
            "stonehearth/data/rigs/entities/monster/evil/loot_chest_fake/loot_chest_fake.json",
            "stonehearth/data/rigs/entities/monster/evil/loot_chest_fake/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/monster/evil/loot_chest_fake/animations/run.json",
            Some("stonehearth/data/rigs/entities/monster/evil/loot_chest_fake/animations/combat_attack.json"),
        ));
    }
    if qb_path.contains("/corrupt_squid/") {
        return Some((
            "stonehearth/data/rigs/entities/titan/corrupt_squid/corrupt_squid.json",
            "stonehearth/data/rigs/entities/titan/corrupt_squid/animations/idle_breathe.json",
            "stonehearth/data/rigs/entities/titan/corrupt_squid/animations/idle_breathe.json",
            Some("stonehearth/data/rigs/entities/titan/corrupt_squid/animations/cast.json"),
        ));
    }
    if qb_path.contains("/orcs/orc/") || qb_path.contains("/orcs/warchief_outfit/")
        || qb_path.contains("/undead/skeleton/")
        || qb_path.contains("/undead/zombie/")
        || qb_path.contains("/undead/wight/")
    {
        return Some((
            "stonehearth/data/rigs/entities/humans/skeletons/male.json",
            "stonehearth/data/rigs/entities/humans/animations/male/idle_breathe.json",
            "stonehearth/data/rigs/entities/humans/animations/male/run.json",
            Some("stonehearth/data/rigs/entities/humans/animations/male/combat_1h_forehand.json"),
        ));
    }
    None
}

//按骨骼枢轴拆分生物模型并加载对应的动作。
pub fn build_rigged_creature(
    device: &wgpu::Device,
    assets: &AssetDatabase,
    qb_path: &str,
) -> Option<RiggedCreature> {
    //猎场扩展物种按实体的骨架和动作目录加载，产物与动作不依赖模型文件名。
    let game = assets.vanilla.animal_products.trapping.game.iter().find(|g| {
        use sh_assets::palette::BiomeKind;
        g.animal.model(BiomeKind::TEMPERATE) == qb_path || g.animal.model(BiomeKind::DESERT) == qb_path
    });
    let (rig_path, idle_path, run_path, atk_path) = if let Some((rig, idle, run)) = assets.vanilla.monsters_gm.mod_unit_rig(qb_path) {
        (rig, idle, run, None)
    } else if qb_path == MonsterKind::BuildingTentacle.qb_path()
        || qb_path == MonsterKind::SnaringTentacle.qb_path() {
        let rules = &assets.vanilla.tentacles;
        let idle = rules.idle.clip.path.as_str();
        (rules.table.as_str(), idle, idle, None)
    } else if let Some(body) = assets.resources.encounters.visitors.get(qb_path) {
        (body.rig.as_str(), body.idle.as_str(), body.run.as_str(), body.gesture.as_deref())
    } else if let Some(fish) = assets.resources.activities.aquatic.iter()
        .find(|d| d.stages.iter().any(|s| s.model == qb_path)) {
        (fish.rig.as_str(), fish.motions[0].as_str(), fish.motions[1].as_str(), Some(fish.motions[2].as_str()))
    } else if let Some(g) = game {
        let motion = &g.animal.motion;
        let attack = creature_rig_spec(qb_path).and_then(|spec| spec.3);
        (motion.rig.as_str(), motion.idle.as_str(), motion.run.as_str(), attack)
    } else if let Some(animal) = assets.resources.biomes.iter().filter_map(|b| b.cavern.as_ref())
        .flat_map(|c| &c.wildlife).find(|a| a.model == qb_path) {
        let base = sh_sim::CritterKind::from(animal.base);
        creature_rig_spec(base.qb_path(&assets.resources))?
    } else if let Some(body) = assets.vanilla.monsters_gm.spawn_rigs.get(qb_path) {
        (body.rig.as_str(), body.idle.as_str(), body.run.as_str(), None)
    } else if let Some(npc) = assets.vanilla.celebrations.guests.iter().find(|npc| npc.model == qb_path) {
        //各王国的使者包含人类、动物、兔人和哥布林，按人口表实际指定的骨架与动作播放。
        let [idle, run] = npc.actions.map(|i| assets.vanilla.celebrations.actions[i].clip.as_str());
        (npc.rig.as_str(), idle, run, None)
    } else if let Some(spec) = creature_rig_spec(qb_path) {
        spec
    } else {
        //牧场扩展物种按实体加载动作，毛色变体无需单独登记。
        let motion = assets.vanilla.ecology.pasture_animals.iter().find_map(|a| a.stages.motion_for(qb_path))?;
        (motion.rig.as_str(), motion.idle.as_str(), motion.run.as_str(), None)
    };
    let choices = assets.vanilla.monsters_gm.body_variants.get(qb_path);
    let rig_path = choices.map_or(rig_path, |body| body.rig.as_str());
    let rig = assets.load_rig(rig_path).ok()?;
    let anim_idle = assets.load_animation("idle", idle_path).ok()?;
    let anim_run = assets.load_animation("run", run_path).ok()?;
    let anim_attack = atk_path.and_then(|p| assets.load_animation("attack", p).ok());
    //人形敌人的攻击和防御按实际骨架加载，动物沿用各自的咬击、抓挠等动作。
    let mut melee = HashMap::new();
    //同一骨架可被多个战宠复用，动作由各自定义指定。
    for d in assets.vanilla.monsters_gm.mod_critters.iter().filter(|d| d.models.iter().any(|p| p == qb_path)) {
        let Some(path) = &d.attack_clip else { continue };
        match assets.load_animation("attack", path) {
            Ok(clip) => { melee.insert(sh_sim::companion_attack_pose(d.profile.motion), clip); }
            Err(e) => log::warn!("战宠 {} 无法加载动作 {path}，{e}", d.entity),
        }
    }
    //远程动作按射手和施法者的主手查找。
    use sh_sim::MonsterKind;
    let templates: &[MonsterKind] = if qb_path.contains("/kobolds/kobold/") {
        &[MonsterKind::KoboldArcher, MonsterKind::KoboldThief]
    } else if qb_path.contains("/corrupt_hearthling/") {
        &[MonsterKind::CorruptHearthling]
    } else { &[] };
    if qb_path.contains("/orcs/orc/") && let Some(spell) = MonsterKind::OrcCleric.tuning(&assets.vanilla)
        .and_then(|def| def.moves.healing(0)) {
        match assets.load_animation("combat_heal", &spell.clip.path) {
            Ok(clip) => { melee.insert(sh_sim::AnimState::ClericCast, clip); }
            Err(err) => log::warn!("{}", lang::trf("client.creature_models.vicar_movement_reading_failed", &[format_args!("{}", spell.clip.path), format_args!("{err}")])),
        }
    }
    let rules = &assets.vanilla.constants.melee;
    let mut hit_stun = match idle_path.rsplit_once('/').map(|(dir, _)| dir) {
        Some("stonehearth/data/rigs/entities/humans/animations/male") => Some(&rules.human_hit_stun),
        Some("stonehearth/data/rigs/entities/monster/goblins/goblin/animations") => Some(&rules.goblin_hit_stun),
        _ => None,
    };
    //按实际动作表匹配，借用同一动画目录的不同物种仍可播放各自的剪辑。
    for def in assets.vanilla.monsters_gm.monsters.values().filter(|d| d.moves.rig_table.as_deref() == Some(rig_path)) {
        hit_stun = def.moves.hit_stun.as_ref();
        for (motion, clip) in def.moves.clips() {
            let state = sh_sim::world_gameplay::strikes::animation(motion);
            if melee.contains_key(&state) { continue; }
            match assets.load_animation(motion.effect(), &clip.path) {
                Ok(clip) => { melee.insert(state, clip); }
                Err(err) => log::warn!("{}", lang::trf("client.creature_models.monster_model_actions_reading_failed", &[format_args!("{qb_path}"), format_args!("{}", clip.path), format_args!("{err}")])),
            }
        }
    }
    if let Some(clip) = hit_stun {
        match assets.load_animation("hit_stun", &clip.path) {
            Ok(anim) => { melee.insert(sh_sim::AnimState::CombatHit, anim); }
            Err(err) => log::warn!("{}", lang::trf("client.creature_models.monster_model_action_being_hit", &[format_args!("{qb_path}"), format_args!("{}", clip.path), format_args!("{err}")])),
        }
    }
    let spawned = assets.vanilla.monsters_gm.monsters.values()
        .filter(|d| d.moves.rig_table.as_deref() == Some(rig_path) && assets.vanilla.monsters_gm.spawn_models.contains_key(&d.key));
    for shot in templates.iter().filter_map(|kind| kind.tuning(&assets.vanilla)).chain(spawned).flat_map(|def| def.moves.shots()) {
        let state = sh_sim::AnimState::enemy_shot(shot.motion);
        if melee.contains_key(&state) { continue; }
        let path = &shot.clip.path;
        match assets.load_animation("ranged", path) {
            Ok(clip) => { melee.insert(state, clip); }
            Err(err) => log::warn!("{}", lang::trf("client.creature_models.monster_model_could_read_remote", &[format_args!("{qb_path}"), format_args!("{path}"), format_args!("{err}")])),
        }
    }
    if let Some((folder, _)) = idle_path.rsplit_once('/') && matches!(folder,
        "stonehearth/data/rigs/entities/humans/animations/male"
        | "stonehearth/data/rigs/entities/humans/animations/female"
        | "stonehearth/data/rigs/entities/monster/goblins/goblin/animations"
        | "stonehearth/data/rigs/entities/monster/ogre/animations")
    {
        use sh_sim::AnimState;
        use sh_assets::vanilla::jobs::{DefenseMotion, MeleeMotion};
        for (state, name) in [
            (AnimState::MeleeSwing, MeleeMotion::Forehand.effect()),
            (AnimState::MeleeBackhand, MeleeMotion::Backhand.effect()),
            (AnimState::MeleeTwoHanded, MeleeMotion::TwoHanded.effect()),
            (AnimState::Dodge, DefenseMotion::Dodge.effect()),
            (AnimState::Parry, DefenseMotion::Parry.effect()),
            (AnimState::ShieldBlock, DefenseMotion::Block.effect()),
            (AnimState::Panic, "run_panic"),
            (AnimState::Cower, "cower"),
        ] {
            if melee.contains_key(&state) { continue; }
            let path = format!("{folder}/{name}.json");
            //食人魔等没有专用逃跑动作的骨架继续使用自己的跑步剪辑。
            if state == AnimState::Panic && !assets.vfs.contains_file(&path) { continue; }
            match assets.load_animation(name, &path) {
                Ok(clip) => { melee.insert(state, clip); }
                Err(err) => log::warn!("{}", lang::trf("client.creature_models.monster_model_could_read_action", &[format_args!("{qb_path}"), format_args!("{path}"), format_args!("{err}")])),
            }
        }
    }
    //宠物的动作名由效果表映射到具体动画，部分物种共用其它骨架的动画目录。
    let mut pet_actions = HashMap::new();
    if (game.is_some() || rig_path == ACE_DRAGON_RIG || idle_path.contains("/pets/") || idle_path.contains("/critters/") || idle_path.contains("/avian/ostrich/"))
        && let Some((root, _)) = idle_path.rsplit_once('/')
        && let Some((folder, _)) = rig_path.rsplit_once('/')
    {
        for name in ["sleep", "eat", "emote_cute", "sit_on_ground", "idle_look_around"] {
            let effect = format!("{folder}/effects/{name}.json");
            if !assets.vfs.contains_file(&effect) { continue; }
            let doc = match assets.registry.load_merged_json(&assets.vfs, &effect) {
                Ok(doc) => doc,
                Err(e) => { log::warn!("{}", lang::trf("client.creature_models.patient_effects_reading_failed", &[format_args!("{effect}"), format_args!("{e}")])); continue; }
            };
            let track = &doc["tracks"]["animation"];
            let Some(file) = track["animation"].as_str() else { continue };
            let path = format!("{root}/{file}");
            if !assets.vfs.contains_file(&path) { continue; }
            match assets.load_animation(name, &path) {
                Ok(mut clip) => {
                    clip.fps *= track["speed"].as_f64().unwrap_or(1.0) as f32;
                    pet_actions.insert(name, (clip, track["loop"].as_bool().unwrap_or(false)));
                }
                Err(e) => log::warn!("{}", lang::trf("client.creature_models.pet_action_reading_failed", &[format_args!("{path}"), format_args!("{e}")])),
            }
        }
    }
    let combat_idle_path = if rig_path == ACE_DRAGON_RIG {
        Some("stonehearth_ace/data/rigs/entities/monster/dragon/animations/combat_idle.json")
    } else if qb_path.contains("/kobolds/kobold/") || qb_path.contains("/kobolds/outfits/") {
        Some("stonehearth/data/rigs/entities/humans/animations/male/archer_combat_1h_idle.json")
    } else if qb_path.contains("/goblins/goblin/")
        || qb_path.contains("/undead/necromancer/")
        || qb_path.contains("/entling/")
        || qb_path.contains("/little_stone_golem/")
    {
        Some("stonehearth/data/rigs/entities/monster/goblins/goblin/animations/combat_1h_idle.json")
    } else if qb_path.contains("/ogres/ogre/") || qb_path.contains("/ogres/tank_outfit/") {
        Some("stonehearth/data/rigs/entities/monster/ogre/animations/combat_1h_idle.json")
    } else if qb_path.contains("/orcs/orc/") || qb_path.contains("/orcs/warchief_outfit/")
        || qb_path.contains("/undead/skeleton/")
        || qb_path.contains("/undead/zombie/")
        || qb_path.contains("/undead/wight/")
        || qb_path.contains("/corrupt_hearthling/")
    {
        Some("stonehearth/data/rigs/entities/humans/animations/male/combat_1h_idle.json")
    } else if qb_path.contains("/wolf/") || qb_path.contains("/big_wolf/")
        || qb_path.contains("/goblin_wolf/")
        || qb_path.contains("/corrupt_wolf/")
        || qb_path.contains("/kobold_wolf/")
        || qb_path.contains("/wolf_skeleton/")
        || qb_path.contains("/cougar/")
        || qb_path.contains("/boar/")
        || qb_path.contains("/forest/jacko/")
    {
        Some("stonehearth/data/rigs/entities/critters/wolf/animations/idle_breathe.json")
    } else {
        None
    };
    let anim_combat_idle = combat_idle_path.and_then(|p| assets.load_animation("combat_idle", p).ok());
    let anim_combat_run = if rig_path == ACE_DRAGON_RIG {
        Some(assets.load_animation("combat_run", "stonehearth_ace/data/rigs/entities/monster/dragon/animations/combat_run.json").ok()?)
    } else { None };
    let mut parts = Vec::new();
    let base = body::append(device, assets, &rig, qb_path, &mut parts)?;
    let mut variants = Vec::new();
    if let Some(choices) = choices {
        for group in &choices.groups {
            let mut options = Vec::with_capacity(group.len());
            for path in group {
                options.push(body::append(device, assets, &rig, path, &mut parts)?);
            }
            variants.push(options);
        }
    }
    Some(RiggedCreature {
        rig,
        parts,
        base,
        variants,
        anim_idle,
        anim_combat_idle,
        pet_actions,
        anim_run,
        anim_combat_run,
        anim_attack,
        melee,
    })
}

use crate::i18n as lang;
use super::{AssetError, EnemyAttack, JobClip, MeleeAction, MeleeMotion, ModRegistry, ModVfs, Result, Value};
use crate::vanilla::jobs::action_id;

//攻击效果由物种决定，动作目录和效果目录可以来自不同骨架。
pub(super) struct AttackRig {
    pub table: String,
    pub reach: f32,
    pub radius: f32,
    pub sight: f32,
    pub infection_chance: f32,
    pub resistable: bool,
    pub species: Option<String>,
    pub siege_object: bool,
    pub(super) animations: String,
    pub(super) effects: String,
}

impl AttackRig {
    //按实际实体读取臂展、动作表及其继承的资源目录。
    pub(super) fn load(vfs: &ModVfs, registry: &ModRegistry, entity: &str, doc: &Value) -> Result<Self> {
        let invalid = |field: &str| AssetError::Definition(lang::trf("assets.vanilla.monster_entity_s_invalid", &[format_args!("{entity}"), format_args!("{field}")]));
        let info = &doc["components"]["render_info"];
        let path = registry.resolve_uri(info["animation_table"].as_str().ok_or_else(|| invalid("animation_table"))?, "")?;
        let table = registry.entity_json_path_in(vfs, &path).into_owned();
        let rig = registry.load_merged_json(vfs, &table)?;
        let root = |key: &str| registry.resolve_uri(rig[key].as_str().ok_or_else(|| invalid(key))?, "");
        let size = |field: &str, default: f32| {
            doc["entity_data"].get(field).map(|v| {
                v.as_f64().map(|n| n as f32).filter(|n| n.is_finite() && *n >= 0.0).ok_or_else(|| invalid(field))
            }).transpose().map(|v| v.unwrap_or(default))
        };
        let reach = size("stonehearth:entity_reach", 1.0)?;
        let radius = size("stonehearth:entity_radius", 0.5)?;
        let sight = crate::vanilla::jobs::BattleRules::sight(doc, entity)?;
        //从物种继承的命中效果取概率，骸骨狼只继承普通怪物的能力。
        let infection = &doc["entity_data"]["stonehearth:buffs"]["inflictable_debuffs"]["infection"];
        let infection_chance = if infection["uri"] == crate::vanilla::jobs::UNDEAD_INFECTION {
            infection.get("chance").map(|chance| chance.as_f64().filter(|n| (0.0..=1.0).contains(n))
                .map(|n| n as f32).ok_or_else(|| invalid("infection.chance"))).transpose()?.unwrap_or(1.0)
        } else { 0.0 };
        Ok(Self { table, reach, radius, sight, infection_chance, resistable: infection["resistable"] == true,
            species: doc["entity_data"]["stonehearth:species"]["id"].as_str().map(str::to_owned),
            siege_object: doc["entity_data"].get("stonehearth:siege_object").is_some(),
            animations: root("animation_root")?, effects: root("effects_root")? })
    }

    //部分野兽用呼吸动作表现硬直，只有没有受击效果的物种才按固定时长停顿。
    pub(super) fn hit_stun(&self, vfs: &ModVfs, registry: &ModRegistry) -> Result<Option<JobClip>> {
        let path = format!("{}/hit_stun.json", self.effects);
        if !vfs.contains_file(&registry.resolve_uri(&path, "")?) { return Ok(None); }
        let effect = registry.load_merged_json(vfs, &path)?;
        JobClip::from_animation_root(vfs, registry, &self.animations, &effect).map(Some)
    }

    //只给带音轨的动作分配声音编号，避免无声技能触发普通攻击音效。
    fn attack(&self, vfs: &ModVfs, registry: &ModRegistry, mut action: MeleeAction) -> Result<EnemyAttack> {
        let path = format!("{}/{}.json", self.effects, action.motion.effect());
        let effect = registry.load_merged_json(vfs, &path)?;
        let clip = JobClip::from_animation_root(vfs, registry, &self.animations, &effect)?;
        if action.contact > clip.end {
            if action.motion.is_species_effect() {
                action.contact = clip.end;
            } else {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.frame_contact_exceeds_length_animation", &[format_args!("{path}")])));
            }
        }
        let voiced = effect["tracks"].as_object().is_some_and(|tracks| {
            tracks.values().any(|track| track["type"] == "sound_effect")
        });
        let sound = voiced.then(|| (action_id(&path), path));
        Ok(EnemyAttack { action, clip: Some(clip), sound })
    }
}

impl EnemyAttack {
    //人形职业沿用共用动作表，特殊物种逐招查询自己的效果。
    pub(super) fn read(vfs: &ModVfs, registry: &ModRegistry, rig: Option<&AttackRig>, item: &Value) -> Result<Vec<Self>> {
        let special = [MeleeMotion::Stomp, MeleeMotion::Cast, MeleeMotion::Slam, MeleeMotion::Thrust,
            MeleeMotion::Bite, MeleeMotion::Claws, MeleeMotion::Twist, MeleeMotion::PowerStrike,
            MeleeMotion::Explosion, MeleeMotion::ChromaticBreath, MeleeMotion::FireBreath,
            MeleeMotion::IceBreath, MeleeMotion::NatureBreath, MeleeMotion::EmoteCute, MeleeMotion::SpeciesBite];
        MeleeAction::read_with(item, &special)?.into_iter().map(|action| {
            match rig {
                Some(rig) => rig.attack(vfs, registry, action),
                None => Ok(Self { action, clip: None, sound: None }),
            }
        }).collect()
    }
}

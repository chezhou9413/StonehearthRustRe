use crate::i18n as lang;
use std::{collections::BTreeMap, num::NonZeroU32};
use serde::{Deserialize, Serialize};
use crate::{components::Kind, defs::ResourceCatalog, error::{AssetError, Result}, manifest::ModRegistry,
    native::automation::Number, vanilla::VanillaData, vfs::ModVfs};

//战斗定义只声明内容。伤害、自动选敌、持续时间和存档由模拟端处理。
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)] statuses: Vec<Status>,
    #[serde(default)] skills: Vec<Skill>,
    #[serde(default)] tastes: Vec<Taste>,
    #[serde(default)] training: BTreeMap<String, Training>,
}

//职业的持续战斗加成与支援职业，间隔使用游戏分钟。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Training {
    pub recovery: (u8, std::num::NonZeroU16, u8),
    pub body: (u8, u8),
    pub support: (String, u8, u8),
    pub fervor: Fervor,
}

//交战期间累积，离开战斗时整组移除。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fervor {
    pub level: u8,
    pub minutes: std::num::NonZeroU16,
    pub limit: u8,
    pub muscle: f32,
    pub speed: f32,
    pub courage: f32,
    pub willpower: f32,
    pub menace: f32,
    pub damage: f32,
    pub pierce: f32,
}

//每条饮食喜好绑定一组食物、一个特质和用餐后的想法，可附带身体状态。
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Taste {
    trait_uri: String,
    thought: String,
    status: Option<String>,
    foods: Vec<String>,
}

//食物标识和想法只在读包时解析。
#[derive(Clone, Debug, Serialize)]
pub struct Preference {
    pub trait_uri: String,
    pub thought: crate::vanilla::ThoughtId,
    pub status: Option<usize>,
    pub preference: i8,
}

//每层的加减幅度以百分数表示，脉冲生命变化为有符号的实际点数。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Status {
    pub id: String,
    pub label: String,
    pub ticks: NonZeroU32,
    #[serde(default)] pub max_stacks: Option<NonZeroU32>,
    #[serde(default)] pub dealt_pct: i32,
    #[serde(default)] pub taken_pct: i32,
    #[serde(default)] pub resident: crate::needs::Modifiers,
    #[serde(default)] pub silence: bool,
    pub restraint: Option<Restraint>,
    pub enemy_rates: Option<[u8; 2]>,
    #[serde(default)] pub pulse: Option<Pulse>,
    #[serde(default)] pub foods: Vec<String>,
    #[serde(default)] pub excludes: Vec<String>,
    #[serde(skip)] pub excluded: Vec<usize>,
    #[serde(default)] pub duration_stat: Option<String>,
    #[serde(default)] pub remove_stacks_on_expire: Option<NonZeroU32>,
    #[serde(default)] pub evolve: Option<Transition>,
    #[serde(default)] pub on_expire: Option<Transition>,
    #[serde(default)] pub clears: Vec<String>,
    #[serde(skip)] pub cleared: Vec<usize>,
    #[serde(default)] pub combine: BTreeMap<String, String>,
    #[serde(skip)] pub combined: Vec<(usize, usize)>,
    #[serde(default)] pub block_conditions: Vec<String>,
    #[serde(default)] pub block_categories: Vec<String>,
    #[serde(skip)] pub blocked: Vec<usize>,
}

//束缚时间根据敌方生命上限的立方根缩短，模型跟随实际受困目标。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Restraint {
    pub health_factor: f32,
    pub jitter_minutes: u8,
    pub model: String,
}

//叠满时升级，或自然到期后转入另一段状态。主动移除不会触发到期效果。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transition {
    pub status: String,
    pub chance: f32,
    #[serde(skip)] pub slot: usize,
}

//定时修改生命和困意，百分比按本次结算时的上限换算。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pulse {
    pub interval: NonZeroU32,
    #[serde(default)] pub hp: i32,
    #[serde(default)] pub hp_pct: i16,
    #[serde(default)] pub current_hp_pct: i16,
    #[serde(default)] pub weaken_pct: u8,
    #[serde(default)] pub sleepiness: i16,
    #[serde(default)] pub sleepiness_pct: i16,
    #[serde(default)] pub immediate: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target { Enemy, Ally, Caster }

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Aim { #[default] Current, Nearest, Weakest }

#[derive(Default, Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visual { #[default] Cast, Fire, Slow, Heal, Cleave, Impact, Aim }

//自动施放按当前职业建立索引，动态优先级从已校验的居民组件读取。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tactic {
    pub priority: NonZeroU32,
    #[serde(default)] pub priority_from: Option<Number>,
    #[serde(default)] pub aim: Aim,
    #[serde(default)] pub caster_hp_at_most: Option<u8>,
    #[serde(default)] pub target_hp_at_most: Option<u8>,
    #[serde(default)] pub avoid_refresh: bool,
}

//战兽共用现有动物骨架，召唤时按声明的候选种类抽取。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Beast { Poyo, Rabbit, Squirrel, Fox, Raccoon, Beetle, Ant, Doodles, Whelp }

//模型覆盖用于同种的不同外观，战斗参数由所属技能决定。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Summon {
    #[serde(default)] pub species: Vec<Beast>,
    #[serde(default)] pub pets: Vec<String>,
    #[serde(skip_deserializing)] pub pet_ids: Vec<crate::defs::ResourceId>,
    pub spawn_range: Option<[u8; 2]>,
    pub caster_muscle: Option<[f32; 2]>,
    #[serde(default)] pub effects: Vec<String>,
    pub count: u8,
    pub spirit_per_member: Option<std::num::NonZeroU8>,
    pub duration_ticks: NonZeroU32,
    pub interval_ticks: NonZeroU32,
    pub damage: f32,
    pub speed: f32,
    pub reach: f32,
    #[serde(default)] pub model: Option<String>,
    #[serde(default)] pub scale: Option<f32>,
}

//技能的发射位置使用角色局部坐标，悬停和分批间隔按模拟步计算。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillShot {
    pub entity: String,
    pub speed: f32,
    pub start: [f32; 3],
    pub height: f32,
    pub impact: Option<String>,
    #[serde(default)] pub hover_ticks: u16,
    #[serde(default)] pub gap_ticks: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Skill {
    pub id: String,
    pub label: String,
    pub job: String,
    pub target: Target,
    #[serde(default)] pub min_level: u8,
    #[serde(default)] pub races: Vec<String>,
    #[serde(skip)] pub race_ids: Vec<crate::vanilla::races::CitizenRace>,
    pub partner: Option<(String, u8)>,
    pub range: f32,
    pub cooldown_ticks: NonZeroU32,
    pub recovery_ticks: NonZeroU32,
    #[serde(default)] pub radius: f32,
    #[serde(default)] pub damage: f32,
    #[serde(default)] pub attack_scale: f32,
    #[serde(default)] pub muscle_bonus: bool,
    pub target_limit: Option<std::num::NonZeroU8>,
    pub spread: Option<Spread>,
    pub projectile: Option<SkillShot>,
    #[serde(default)] pub pierce: f32,
    #[serde(default)] pub heal: f32,
    #[serde(default)] pub apply: Vec<String>,
    #[serde(default)] pub remove: Vec<String>,
    #[serde(default)] pub visual: Visual,
    #[serde(default)] pub ai: Option<Tactic>,
    #[serde(default)] pub summon: Option<Summon>,
    #[serde(skip)] pub applied: Vec<usize>,
    #[serde(skip)] pub removed: Vec<usize>,
}

//范围压制优先选择仍有威胁的敌人，灵弹按精神值分别抽取落点。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Spread { Mind, Spirit }

//定义顺序对应存档中的槽位，运行时不重复解析状态和职业标识。
#[derive(Default, Debug, Clone)]
pub struct Catalog {
    pub skills: Vec<Skill>,
    pub training: BTreeMap<String, Training>,
    pub statuses: Vec<Status>,
    pub skill_ids: BTreeMap<String, usize>,
    pub status_ids: BTreeMap<String, usize>,
    pub meal_statuses: BTreeMap<crate::defs::ResourceId, Vec<usize>>,
    pub timed_statuses: BTreeMap<String, Vec<usize>>,
    pub tastes: Vec<Preference>,
    pub by_food: BTreeMap<crate::defs::ResourceId, Vec<usize>>,
    pub wards: BTreeMap<usize, Vec<usize>>,
    pub infection_wards: Vec<usize>,
    pub tactics: BTreeMap<String, Vec<usize>>,
}

//本包定义使用完整名称，跨包引用必须带上对方的命名空间。
fn check_id(id: &str, ns: &str, label: &str) -> Result<()> {
    if !id.split_once(':').is_some_and(|(owner, name)| owner == ns && !name.trim().is_empty()
        && name.trim() == name && !name.contains([':', '/'])) || label.trim().is_empty() {
        return Err(AssetError::Definition(lang::trf("assets.abilities.definition_combat_need_valid_package", &[format_args!("{ns}"), format_args!("{id}")])));
    }
    Ok(())
}

impl Catalog {
    //先登记所有包的定义，再解析互相引用的技能与状态。
    pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry, r: &ResourceCatalog, vanilla: &VanillaData) -> Result<Self> {
        let mut out = Self::default();
        let mut tastes = Vec::new();
        for package in registry.summaries() {
            let Some(path) = &package.combat_defs else { continue };
            let file: File = registry.definition(vfs, path)?;
            tastes.extend(file.tastes);
            for (job, training) in file.training {
                let valid = |key: &str, level: u8| vanilla.jobs.by_kingdom.iter()
                    .any(|book| book.get(key).is_some_and(|d| (1..=d.max_level).contains(&level)));
                if !valid(&job, training.recovery.0) || !valid(&job, training.body.0) || !valid(&job, training.fervor.level)
                    || !valid(&training.support.0, training.support.1) || training.fervor.limit == 0
                    || out.training.insert(job.clone(), training).is_some() {
                    return Err(AssetError::Definition(lang::trf("assets.abilities.job_repetition_combat_expertise_failure", &[format_args!("{job}")])));
                }
            }
            for status in file.statuses {
                check_id(&status.id, &package.namespace, &status.label)?;
                if let Some(trap) = &status.restraint && (!trap.health_factor.is_finite() || trap.health_factor <= 0.0
                    || !vfs.contains_file(&trap.model)) {
                    return Err(AssetError::Definition(lang::trf("assets.abilities.status_non_validation_time_factor", &[format_args!("{}", status.id)])));
                }
                if status.pulse.as_ref().is_some_and(|p| {
                    p.weaken_pct > 100 || (p.hp == 0 && p.hp_pct == 0 && p.current_hp_pct == 0 && p.sleepiness == 0 && p.sleepiness_pct == 0)
                        || (!p.immediate && p.interval > status.ticks)
                }) {
                    return Err(AssetError::Definition(lang::trf("assets.abilities.status_pulse_must_non_zero", &[format_args!("{}", status.id)])));
                }
                if out.status_ids.insert(status.id.clone(), out.statuses.len()).is_some() {
                    return Err(AssetError::Definition(lang::trf("assets.abilities.repeat_status", &[format_args!("{}", status.id)])));
                }
                out.statuses.push(status);
            }
            for skill in file.skills {
                check_id(&skill.id, &package.namespace, &skill.label)?;
                if out.skill_ids.insert(skill.id.clone(), out.skills.len()).is_some() {
                    return Err(AssetError::Definition(lang::trf("assets.abilities.duplicate_skills", &[format_args!("{}", skill.id)])));
                }
                out.skills.push(skill);
            }
        }
        for pref in tastes {
            let invalid = || AssetError::Definition(lang::trf("assets.abilities.eat_well_character_idea_food", &[format_args!("{}", pref.trait_uri)]));
            let thoughts = &vanilla.traits_thoughts;
            if thoughts.get_trait(&pref.trait_uri).is_none() || pref.foods.is_empty() { return Err(invalid()); }
            let thought = thoughts.find_thought(&pref.thought).ok_or_else(invalid)?;
            let status = pref.status.as_ref().map(|k| out.status_ids.get(k).copied().ok_or_else(invalid)).transpose()?;
            for food in &pref.foods {
                let id = r.find(food).ok_or_else(|| AssetError::Definition(lang::trf("assets.abilities.eat_well_items_unregistered", &[format_args!("{}", pref.trait_uri), format_args!("{food}")])))?;
                out.by_food.entry(id).or_default().push(out.tastes.len());
            }
            out.tastes.push(Preference { trait_uri: pref.trait_uri, thought, status,
                preference: thoughts.get_thought(thought).happiness_delta.signum() as i8 });
        }
        for (slot, status) in out.statuses.iter_mut().enumerate() {
            if !status.block_conditions.is_empty() || !status.block_categories.is_empty() {
                use crate::vanilla::medicine::{DIAGNOSES, UNDEAD};
                let invalid = || AssetError::Definition(lang::trf("assets.abilities.status_irresistence_classification_ineffective", &[format_args!("{}", status.id)]));
                let care = vanilla.constants.sleep.health.special.as_ref().ok_or_else(invalid)?;
                if status.block_conditions.iter().any(|key| care.condition(key).is_none())
                    || status.block_categories.iter().any(|key| !DIAGNOSES.contains(&key.as_str())) { return Err(invalid()); }
                for (id, condition) in care.conditions.iter().enumerate() {
                    if status.block_conditions.contains(&condition.uri)
                        || status.block_categories.iter().any(|k| k == DIAGNOSES[condition.category]) {
                        status.blocked.push(id);
                        out.wards.entry(id).or_default().push(slot);
                        if condition.category == UNDEAD { out.infection_wards.push(slot); }
                    }
                }
            }
            for (partner, target) in &status.combine {
                let invalid = || AssetError::Definition(lang::trf("assets.abilities.status_invalid_combination_object_product", &[format_args!("{}", status.id)]));
                let other = out.status_ids.get(partner).copied().filter(|&v| v != slot).ok_or_else(invalid)?;
                let next = out.status_ids.get(target).copied().filter(|&v| v != slot && v != other).ok_or_else(invalid)?;
                status.combined.push((other, next));
            }
            let limit = status.max_stacks.map_or(1, NonZeroU32::get);
            if status.evolve.is_some() && limit < 2 || status.remove_stacks_on_expire.is_some_and(|n| n.get() >= limit) {
                return Err(AssetError::Definition(lang::trf("assets.abilities.status_invalid_number_superstitions_retreats", &[format_args!("{}", status.id)])));
            }
            for next in status.evolve.iter_mut().chain(&mut status.on_expire) {
                next.slot = out.status_ids.get(&next.status).copied()
                    .filter(|&id| id != slot && (0.0..=1.0).contains(&next.chance))
                    .ok_or_else(|| AssetError::Definition(lang::trf("assets.abilities.status_follow_up_status_probability", &[format_args!("{}", status.id), format_args!("{}", next.status)])))?;
            }
            for other in &status.clears {
                let id = out.status_ids.get(other).filter(|&&id| id != slot && !status.excludes.contains(other))
                    .ok_or_else(|| AssetError::Definition(lang::trf("assets.abilities.status_replacement_target_invalid", &[format_args!("{}", status.id), format_args!("{other}")])))?;
                status.cleared.push(*id);
            }
            if let Some(key) = &status.duration_stat {
                if key.is_empty() || key.trim() != key || key.contains('/') {
                    return Err(AssetError::Definition(lang::trf("assets.abilities.status_statistical_name_duration_invalid", &[format_args!("{}", status.id)])));
                }
                out.timed_statuses.entry(format!("buffs_duration/{key}")).or_default().push(slot);
            }
            for food in &status.foods {
                let id = r.find(food).filter(|id| r.get(*id).meta.food.is_some()).ok_or_else(||
                    AssetError::Definition(lang::trf("assets.abilities.status_quote_non_existent_food", &[format_args!("{}", status.id), format_args!("{food}")])))?;
                let grants = out.meal_statuses.entry(id).or_default();
                if !grants.contains(&slot) { grants.push(slot); }
            }
            for other in &status.excludes {
                let id = out.status_ids.get(other).filter(|&&id| id != slot).ok_or_else(||
                    AssetError::Definition(lang::trf("assets.abilities.status_state_extrusion_invalid", &[format_args!("{}", status.id), format_args!("{other}")])))?;
                status.excluded.push(*id);
            }
        }
        for (slot, s) in out.skills.iter_mut().enumerate() {
            for id in &s.races {
                s.race_ids.push(vanilla.races.resolve(id).ok_or_else(|| AssetError::Definition(
                    lang::trf("assets.race.invalid", &[format_args!("combat_defs"), format_args!("{}", s.id), format_args!("{id}")])) )?);
            }
            let error = |why: &str| AssetError::Definition(lang::trf("assets.abilities.skills", &[format_args!("{}", s.id), format_args!("{why}")]));
            if !vanilla.jobs.by_kingdom.iter().any(|jobs| jobs.contains_key(&s.job)) {
                return Err(error(&lang::trf("assets.abilities.quote_unknown_occupation", &[format_args!("{}", s.job)])));
            }
            if let Some((job, level)) = &s.partner && !vanilla.jobs.by_kingdom.iter()
                .any(|jobs| jobs.get(job).is_some_and(|j| *level > 0 && *level <= j.max_level)) {
                return Err(error(lang::tr("assets.abilities.ineffectiveness_work_association_required_grade")));
            }
            if [s.range, s.radius, s.damage, s.attack_scale, s.heal].iter().any(|v| !v.is_finite() || *v < 0.0)
                || !(0.0..=1.0).contains(&s.pierce) || s.target != Target::Caster && s.range == 0.0 {
                return Err(error(lang::tr("assets.abilities.distances_injuries_treatments_must_effective")));
            }
            if s.spread.is_some() && (s.target != Target::Enemy || s.radius <= 0.0) {
                return Err(error(lang::tr("assets.abilities.dispersion_requires_enemy_positive_radiuss")));
            }
            if let Some(p) = &s.projectile {
                if s.target != Target::Enemy || s.summon.is_some() || matches!(s.spread, Some(Spread::Mind))
                    || s.spread.is_none() && s.radius > 0.0 || p.speed <= 0.0 || !p.speed.is_finite()
                    || !p.height.is_finite() || p.start.iter().any(|v| !v.is_finite()) {
                    return Err(error(lang::tr("assets.abilities.flying_material_requires_single_enemy")));
                }
                if let Some(effect) = &p.impact { registry.load_merged_json(vfs, effect)?; }
                let entity = registry.load_merged_json(vfs, &p.entity)?;
                if !entity["components"]["stonehearth:projectile"].is_object() {
                    return Err(error(lang::tr("assets.abilities.lack_projectile_components_designated_flight")));
                }
            }
            if let Some(pack) = &mut s.summon {
                for effect in &pack.effects { registry.load_merged_json(vfs, effect)?; }
                for uri in &pack.pets {
                    let id = r.find(uri).filter(|id| r.get(*id).meta.pet.is_some())
                        .ok_or_else(|| error(&lang::trf("assets.abilities.caller_lack_pet_models_species", &[format_args!("{uri}")])))?;
                    pack.pet_ids.push(id);
                }
                if let Some([near, far]) = pack.spawn_range && (near > far || far > 32) {
                    return Err(error(lang::tr("assets.abilities.call_out_range_invalid")));
                }
                if let Some([scale, add]) = pack.caster_muscle && (!scale.is_finite() || scale <= 0.0 || !add.is_finite()) {
                    return Err(error(lang::tr("assets.abilities.power_multiplier_value_added_caller")));
                }
                if !(1..=12).contains(&pack.count) || pack.species.is_empty() && pack.pet_ids.is_empty()
                    || pack.duration_ticks > s.cooldown_ticks
                    || !pack.damage.is_finite() || pack.damage < 0.0 || pack.damage == 0.0 && pack.caster_muscle.is_none()
                    || [pack.speed, pack.reach].into_iter().chain(pack.scale).any(|n| !n.is_finite() || n <= 0.0) {
                    return Err(error(lang::tr("assets.abilities.call_species_animals_positive_properties")));
                }
                if let Some(path) = &mut pack.model {
                    *path = registry.resolve_uri(path, "")?;
                    if !path.ends_with(".qb") || !vfs.contains_file(path) { return Err(error(lang::tr("assets.abilities.call_model_does_exist"))); }
                }
            }
            let offensive = s.damage > 0.0 || s.attack_scale > 0.0 || s.summon.is_some();
            if (s.target == Target::Enemy && s.heal > 0.0) || (s.target != Target::Enemy && offensive)
                || !offensive && s.heal == 0.0 && s.apply.is_empty() && s.remove.is_empty() {
                return Err(error(lang::tr("assets.abilities.effect_empty_conflict_target_group")));
            }
            let ns = s.id.split_once(':').unwrap().0;
            let resolve = |names: &[String]| -> Result<Vec<usize>> {
                let mut slots = Vec::new();
                for name in names {
                    let key = if name.contains(':') { name.clone() } else { format!("{ns}:{name}") };
                    let index = *out.status_ids.get(&key).ok_or_else(|| error(&lang::trf("assets.abilities.status_found", &[format_args!("{key}")])))?;
                    if slots.contains(&index) { return Err(error(&lang::trf("assets.abilities.repeat_quote_status", &[format_args!("{key}")]))); }
                    slots.push(index);
                }
                Ok(slots)
            };
            s.applied = resolve(&s.apply)?;
            s.removed = resolve(&s.remove)?;
            if let Some(ai) = &mut s.ai {
                if ai.caster_hp_at_most.into_iter().chain(ai.target_hp_at_most).any(|n| n > 100) {
                    return Err(error(lang::tr("assets.abilities.percentage_life_cannot_exceeded")));
                }
                if let Some(n) = &mut ai.priority_from {
                    if !n.component.contains(':') { n.component = format!("{ns}:{}", n.component); }
                    let d = r.components.get(&n.component).ok_or_else(|| error(&lang::trf("assets.abilities.component_found", &[format_args!("{}", n.component)])))?;
                    if d.entity != Kind::Citizen || !d.subject.is_empty() && d.subject != s.job {
                        return Err(error(lang::tr("assets.abilities.priority_component_does_match_occupation")));
                    }
                    n.default = *d.defaults.numbers.get(&n.field).ok_or_else(|| error(&lang::trf("assets.abilities.missing_value_fields", &[format_args!("{}", n.field)])))?;
                    n.automatic = d.automatic;
                }
                out.tactics.entry(s.job.clone()).or_default().push(slot);
            }
        }
        Ok(out)
    }
}

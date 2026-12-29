use crate::i18n as lang;
use serde::Serialize;
use serde_json::Value;

use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;
use super::jobs::{DefenseAction, JobClip, JobPanic, MeleeAction, MeleeMotion};

mod healing;
mod ranged;
mod rig;
use rig::AttackRig;
use super::items::GearRecovery;
pub use healing::EnemyHealing;
pub use ranged::{EnemyRanged, EnemyShot, ShotMotion};

//装备定义中的槽位与骨架命名不同。没有手持模型的法术和动物动作不产生挂件。
#[derive(Debug, Clone, Serialize)]
struct Attachment {
    model: String,
    bone: &'static str,
}

impl Attachment {
    //相对模型引用在合并前已按各自的定义文件展开，继承的模型仍沿用父目录。
    fn read(vfs: &ModVfs, registry: &ModRegistry, doc: &Value) -> Result<Option<Self>> {
        let parts = &doc["components"];
        let gear = &parts["stonehearth:equipment_piece"];
        if gear["render_type"] != "attach_to_bone" { return Ok(None); }
        let bone = match gear["slot"].as_str() {
            Some("mainhand") => "mainHand",
            Some("offhand") => "offHand",
            Some("leftArm") => "leftArm",
            _ => return Ok(None),
        };
        let Some(uri) = parts["model_variants"]["default"]["models"][0].as_str() else { return Ok(None) };
        let model = registry.resolve_uri(uri, "")?;
        if !vfs.contains_file(&model) { return Err(AssetError::NotFound(model)); }
        Ok(Some(Self { model, bone }))
    }
}

//怪物与居民使用同一套动作数值，非人形骨架按效果选择实际的剪辑。
#[derive(Debug, Clone, Serialize)]
pub struct EnemyAttack {
    pub action: MeleeAction,
    pub clip: Option<JobClip>,
    pub sound: Option<(u64, String)>,
}

//近战距离包含攻击者臂展与目标半径，伤害还需在出手时叠加模板肌力。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct EnemyMelee {
    pub range: f32,
    pub damage: f32,
}

impl EnemyMelee {
    //没有指定臂展时按一格计算，居民默认半径为半格。
    fn read(key: &str, rig: Option<&AttackRig>, item: &Value, uri: &str) -> Result<Option<Self>> {
        let weapon = &item["entity_data"]["stonehearth:combat:weapon_data"];
        let Some(reach) = weapon.get("reach") else { return Ok(None) };
        let number = |v: &Value| v.as_f64().map(|n| n as f32).filter(|n| n.is_finite() && *n >= 0.0)
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.monster_s_lack_effective_attack", &[format_args!("{key}"), format_args!("{uri}")])));
        let body = rig.map_or(1.0, |r| r.reach);
        Ok(Some(Self { range: body + number(reach)? + 0.5, damage: number(&weapon["base_damage"])? }))
    }
}

//同一类怪物可能随机分配不同的主手，攻击和防御必须来自同一件装备。
#[derive(Debug, Clone, Default, Serialize)]
pub struct EnemyWeapon {
    model: Option<Attachment>,
    ranged: Option<EnemyRanged>,
    melee: Option<EnemyMelee>,
    healing: Option<Box<EnemyHealing>>,
    recovery: Option<GearRecovery>,
    pub attacks: Vec<EnemyAttack>,
    pub defenses: Vec<DefenseAction>,
}

//直接从怪物模板的装备引用编译，服务器与单机使用相同数据。
#[derive(Debug, Clone, Default, Serialize)]
pub struct EnemyMoves {
    pub conditions: super::medicine::Strikes,
    pub rig_table: Option<String>,
    pub hit_stun: Option<JobClip>,
    pub radius: f32,
    pub sight: Option<f32>,
    pub infection_chance: f32,
    pub infection_resistable: bool,
    pub species: Option<String>,
    pub siege_object: bool,
    weapons: Vec<EnemyWeapon>,
    shields: Vec<Attachment>,
    armor_choices: Vec<Vec<f32>>,
    skills: Vec<EnemyAttack>,
    pub can_siege: bool,
    pub can_kite: bool,
    pub is_combat: bool,
    pub panic: Option<JobPanic>,
    defenses: Vec<DefenseAction>,
}

impl EnemyMoves {
    //主手按个体选取，职业和附加装备的动作对同模板的所有主手生效。
    pub(super) fn read(vfs: &ModVfs, registry: &ModRegistry, template: &str, doc: &Value, entity: Option<(&str, &Value)>) -> Result<Self> {
        let rig = entity.map(|(uri, base)| AttackRig::load(vfs, registry, uri, base)).transpose()?;
        let equipment = &doc["equipment"];
        let mut out = Self::default();
        //职业和装备都可以授予动作，解析后只保留模拟所需的数据。
        let abilities = doc["job"].as_str().map(|uri| {
            let job = registry.load_merged_json(vfs, uri)?;
            out.is_combat = job["roles"].as_array().is_some_and(|roles| roles.iter().any(|role| role == "combat"));
            job["abilities"].as_str().map(|path| registry.load_merged_json(vfs, path)).transpose()
        }).transpose()?.flatten();
        if let Some(job) = &abilities {
            out.panic = JobPanic::read(job)?;
            out.defenses.extend(DefenseAction::read(job)?);
            out.skills.extend(EnemyAttack::read(vfs, registry, rig.as_ref(), job)?);
            out.can_siege = job["entity_data"]["stonehearth:combat:can_target"]["siege"] == true;
            out.can_kite = super::jobs::BattleRules::can_kite(job);
        }
        let spells = abilities.as_ref().and_then(|job| job["entity_data"].get("stonehearth:combat:healing_spells"));
        for key in ["weapon", "shield", "abilities", "equipment", "invisible_weapon", "armor", "outfit"] {
            let entry = &equipment[key];
            let items = entry.as_array().map_or_else(|| std::slice::from_ref(entry), |v| v.as_slice());
            let mut armor = Vec::new();
            for uri in items.iter().filter_map(Value::as_str) {
                let item = registry.load_merged_json(vfs, uri)?;
                //每个装备槽只取一件，保留没有护甲的候选，确保与主手和盾牌的序号一致。
                let stats = &item["entity_data"]["stonehearth:combat:armor_data"];
                let reduction = stats.get("base_damage_reduction").map(|v| {
                    v.as_f64().map(|n| n as f32).filter(|n| n.is_finite())
                        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.base_armor_s_working", &[format_args!("{uri}")])))
                }).transpose()?.unwrap_or(0.0);
                armor.push(reduction);
                if matches!(key, "armor" | "outfit") { continue; }
                let defenses = DefenseAction::read(&item)?;
                let attacks = EnemyAttack::read(vfs, registry, rig.as_ref(), &item)?;
                if key != "weapon" {
                    if key == "shield" && let Some(shield) = Attachment::read(vfs, registry, &item)? {
                        out.shields.push(shield);
                    }
                    out.can_siege |= item["entity_data"]["stonehearth:combat:can_target"]["siege"] == true;
                    out.defenses.extend(defenses);
                    out.skills.extend(attacks);
                    continue;
                }
                let model = Attachment::read(vfs, registry, &item)?;
                let ranged = EnemyRanged::read(vfs, registry, rig.as_ref(), &item, uri)?;
                let melee = EnemyMelee::read(template, rig.as_ref(), &item, uri)?;
                let piece = &item["components"]["stonehearth:equipment_piece"];
                let (_, recovery) = super::items::equipment_bonuses(vfs, registry, piece)?;
                let healing = spells.map(|list| EnemyHealing::read(vfs, registry, list, &item, doc))
                    .transpose()?.map(Box::new);
                out.weapons.push(EnemyWeapon { attacks, defenses, model, ranged, melee, healing, recovery });
            }
            if armor.iter().any(|&v| v != 0.0) { out.armor_choices.push(armor); }
        }
        out.radius = rig.as_ref().map_or(0.5, |r| r.radius);
        out.sight = rig.as_ref().map(|r| r.sight);
        out.infection_chance = rig.as_ref().map_or(0.0, |r| r.infection_chance);
        out.infection_resistable = rig.as_ref().is_some_and(|r| r.resistable);
        out.species = rig.as_ref().and_then(|r| r.species.clone());
        out.siege_object = rig.as_ref().is_some_and(|r| r.siege_object);
        if let Some(rig) = &rig { out.hit_stun = rig.hit_stun(vfs, registry)?; }
        out.rig_table = rig.map(|r| r.table);
        Ok(out)
    }

    //实体编号在存档和联机快照间稳定，同一怪物在攻击与防御时保持相同装备。
    fn weapon(&self, id: u32) -> Option<&EnemyWeapon> {
        if self.weapons.is_empty() { return None; }
        Some(&self.weapons[id as usize % self.weapons.len()])
    }

    //显示与动作都从同一个主手选项取值，盾牌跟随左臂。
    pub fn attachments(&self, id: u32) -> impl Iterator<Item = (&str, &'static str)> {
        let main = self.weapon(id).and_then(|w| w.model.as_ref());
        let shield = (!self.shields.is_empty()).then(|| &self.shields[id as usize % self.shields.len()]);
        main.into_iter().chain(shield).map(|a| (a.model.as_str(), a.bone))
    }

    //出场时确定装备防护，战斗中直接读取单位已经结算的护甲。
    pub(super) fn gear_armor(&self, id: u32) -> f32 {
        self.armor_choices.iter().map(|slot| slot[id as usize % slot.len()]).sum()
    }

    //射程、出手动作和飞行参数随主手一起选定。
    pub fn ranged(&self, id: u32) -> Option<&EnemyRanged> {
        self.weapon(id)?.ranged.as_ref()
    }

    //施法动作属于职业，射程和治疗量取自实际持有的主手。
    pub fn healing(&self, id: u32) -> Option<&EnemyHealing> {
        self.weapon(id)?.healing.as_deref()
    }

    //模型缓存按模板收集可能用到的全部远程剪辑。
    pub fn shots(&self) -> impl Iterator<Item = &EnemyShot> {
        self.weapons.iter().filter_map(|w| w.ranged.as_ref()).flat_map(|w| &w.actions)
    }

    //敌军法术和弓弩可以声明仅用于战斗的投射物，不需要登记成库存物品。
    pub fn projectiles(&self) -> impl Iterator<Item = (super::jobs::ProjectileKind, &str)> {
        self.weapons.iter().filter_map(|w| {
            let ranged = w.ranged.as_ref()?;
            Some((ranged.flight.kind, ranged.projectile.as_deref()?))
        })
    }

    //同一模板里的不同主手可以有各自的臂展和基础伤害。
    pub fn melee(&self, id: u32) -> Option<EnemyMelee> {
        self.weapon(id)?.melee
    }

    //腐化再生等装备效果随同一件主手一起确定。
    pub fn recovery(&self, id: u32) -> Option<GearRecovery> {
        self.weapon(id)?.recovery
    }

    //客户端按效果路径去重，静音动作没有声音编号。
    pub fn sounds(&self) -> impl Iterator<Item = &(u64, String)> {
        self.skills.iter().chain(self.weapons.iter().flat_map(|w| &w.attacks))
            .filter_map(|attack| attack.sound.as_ref())
    }

    //模型加载时使用效果中指定的剪辑，和模拟使用完全相同的时长。
    pub fn clips(&self) -> impl Iterator<Item = (MeleeMotion, &JobClip)> {
        self.skills.iter().chain(self.weapons.iter().flat_map(|w| &w.attacks))
            .filter_map(|attack| Some((attack.action.motion, attack.clip.as_ref()?)))
    }

    //同一招式可以由多件装备提供，冷却按动作名称共享。
    pub fn attacks(&self, id: u32) -> impl Iterator<Item = &EnemyAttack> + Clone {
        self.skills.iter().chain(self.weapon(id).into_iter().flat_map(|w| &w.attacks))
    }

    //主手招架与盾牌、职业动作分别计时。
    pub fn defenses(&self, id: u32) -> impl Iterator<Item = &DefenseAction> + Clone {
        self.defenses.iter().chain(self.weapon(id).into_iter().flat_map(|w| &w.defenses))
    }
}

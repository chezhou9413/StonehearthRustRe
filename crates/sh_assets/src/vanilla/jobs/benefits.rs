use crate::i18n as lang;
use std::sync::Arc;

use serde_json::Value;

use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;
use super::{BattleBenefits, ClericBenefits, JobPerkDef, parse_perk};

//当前职业到达指定等级后的累计效果。名额和概率取最近一次授予的数值。
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct JobBenefits {
    pub cleric: ClericBenefits,
    pub battle: BattleBenefits,
    pub speed: f32,
    pub diligence: f32,
    pub willpower: f32,
    pub social_loss: f32,
    pub patients: u16,
    pub magic_medic: Option<crate::vanilla::medicine::Magic>,
    pub golems: u16,
    pub turrets: u16,
    pub traps: u16,
    pub fish_traps: u16,
    pub tame_chance: f32,
    pub harvest_bonus: bool,
    pub extra_loot: bool,
    pub enhanced: bool,
    pub survivalist: bool,
    pub extra_harvest: bool,
    pub quick_search: bool,
    pub healing_bonus: bool,
    pub healing_multiplier: Option<f32>,
    pub planter_tend: f32,
    pub harvest_extra: f32,
    pub fertilize: bool,
    pub improved_care: bool,
}

impl JobBenefits {
    //未获得专长时，社交消耗保持原速。
    pub const NONE: Self = Self {
        cleric: ClericBenefits::NONE, battle: BattleBenefits::NONE, magic_medic: None,
        speed: 0.0, diligence: 0.0, willpower: 0.0, social_loss: 1.0, patients: 0, golems: 0,
        turrets: 0, traps: 0, fish_traps: 0, tame_chance: 0.0,
        harvest_bonus: false, extra_loot: false, enhanced: false, survivalist: false,
        extra_harvest: false, quick_search: false, healing_bonus: false,
        healing_multiplier: None, planter_tend: 1.0, harvest_extra: 0.0, fertilize: false, improved_care: false,
    };

    //在内容包合并后一次性展开职业各级能力，空等级继承上一级。
    pub(super) fn compile(vfs: &ModVfs, registry: &ModRegistry, job: &str, doc: &Value, base_path: &str,
        max: u8, base: BattleBenefits) -> Result<(Arc<[Self]>, Vec<JobPerkDef>)>
    {
        let mut earned = Self { battle: base, ..Self::NONE };
        if let Some(initial) = doc.get("initial_num_siege_weapons") {
            earned.placement_slots(job, initial)?;
        }
        //牧师转职即有接诊名额，后续等级只在授予新名额时覆盖。
        if let Some(initial) = doc.get("initial_num_attended_hearthlings") {
            earned.patients = initial.as_u64().and_then(|n| u16::try_from(n).ok()).ok_or_else(||
                AssetError::Definition(lang::trf("assets.vanilla.integer_num_attended_healthlings_must", &[format_args!("{job}")])))?;
        }
        //战斗专长由职业角色决定，扩展职业也能通过等级表获得攻防和射程加成。
        let cleric = job.ends_with(":cleric");
        let combat = cleric || doc["roles"].as_array().is_some_and(|roles| roles.iter().any(|role| role == "combat"));
        let levels = &doc["level_data"];
        let mut table = Vec::with_capacity(max as usize + 1);
        let mut entries = Vec::new();
        let mut active: Vec<(usize, &str, Value)> = Vec::new();
        for level in 0..=max {
            let mut changed = false;
            if let Some(perks) = levels[level.to_string()]["perks"].as_array() {
                for perk in perks {
                    earned.apply_perk(job, perk)?;
                    let grant = if combat && matches!(perk["type"].as_str(), Some("apply_buff" | "apply_chained_buff")) {
                        Some(buff_field(perk, "buff_name")?)
                    } else { None };
                    let buff = match grant {
                        Some(uri) => registry.load_merged_json(vfs, uri)?,
                        None => Value::Null,
                    };
                    let icon = [&perk["icon"], &buff["icon"]].into_iter().find_map(|value| {
                        registry.resolve_uri(value.as_str()?, base_path).ok().filter(|path| vfs.contains_file(path))
                    });
                    let index = entries.len();
                    entries.push(parse_perk(level, perk, &buff, icon));
                    if let Some(uri) = grant {
                        let last = if perk["type"] == "apply_chained_buff" {
                            Some(buff_field(perk, "last_buff")?)
                        } else { None };
                        //可随老兵保留且离职时不移除的训练只带走属性，不带走技能和光环。
                        if buff["reembarkable"] == true && perk["demote_fn"].is_null() && buff["modifiers"].is_object() {
                            let mut retained = BattleBenefits::NONE;
                            retained.apply_stats(&buff, uri)?;
                            entries[index].retained = Some(retained);
                        }
                        //同名天赋可能授予不同效果。按增益标识和独占类别替换，缺失的前级不会倒扣数值。
                        let same_group = |old: &Value| buff["unique_in_category"] == true
                            && buff["category"].is_string() && old["category"] == buff["category"];
                        if active.iter().any(|(_, _, old)| same_group(old) && old["rank"].as_i64() > buff["rank"].as_i64()) {
                            entries[index].replaced_at = Some(level);
                        } else {
                            active.retain(|(i, name, old)| {
                                let replace = *name == uri || Some(*name) == last || same_group(old);
                                if replace { entries[*i].replaced_at = Some(level); }
                                !replace
                            });
                            active.push((index, uri, buff));
                            changed = true;
                        }
                    }
                    if perk["type"] == "apply_buff" && matches!(job.rsplit(':').next(),
                        Some("farmer" | "shepherd" | "trapper" | "herbalist" | "engineer"))
                    {
                        let uri = perk["buff_name"].as_str().ok_or_else(||
                            AssetError::Definition(lang::trf("assets.vanilla.s_grade_attribute_gift_missing", &[format_args!("{job}"), format_args!("{level}")])))?;
                        earned.add_buff(registry, vfs, uri)?;
                    }
                }
            }
            if changed {
                earned.battle = base;
                earned.cleric = ClericBenefits::NONE;
                for (index, name, buff) in &active {
                    let chained = entries[*index].kind == "apply_chained_buff";
                    if cleric {
                        earned.cleric.apply(registry, vfs, name, buff, chained, &mut earned.battle)?;
                    } else {
                        earned.battle.apply(registry, vfs, name, buff, chained)?;
                    }
                }
            }
            table.push(earned);
        }
        Ok((table.into(), entries))
    }

    //同一职业的新档位替换旧名额，未提供的类别不贡献名额。
    fn placement_slots(&mut self, job: &str, data: &Value) -> Result<()> {
        let slots = data.as_object().ok_or_else(||
            AssetError::Definition(lang::trf("assets.vanilla.place_town_must_target", &[format_args!("{job}")])))?;
        let count = |tag: &str| -> Result<u16> {
            let Some(n) = slots.get(tag) else { return Ok(0) };
            n.as_u64().and_then(|v| u16::try_from(v).ok()).ok_or_else(||
                AssetError::Definition(lang::trf("assets.vanilla.s_places_must_zero_integers", &[format_args!("{job}"), format_args!("{tag}")])))
        };
        self.turrets = count("turret")?;
        self.traps = count("trap")?;
        self.fish_traps = count("fish_trap")?;
        Ok(())
    }

    //按天赋类型读取数值，按稳定标识识别由模拟端执行的专长。
    fn apply_perk(&mut self, job: &str, perk: &Value) -> Result<()> {
        let positive = |key: &str| perk[key].as_f64().map(|n| n as f32)
            .filter(|n| n.is_finite() && *n > 0.0)
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.s_should_read_positive", &[format_args!("{job}"), format_args!("{key}")])));
        match perk["type"].as_str() {
            Some("set_medic_capabilities") => {
                self.magic_medic = Some(crate::vanilla::medicine::Magic::read(&perk["medic_capabilities"])?);
            }
            Some("increase_healing_item_effect") if perk.get("healing_item_effect_multiplier").is_some() => {
                self.healing_multiplier = Some(positive("healing_item_effect_multiplier")?);
            }
            Some("increase_planter_tend_amount") => self.planter_tend = positive("planter_tend_amount")?,
            Some("set_lookup_values") if perk["lookup_values"].get("harvest_increase_amount").is_some() => {
                self.harvest_extra = perk["lookup_values"]["harvest_increase_amount"].as_f64()
                    .filter(|v| (0.0..=1.0).contains(v)).ok_or_else(||
                        AssetError::Definition(lang::trf("assets.vanilla.harvest_increment_must_between", &[format_args!("{job}")])))? as f32;
            }
            Some("increase_max_placeable_siege" | "increase_max_placeable_traps") => {
                self.placement_slots(job, &perk["max_num_siege_weapons"])?;
            }
            Some("increase_max_golems") => {
                self.golems = perk["max_num_golems"].as_u64()
                    .and_then(|n| u16::try_from(n).ok()).ok_or_else(||
                        AssetError::Definition(lang::trf("assets.vanilla.max_num_golems_must_integers", &[format_args!("{job}")])))?;
            }
            Some("increase_attended_hearthlings") => {
                self.patients = perk["max_num_attended_hearthlings"].as_u64()
                    .and_then(|n| u16::try_from(n).ok()).ok_or_else(||
                        AssetError::Definition(lang::trf("assets.vanilla.max_num_attended_healthlings_must", &[format_args!("{job}")])))?;
            }
            Some("set_tame_beast_percentage") => {
                let value = perk["tame_beast_percentage"].as_f64().filter(|n| (0.0..=100.0).contains(n))
                    .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.tame_beast_percentage_must_between", &[format_args!("{job}")])))?;
                self.tame_chance = (value / 100.0) as f32;
            }
            _ => {}
        }
        match perk["id"].as_str() {
            Some("farmer_fertilizer") => self.fertilize = true,
            Some("farmer_harvest_increase") => self.harvest_bonus = true,
            Some("trapper_efficient_rendering") => self.extra_loot = true,
            Some("trapper_critter_enhancement") => self.enhanced = true,
            Some("trapper_master_survivalist") => self.survivalist = true,
            Some("shepherd_extra_bonuses") => self.extra_harvest = true,
            Some("improved_buffs") => self.improved_care = true,
            Some("shepherd_improved_find_rate") => self.quick_search = true,
            Some("increase_healing_item_effect_50_percent") => self.healing_bonus = true,
            _ => {}
        }
        Ok(())
    }

    //速度、勤勉和意志在基础属性上相加，独处效果按比例减少社交消耗。
    fn add_buff(&mut self, registry: &ModRegistry, vfs: &ModVfs, uri: &str) -> Result<()> {
        let doc = registry.load_merged_json(vfs, uri)?;
        let modifiers = &doc["modifiers"];
        for (stat, total) in [("speed", &mut self.speed), ("diligence", &mut self.diligence),
                              ("willpower", &mut self.willpower)] {
            if let Some(delta) = parse_modifier(modifiers, uri, stat, "add")? {
                *total += delta;
            }
        }
        if let Some(factor) = parse_modifier(modifiers, uri, "social_loss_amount", "multiply")? {
            self.social_loss *= factor;
        }
        Ok(())
    }
}

//战斗专长必须能定位本级效果和明确声明要替换的前级。
fn buff_field<'a>(perk: &'a Value, key: &str) -> Result<&'a str> {
    perk[key].as_str().ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.s_combat_gift_missing",
        &[format_args!("{}", perk["id"]), format_args!("{key}")])))
}

//读取并校验增益定义里的单个数值修正
pub(in crate::vanilla) fn parse_modifier(
    modifiers: &Value,
    uri: &str,
    stat: &str,
    op: &str,
) -> Result<Option<f32>> {
    let Some(raw) = modifiers.get(stat).and_then(|entry| entry.get(op)) else {
        return Ok(None);
    };
    let Some(value) = raw
        .as_f64()
        .map(|number| number as f32)
        .filter(|number| number.is_finite() && (op != "multiply" || *number >= 0.0))
    else {
        return Err(AssetError::Definition(lang::trf("assets.vanilla.definition_gains_fields_numeric", &[format_args!("{uri}"), format_args!("{stat}"), format_args!("{op}")])));
    };
    Ok(Some(value))
}

use super::{Inspector, Selected};
use sh_assets::{defs::ResourceDef, modifiers::affix::{Entry, Kind}};
use sh_sim::{PlacedFurniture, affix::Stats, mod_components::Object, storage::ItemQuality};
use std::borrow::Cow;

//预览只读品质曲线，只有实物才有已确定的词条。
struct Item<'a> {
    def: &'a ResourceDef,
    grade: ItemQuality,
    object: Option<Object>,
}

impl<'a> Inspector<'a> {
    //场景设施使用当前型号，箱中和穿戴中的实物使用自身编号。
    fn selected_item(&self) -> Option<Item<'a>> {
        let r = &self.world.resources;
        let (def, grade, object) = match self.selection? {
            Selected::Item(d) => (d, ItemQuality::Normal, None),
            Selected::Preview(d, q) => (d, q, None),
            Selected::Object(o) => (r.get(o.kind), o.quality, Some(o)),
            Selected::Station(f) => (r.get(r.find(&f.uri)?), f.quality, None),
            _ => return None,
        };
        Some(Item { def, grade, object })
    }

    //数值统一按字段后缀换算，剩余时间按当前游戏时钟读取。
    pub(super) fn item_field(&self, key: &str, n: i64) -> Option<i64> {
        let w = self.world;
        let r = &w.resources;
        let Item { def, grade, object } = self.selected_item()?;
        let id = def.id;
        let m = &def.meta;
        let q = grade as usize - 1;
        let factors = r.modifiers.for_item(id);
        let pool = r.modifiers.affixes.get(id);
        let roll = || Some(pool?.roll(object?.id, q));
        let eq = || m.equipment.as_ref();
        let food = || m.food.as_ref();
        let drink = || m.drink.as_ref();
        let tower = || m.siege_gizmo.as_deref();
        let bench = || m.furniture.as_ref()?.workshop.as_ref();
        let x10 = |v: f32| (v * 10.0).round() as i64;
        let pct = |v: f32| (v * 100.0).round() as i64;
        let stats = || object.map_or_else(Stats::default, |o| Stats::for_item(r, id, grade, o.id));
        let worn = || {
            let o = object.filter(|o| o.location == "gear")?;
            w.citizens.by_id(o.holder)?.gear.slots.iter().flatten()
                .find(|g| g.component_id.is_some_and(|v| v.get() == o.id))
        };
        Some(match key {
            "quality" => grade as i64,
            "variable_quality" => m.variable_quality.into(),
            "quality_worth" => grade.net_worth(r, m.net_worth_gold).into(),
            "appeal_x10" => x10(grade.appeal(r, m.appeal)),
            "stack_limit" => m.max_stacks.into(),
            "recipes" => w.workshop_producers(self.owner, id).count() as i64,
            "producer_job" => w.workshop_producers(self.owner, id).nth(n.try_into().ok()?)?.job.index() as i64,
            "roles" => eq()?.roles.len() as i64,
            "types" => eq()?.equipment_types.len() as i64,
            "min_level" => eq()?.required_job_level.into(),
            "ilevel_x10" => x10(eq()?.ilevel),
            "base_damage_x10" => x10(eq()?.base_damage),
            "base_armor_x10" => x10(eq()?.base_armor),
            "atk_x10" => x10(if let Some(g) = worn() { g.atk } else { eq()?.base_damage * stats().factor(Kind::Attack) }),
            "def_x10" => x10(if let Some(g) = worn() { g.def } else {
                let s = stats();
                eq()?.base_armor * (s.factor(Kind::Defense) + s.value(Kind::ShieldDefense) * 0.01)
            }),
            "range_x10" => x10(worn().map_or(eq()?.range, |g| g.range)),
            "ranged" => eq()?.projectile.is_some().into(),
            "servings" => food()?.servings.into(),
            "portions" => object?.food.portions.into(),
            "expires_minutes" => {
                let end = object?.food.expires_at;
                if end == 0 { return None; }
                (end.saturating_sub(w.tick_count).saturating_mul(60) / sh_sim::calendar::TICKS_PER_HOUR) as i64
            }
            "shelf_min_hours" | "shelf_max_hours" => {
                let rate = w.decay_per_hour();
                if rate <= 0.0 { return None; }
                let base = m.decay.as_ref()?.initial[usize::from(key == "shelf_max_hours")];
                (base as f32 / rate * factors.food_shelf_life[q]).ceil().max(1.0) as i64
            }
            "food_buff_pct" => pct(factors.food_buff_duration[q]),
            "satiety_x10" => x10(food()?.satisfaction * factors.food_satiety[q]),
            "chair_satiety_x10" => x10(food()?.chair_satisfaction * factors.food_satiety[q]),
            "food_buffs" => food()?.applied_buffs.len() as i64,
            "drink_servings" => drink()?.servings.into(),
            "drink_x10" => x10(drink()?.satisfaction),
            "drink_buffs" => drink()?.applied_buffs.len() as i64,
            "tonic_buffs" => m.tonic_buffs.len() as i64,
            "tonic_heal_x10" => x10(m.tonic_heal?),
            "heal_x10" | "revive_x10" => x10(m.consumable_heal.as_ref()?.effect(grade as u8, key == "revive_x10", 1.0)),
            "installable" => m.furniture.is_some().into(),
            "capacity" => m.storage.as_ref()?.capacity as i64,
            "decay_rate_pct" => pct(m.storage.as_ref()?.decay_rate),
            "time_modifier_pct" => pct(bench()?.crafting_time_modifier),
            "gizmo_ammo" => PlacedFurniture::quality_ammo(tower()?.max_uses, factors.gizmo_ammo[q]).into(),
            "gizmo_range_x10" => x10(tower()?.range * factors.gizmo_range[q]),
            "gizmo_damage_x10" => x10(tower()?.damage * factors.gizmo_damage[q]),
            "volley" => tower()?.volley.as_ref().map_or(1, |v| v.count).into(),
            "ammo_per_round" => tower()?.ammo_per_round.into(),
            "pierce_targets" => tower()?.projectile.as_ref()?.pierce_targets.into(),
            "affix_min" | "affix_max" => pool?.counts[q][usize::from(key == "affix_max")].into(),
            "affix_seed" => object?.id.into(),
            "affix_count" => roll().map_or(0, |v| v.len()) as i64,
            k if k.starts_with("affix_kind_") => roll()?.get(suffix(k, "affix_kind_")?)?.0.kind as i64,
            k if k.starts_with("affix_value_") => roll()?.get(suffix(k, "affix_value_")?)?.1.into(),
            _ => {
                let s = stats();
                let value = match key {
                    "defense_pct" => s.value(Kind::Defense) + s.value(Kind::ShieldDefense),
                    _ => s.value(match key {
                        "attack_pct" => Kind::Attack, "speed_pct" => Kind::Speed,
                        "lifesteal_pct" => Kind::Lifesteal, "crit_chance_pct" => Kind::CritChance,
                        "crit_damage_pct" => Kind::CritDamage, "thorns" => Kind::Thorns,
                        "shield_def_pct" => Kind::ShieldDefense, "hp_pct" => Kind::MaxHp,
                        "shield_bash_chance" => Kind::ShieldBash, "courage_pct" => Kind::Courage,
                        "willpower_pct" => Kind::Willpower, "mind_bonus" => Kind::Mind,
                        "body_bonus" => Kind::Body, "spirit_bonus" => Kind::Spirit,
                        _ => return None,
                    }),
                };
                value.round() as i64
            }
        })
    }

    //列表索引从零开始，词条沿用改版从一开始的编号。
    pub(super) fn item_text(&self, key: &str) -> Option<Cow<'_, str>> {
        let Item { def, grade, object } = self.selected_item()?;
        let m = &def.meta;
        Some(Cow::Borrowed(match key {
            "model" => &def.qb_path, "category" => &m.raw_category, "rarity" => &m.rarity,
            "slot" | "affix_slot" => &m.equipment.as_ref()?.slot,
            "workshop_job" => &m.furniture.as_ref()?.workshop.as_ref()?.job_alias,
            k if k.starts_with("producer/") => &self.world.workshop_producers(self.owner, def.id).nth(k[9..].parse().ok()?)?.id,
            k if k.starts_with("role/") => m.equipment.as_ref()?.roles.get(k[5..].parse::<usize>().ok()?)?,
            k if k.starts_with("type/") => m.equipment.as_ref()?.equipment_types.get(k[5..].parse::<usize>().ok()?)?,
            "affixes" | "affix" => {
                let pool = self.world.resources.modifiers.affixes.get(def.id)?;
                let roll = pool.roll(object?.id, grade as usize - 1);
                return Some(Cow::Owned(roll.iter().map(describe).collect::<Vec<_>>().join("，")));
            }
            k if k.starts_with("affix_") => {
                let pool = self.world.resources.modifiers.affixes.get(def.id)?;
                let roll = pool.roll(object?.id, grade as usize - 1);
                return Some(Cow::Owned(describe(roll.get(suffix(k, "affix_")?)?)));
            }
            _ => {
                let (kind, index) = key.split_once('/')?;
                let buffs = match kind {
                    "food_buff" | "food_desc" => &m.food.as_ref()?.applied_buffs,
                    "drink_buff" | "drink_desc" => &m.drink.as_ref()?.applied_buffs,
                    "tonic_buff" | "tonic_desc" => &m.tonic_buffs,
                    _ => return None,
                };
                let b = buffs.get(index.parse::<usize>().ok()?)?;
                if kind.ends_with("_desc") { &b.description } else { &b.name }
            }
        }))
    }
}

//词条序号必须为正。
fn suffix(key: &str, prefix: &str) -> Option<usize> {
    key.strip_prefix(prefix)?.parse::<usize>().ok()?.checked_sub(1)
}

//三围按点数显示，其余按百分点显示。
fn describe(&(entry, value): &(&Entry, i16)) -> String {
    let unit = if matches!(entry.kind, Kind::Mind | Kind::Body | Kind::Spirit) { "" } else { "%" };
    format!("{}{value:+}{unit}", entry.label)
}

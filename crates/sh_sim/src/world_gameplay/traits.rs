use sh_assets::i18n as lang;
use sh_assets::vanilla::traits_thoughts::TraitsAndThoughtsCatalog as Catalog;

use crate::ecology::WeatherKind;
use crate::entity::Citizen;
use crate::survival::add_vanilla_thought;
use crate::world::GameWorld;

const LOVES_JOB: &str = "stonehearth:thoughts:traits:loves_their_job";
const FRUITFUL: &str = "stonehearth:thoughts:traits:fruitful_labors";
const IDLE: &str = "stonehearth:thoughts:traits:idle_hands";
const EMPATHY: &str = "stonehearth:thoughts:traits:empathetic:";

impl Citizen {
    //普通伴宠与定义指定的伴宠共用同一份认主关系。
    pub fn has_companion_trait(&self) -> bool {
        self.trait_effects.companion.is_some() || self.has_trait_uri(crate::TraitId::AnimalCompanion.uri())
    }

    //按标识同时清理内置和扩展特性，结束依赖该性格维持的想法。
    pub(crate) fn remove_trait(&mut self, uri: &str) {
        self.traits.retain(|t| t.uri() != uri);
        self.extra_traits.retain(|t| t != uri);
        match uri {
            "stonehearth:traits:heart_of_a_crafter" => self.thoughts.retain(|t| !matches!(t.key.as_str(), IDLE | FRUITFUL)),
            "stonehearth:traits:empathetic" => self.thoughts.retain(|t| !t.key.starts_with(EMPATHY)),
            "stonehearth:traits:loner" => self.thoughts.retain(|t| !matches!(t.key.as_str(),
                "stonehearth:thoughts:traits:alone_with_thoughts" | "stonehearth:thoughts:traits:annoyed_with_others")),
            "stonehearth:traits:gregarious" => self.thoughts.retain(|t| !matches!(t.key.as_str(),
                "stonehearth:thoughts:traits:enjoys_company" | "stonehearth:thoughts:traits:lonely")),
            _ => {}
        }
    }

    //重新载入定义或居民返回城镇时，按现有特质重算，无需重新抽取属性。
    pub(crate) fn refresh_trait_effects(&mut self, resources: &sh_assets::defs::ResourceCatalog) {
        self.trait_effects = crate::entity::TraitEffects::collect(resources, &self.traits, &self.extra_traits);
        refresh_vocation(self, resources.vanilla.as_ref().map(|data| &data.traits_thoughts));
    }
}

//热爱本职的想法持续到转职，匠心由最近一次制作的时间决定。
pub(crate) fn refresh_vocation(c: &mut Citizen, catalog: Option<&Catalog>) {
    if c.has_passion_for_current_job() {
        if !c.thoughts.iter().any(|t| t.key == LOVES_JOB) {
            add_vanilla_thought(c, catalog, LOVES_JOB, lang::tr("sim.world_gameplay.love_career"), 8, f32::MAX);
        }
    } else {
        c.thoughts.retain(|t| t.key != LOVES_JOB);
    }
    if c.has_trait_uri("stonehearth:traits:heart_of_a_crafter")
        && !c.thoughts.iter().any(|t| matches!(t.key.as_str(), IDLE | FRUITFUL))
    {
        add_vanilla_thought(c, catalog, IDLE, lang::tr("sim.world_gameplay.s_long_time_since_i"), -4, f32::MAX);
    }
}

//匠心归实际制作者，工匠代收时不再触发。
pub(crate) fn crafted(world: &mut GameWorld, i: usize) {
    let c = &mut world.citizens[i];
    if c.has_trait_uri("stonehearth:traits:heart_of_a_crafter") {
        let catalog = world.resources.vanilla.as_ref().map(|v| &v.traits_thoughts);
        c.thoughts.retain(|t| t.key != IDLE);
        add_vanilla_thought(c, catalog, FRUITFUL, lang::tr("sim.world_gameplay.i_made_something_myself"), 4, 24.0);
    }
}

//最后一件成品离开台面时，由收取它的工匠按自己的喜好评价周围环境。
pub(crate) fn crafting_appeal(world: &mut GameWorld, i: usize) {
    let pos = world.citizens[i].pos;
    let mut prefs = std::mem::take(&mut world.citizens[i].preferences);
    let appeal = crate::survival::sample_appeal(world, world.citizens[i].owner, pos, Some(&mut prefs), None);
    let catalog = world.resources.vanilla.as_ref().map(|v| &v.traits_thoughts);
    let c = &mut world.citizens[i];
    c.preferences = prefs;
    let level = world.resources.mood_rules().appeal.level(appeal);
    add_vanilla_thought(c, catalog, &level.thought_crafting, lang::tr("sim.world_gameplay.working_environment"), 0, f32::MAX);
}

//采集、播种、收获和摆放植物共用可叠加的想法。
pub(crate) fn plant_contact(world: &mut GameWorld, i: usize) {
    let c = &mut world.citizens[i];
    if c.has_trait_uri("stonehearth:traits:green_thumb") {
        let catalog = world.resources.vanilla.as_ref().map(|v| &v.traits_thoughts);
        add_vanilla_thought(c, catalog, "stonehearth:thoughts:traits:plant_lover", lang::tr("sim.world_gameplay.likes_take_care_plants"), 1, 8.0);
    }
}

//英勇无畏的居民参与战斗便会自豪，和职业能否升级无关。
pub(crate) fn protected(c: &mut Citizen, catalog: Option<&Catalog>) {
    if c.has_trait_uri("stonehearth:traits:courageous") {
        add_vanilla_thought(c, catalog, "stonehearth:thoughts:traits:protected_the_town", lang::tr("sim.world_gameplay.i_ve_defending_town"), 4, 12.0);
    }
}

//共情比较的是本城居民心情分档的中位数。
pub(super) fn empathy(citizens: &mut ironvoxel::ecs::Dense<Citizen>, resources: &sh_assets::defs::ResourceCatalog, catalog: Option<&Catalog>) {
    if !citizens.iter().any(|c| c.has_trait_uri("stonehearth:traits:empathetic")) { return; }
    let mut towns = std::collections::BTreeMap::<u8, Vec<u8>>::new();
    for c in citizens.iter() {
        towns.entry(c.owner).or_default().push(c.mood_band(resources) as u8 + 1);
    }
    for scores in towns.values_mut() { scores.sort_unstable(); }
    for c in citizens.iter_mut().filter(|c| c.has_trait_uri("stonehearth:traits:empathetic")) {
        let scores = &towns[&c.owner];
        let median = (scores[(scores.len() - 1) / 2] + scores[scores.len() / 2]) as f32 / 2.0;
        let score = (c.mood_band(resources) as u8 + 1) as f32;
        let (key, label, delta) = if score < median {
            ("stonehearth:thoughts:traits:empathetic:everyone_happier", lang::tr("sim.world_gameplay.everybody_s_happier_than_me"), 3)
        } else {
            ("stonehearth:thoughts:traits:empathetic:everyone_worse_off", lang::tr("sim.world_gameplay.people_worse_than_me"), -3)
        };
        let predicted = (c.mood_at(c.morale_target + delta as f32, resources) as u8 + 1) as f32;
        c.thoughts.retain(|t| !t.key.starts_with(EMPATHY));
        if score != median && predicted != median {
            add_vanilla_thought(c, catalog, key, label, delta, f32::MAX);
        }
    }
}

//按居民编号错开更新时间，感受逐步接近最近一次采样。
pub(super) fn step_appeal(c: &mut Citizen, catalog: Option<&Catalog>, rules: &sh_assets::vanilla::appeal::AppealRules, hours: f32) {
    let p = &mut c.preferences;
    p.appeal_cooldown = (p.appeal_cooldown - hours).max(0.0);
    if !p.update_appeal(rules, c.id, c.last_appeal_score, hours) { return; }
    //只有亲眼见到喜欢的物品才冒出思绪，挚爱优先，冷却期间不打断交谈。
    if let Some(item) = p.admired && p.appeal_cooldown <= 0.0 && c.conversation.is_none() && c.bubble.is_none() {
        let loved = p.item_preference(item) == Some(crate::survival::Preference::Love);
        let kind = crate::survival::BubbleKind::Admire { item, loved };
        c.bubble = Some((kind, crate::calendar::SIM_SECONDS_PER_HOUR * rules.bubble_hours));
        p.appeal_cooldown = rules.cooldown_hours;
    }
    let key = &rules.level(p.effective_appeal).thought;
    if !c.thoughts.iter().any(|t| t.key == *key) {
        add_vanilla_thought(c, catalog, key, lang::tr("sim.world_gameplay.surroundings"), 0, f32::MAX);
    }
}

//天气切换时清掉上轮评价，按各天气原表中正负条目的权重抽取一次。
pub(super) fn weather_opinions(world: &mut GameWorld, changed: bool) {
    use WeatherKind::*;
    let weather = world.weather;
    let (positive, total) = match weather {
        Blizzard | Thunderstorm => (1, 5),
        Sandstorm => (1, 6),
        Sandy => (1, 4),
        Titanstorm => (1, 3),
        RainSunny | SnowSunny => (2, 3),
        Lucky => (1, 1),
        _ => (1, 2),
    };
    let data = world.resources.vanilla.clone();
    let catalog = data.as_ref().map(|v| &v.traits_thoughts);
    for i in 0..world.citizens.len() {
        let prior = |t: &crate::survival::ThoughtEntry| t.key.starts_with("stonehearth:thoughts:weather:")
            || matches!(t.key.as_str(), "stonehearth:thoughts:traits:pluviophile" | "stonehearth:thoughts:traits:storm_chaser");
        if !changed && world.citizens[i].thoughts.iter().any(prior) { continue; }
        let good = world.next_rand_u32() % total < positive;
        let topic = crate::survival::TalkSubject::Weather(weather);
        world.citizens[i].preferences.remember(topic, if good { 1 } else { -1 }, world.sim_time);
        let c = &mut world.citizens[i];
        c.thoughts.retain(|t| !prior(t));
        if matches!(weather, Rain | Thunderstorm) && c.has_trait_uri("stonehearth:traits:pluviophile") {
            add_vanilla_thought(c, catalog, "stonehearth:thoughts:traits:pluviophile", lang::tr("sim.world_gameplay.i_like_when_rains"), 9, 24.0);
        } else if matches!(weather, Blizzard | Thunderstorm | Sandstorm) && c.has_trait_uri("stonehearth:traits:storm_chaser") {
            add_vanilla_thought(c, catalog, "stonehearth:thoughts:traits:storm_chaser", lang::tr("sim.world_gameplay.chase_storm"), 9, 24.0);
        } else {
            let name = weather.i18n_key().trim_start_matches("weather.");
            let suffix = if weather == Lucky { "" } else if good { "_positive" } else { "_negative" };
            let key = format!("stonehearth:thoughts:weather:{name}{suffix}");
            add_vanilla_thought(c, catalog, &key, weather.label(), if good { 4 } else { -4 }, 24.0);
        }
    }
}

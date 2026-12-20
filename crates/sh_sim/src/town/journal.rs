use sh_assets::i18n as lang;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{CitizenRace, GameWorld, ResourceId};

//每个居民独立跟踪连续用餐、住宿评分与当天已经记过的事件。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JournalMemory {
    recorded: u32,
    skipped: u32,
    personality: Option<u8>,
    teacher: String,
    pub latest: Option<JournalDay>,
    safety: u8,
    nutrition: u8,
    shelter: u8,
    last_food: Option<ResourceId>,
    pub(crate) last_meal_tick: Option<u64>,
    streak: u8,
    ate: bool,
    had_midnight: bool,
}

impl JournalMemory {
    //各项得失按触发顺序结算，营养分限制在零至一百之间。
    fn adjust_nutrition(&mut self, change: i8) {
        self.nutrition = self.nutrition.saturating_add_signed(change).min(100);
    }
}

impl Default for JournalMemory {
    fn default() -> Self {
        Self {
            recorded: 0, skipped: 0, personality: None, teacher: String::new(), latest: None,
            safety: 50, nutrition: 50, shelter: 50, last_food: None, last_meal_tick: None, streak: 0,
            ate: false, had_midnight: false,
        }
    }
}

//事件用个人日志的活动分类，正文在客户端按语言读取。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum JournalEvent {
    Starving,
    Foodless,
    FirstMeal,
    Berries,
    RepeatedMeal,
    DifferentMeal,
    HeartyMeal,
    Bed,
    Ground,
    Panic,
    Wounded,
    Death,
    Peaceful,
    Embark,
    Chop,
    Gather,
    Carpenter,
    Dream,
}

impl JournalEvent {
    //评分负向的条目放在左页。
    pub fn complaint(self) -> bool {
        matches!(self, Self::Starving | Self::Foodless | Self::RepeatedMeal | Self::Ground
            | Self::Panic | Self::Wounded | Self::Death)
    }

    //事件名对应活动文件中的触发标识。
    fn trigger(self) -> &'static str {
        match self {
            Self::Starving => "starving",
            Self::Foodless => "foodless",
            Self::FirstMeal => "eat_once_daily",
            Self::Berries => "eating_berries",
            Self::RepeatedMeal => "flavor_fatigue",
            Self::DifferentMeal => "different_food",
            Self::HeartyMeal => "super_nutritious_food",
            Self::Bed => "sleep_in_bed",
            Self::Ground => "sleep_on_ground",
            Self::Panic => "generic_panic",
            Self::Wounded => "hurt_badly",
            Self::Death => "villager_death",
            Self::Peaceful => "peaceful_day",
            Self::Embark => "person_embarks",
            Self::Chop => "chop_tree",
            Self::Gather => "gathering_supplies",
            Self::Carpenter => "promote_carpenter",
            Self::Dream => "dreams",
        }
    }

    //观察者的当天记录和未抽中的活动分别计数。
    fn bit(self) -> u32 { 1 << self as u32 }
}

//全地图轮流分配个性，每种活动和个性分别用尽候选句再重新抽取。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct JournalDeck {
    personalities: Vec<u16>,
    lines: BTreeMap<String, Vec<u16>>,
}

//使用独立的随机数，避免改变天气和其他游戏事件的顺序。
fn draw(unused: &mut Vec<u16>, count: usize, seed: u32) -> usize {
    if unused.is_empty() { unused.extend(0..count as u16); }
    let mut x = seed.wrapping_mul(2246822519);
    x = (x ^ (x >> 16)).wrapping_mul(3266489917);
    unused.swap_remove(((x ^ (x >> 13)) as usize) % unused.len()) as usize
}

//保留落笔时的署名和选定的语言键，改名、外派或离世不会影响旧页。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JournalEntry {
    pub author: String,
    pub event: JournalEvent,
    pub detail: String,
    pub title: String,
    pub text: String,
    pub teacher: String,
}

impl JournalEntry {
    //人物面板和城镇日志共用语言键及落笔时的替换词。
    pub fn localized(&self) -> (String, String) {
        let title = sh_assets::i18n::resolve_text(&self.title);
        let body = sh_assets::i18n::resolve_text(&self.text)
            .replace("[str(entry.teacher)]", &self.teacher)
            .replace("[str(entry.recent_food)]", &self.detail)
            .replace("[str(entry.gather_target)]", &self.detail)
            .replace("[name(entry.dead_friend)]", &self.detail);
        (title, body)
    }
}

//城镇按日保存书页，居民面板只取最近一次写日记的日期。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JournalDay {
    pub day: u32,
    pub date: String,
    pub entries: Vec<JournalEntry>,
}

impl GameWorld {
    //居民加入时确认神龛加成、职业热情、日记个性和王国导师。
    pub(crate) fn init_personality(&mut self, c: &mut crate::Citizen) {
        if c.race == CitizenRace::Construct { return; }
        c.sync_shrine(self.shrine_blessing(c.owner), &self.resources, self.job_benefits(c).battle.stamina);
        self.introduce_crafter(c);
        let Some(data) = self.resources.vanilla.as_ref() else { return; };
        crate::world_gameplay::traits::refresh_vocation(c, Some(&data.traits_thoughts));
        let catalog = &data.journal;
        if catalog.personalities.is_empty() { return; }
        let kingdom = self.player_kingdom(c.owner) as usize;
        let seed = self.world_seed ^ c.id.wrapping_mul(2654435761);
        c.journal.personality = Some(draw(&mut self.journal_deck.personalities, catalog.personalities.len(), seed) as u8);
        c.journal.teacher = catalog.teachers.get(&data.ecology.kingdoms[kingdom].kingdom_uri).cloned().unwrap_or_default();
    }

    //只有随建城队伍落地的居民会记录启程。
    pub(crate) fn journal_embark(&mut self, first: usize) {
        for i in first..self.citizens.len() {
            self.journal_note(i, JournalEvent::Embark, "");
        }
    }

    //先结算生活评分。未通过记录概率的活动在当天不再抽取。
    pub(crate) fn journal_note(&mut self, i: usize, event: JournalEvent, detail: &str) {
        use JournalEvent::*;
        let c = &mut self.citizens[i];
        let owner = c.owner;
        if c.race == CitizenRace::Construct { return; }
        let memory = &mut c.journal;
        if matches!(event, Starving | Panic | Wounded) && memory.recorded & event.bit() != 0 { return; }
        memory.recorded |= event.bit();
        match event {
            Starving => memory.adjust_nutrition(self.resources.meal_rules().nutrition.malnourishment_penalty),
            Foodless => memory.adjust_nutrition(self.resources.meal_rules().nutrition.no_food_today),
            Panic | Wounded => memory.safety = memory.safety.saturating_sub(10),
            Death => memory.safety = memory.safety.saturating_sub(20),
            Peaceful => memory.safety = (memory.safety + 5).min(100),
            _ => {}
        }
        let Some(data) = self.resources.vanilla.as_ref() else { return; };
        let catalog = &data.journal;
        let Some(activity) = catalog.activities.get(event.trigger()) else { return; };
        let Some(voice) = memory.personality else { return; };
        if memory.skipped & event.bit() != 0 { return; }
        let day = self.calendar.total_day();
        let seed = self.world_seed ^ c.id.wrapping_mul(2654435761) ^ day.rotate_left(10)
            ^ (self.tick_count as u32).rotate_left(17) ^ event.bit();
        let roll = seed.wrapping_mul(2246822519);
        if (roll ^ (roll >> 16)) % 100 >= u32::from(activity.chance) {
            memory.skipped |= event.bit();
            return;
        }
        let name = catalog.personalities[voice as usize].as_str();
        let weight = activity.generic_weights.get(name).copied().unwrap_or(0);
        let group = if let Some(specific) = activity.lines.get(name)
            && (weight == 0 || seed.rotate_left(9) % (specific.len() as u32 + weight) < specific.len() as u32) {
            name
        } else {
            "generic"
        };
        let Some(lines) = activity.lines.get(group) else { return; };
        let unused = self.journal_deck.lines.entry(format!("{}/{group}", event.trigger())).or_default();
        let pick = draw(unused, lines.len(), seed);
        let entry = JournalEntry {
            author: c.name.clone(), event, detail: detail.to_owned(),
            title: activity.title.clone(), text: lines[pick].clone(), teacher: memory.teacher.clone(),
        };
        let page = || JournalDay {
            day,
            date: lang::trf("sim.town.i_don_t_think_so", &[format_args!("{}", self.calendar.year),
                            format_args!("{}", self.season.label()),
                            format_args!("{}", self.calendar.day)]),
            entries: Vec::new(),
        };
        if memory.latest.as_ref().is_none_or(|p| p.day != day) { memory.latest = Some(page()); }
        let recent = &mut memory.latest.as_mut().unwrap().entries;
        if recent.len() == 3 { recent.remove(0); }
        if matches!(event, Embark | Chop | Gather | Carpenter) {
            recent.push(entry);
            return;
        }
        recent.push(entry.clone());
        let pages = &mut self.towns[owner as usize].journal;
        if pages.last().is_none_or(|p| p.day != day) {
            if pages.len() > 3 { pages.remove(0); }
            pages.push(page());
        }
        pages.last_mut().unwrap().entries.push(entry);
    }

    //吃完才变更用餐历史，打断取餐和搬餐不会产生好评。
    pub(crate) fn journal_meal(&mut self, i: usize, food: Option<ResourceId>, satisfaction: f32) {
        use JournalEvent::*;
        let m = &mut self.citizens[i].journal;
        let changed = m.last_food.is_some() && m.last_food != food;
        m.streak = if food.is_some() && food == m.last_food { m.streak.saturating_add(1) } else { 1 };
        m.last_food = food;
        m.last_meal_tick = Some(self.tick_count);
        let rules = &self.resources.meal_rules().nutrition;
        let first = if m.nutrition < rules.simple_eating_score_cap {
            if m.ate { None } else {
                m.adjust_nutrition(rules.eat_once_today);
                Some(if food == Some(self.resources.berry) { Berries } else { FirstMeal })
            }
        } else if m.streak >= rules.repeat_count {
            m.adjust_nutrition(rules.eat_same_foods);
            Some(RepeatedMeal)
        } else { None };
        let hearty = satisfaction >= rules.hearty_threshold;
        if changed { m.adjust_nutrition(rules.eat_different_foods); }
        if hearty { m.adjust_nutrition(rules.eat_nutritious_food); }
        m.ate = true;
        if first.is_none() && !changed && !hearty { return; }
        let dish = food.map_or(lang::tr("sim.town.camp_meals"), |id| self.resources.get(id).serving_name()).to_owned();
        for event in [first, changed.then_some(DifferentMeal), hearty.then_some(HeartyMeal)].into_iter().flatten() {
            self.journal_note(i, event, &dish);
        }
    }

    //床的舒适度和贡献上限分别取自床铺资源，露宿则损失十分。
    pub(crate) fn journal_sleep(&mut self, i: usize, bed: Option<(u8, u8)>) {
        let score = &mut self.citizens[i].journal.shelter;
        if let Some((worth, threshold)) = bed {
            if *score <= threshold {
                *score = (*score + worth).min(100);
                self.journal_note(i, JournalEvent::Bed, "");
            }
            if self.citizens[i].journal.shelter > self.resources.sleep_rules().dream_threshold {
                self.journal_note(i, JournalEvent::Dream, "");
            }
        } else {
            *score = score.saturating_add_signed(self.resources.sleep_rules().ground_score).min(100);
            self.journal_note(i, JournalEvent::Ground, "");
        }
    }

    //零点结算上一日。加入当天没有满一整天的居民不受断粮惩罚。
    pub(crate) fn close_journal_day(&mut self) {
        use JournalEvent::*;
        for i in 0..self.citizens.len() {
            if self.citizens[i].race == CitizenRace::Construct { continue; }
            let m = &mut self.citizens[i].journal;
            let foodless = !m.ate && m.had_midnight;
            let peaceful = m.recorded & (Panic.bit() | Wounded.bit() | Death.bit()) == 0;
            m.had_midnight = true;
            m.ate = false;
            if foodless { self.journal_note(i, Foodless, ""); }
            if peaceful { self.journal_note(i, Peaceful, ""); }
            self.citizens[i].journal.recorded = 0;
            self.citizens[i].journal.skipped = 0;
        }
    }
}

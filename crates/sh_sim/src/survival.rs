use sh_assets::i18n as lang;
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::traits_thoughts::TraitsAndThoughtsCatalog;

use crate::entity::Citizen;
use crate::world::GameWorld;
use sh_assets::defs::{ResourceCatalog, ResourceId};

mod preferences;
mod scenery;
mod subjects;
mod food;
mod meal_memory;
pub use meal_memory::{MealMemory, MealServing};
pub use food::FoodOutlook;
pub use subjects::TalkSubject;
pub use preferences::{ItemPreferences, Preference};


//居民的饥饿等级。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum HungerLevel {
    #[default]
    Sated = 1,
    Neutral = 2,
    Hungry = 3,
    Famished = 4,
    Starving = 5,
}

impl HungerLevel {
    //按居民的实际热量上限和饥饿界线划分状态。
    pub fn from_energy(energy: f32, maximum: f32, rules: &sh_assets::vanilla::meals::MealRules) -> Self {
        if energy >= maximum {
            Self::Sated
        } else if energy > rules.hungry {
            Self::Neutral
        } else if energy > rules.famished {
            Self::Hungry
        } else if energy > rules.starving {
            Self::Famished
        } else {
            Self::Starving
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Sated => lang::tr("sim.survival.full"),
            Self::Neutral => lang::tr("sim.survival.normal"),
            Self::Hungry => lang::tr("sim.survival.hungry"),
            Self::Famished => lang::tr("sim.survival.extreme_hunger"),
            Self::Starving => lang::tr("sim.survival.i_m_starving"),
        }
    }
}

//居民的心情档位影响工作和移动速度。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MoodBand {
    Depressed,
    Gloomy,
    #[default]
    Content,
    Cheerful,
    Ecstatic,
}

impl MoodBand {
    //达到临界值时进入更高一档。
    pub fn from_thresholds(h: f32, [a, b, c, d]: [f32; 4]) -> Self {
        if h >= d {
            Self::Ecstatic
        } else if h >= c {
            Self::Cheerful
        } else if h >= b {
            Self::Content
        } else if h >= a {
            Self::Gloomy
        } else {
            Self::Depressed
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Depressed => lang::tr("sim.survival.frustration"),
            Self::Gloomy => lang::tr("sim.survival.lower"),
            Self::Content => lang::tr("sim.survival.satisfied"),
            Self::Cheerful => lang::tr("sim.survival.have_nice_day"),
            Self::Ecstatic => lang::tr("sim.survival.i_m_glad_hear"),
        }
    }

    //工速与移动速度来自同一档心情的不同定义。
    pub fn work_speed_mult(self, resources: &ResourceCatalog) -> f32 {
        resources.mood_rules().work_rates[self as usize]
    }

    //移动倍率来自当前心情状态。
    pub fn move_speed_mult(self, resources: &ResourceCatalog) -> f32 {
        resources.mood_rules().move_rates[self as usize]
    }
}

//居民单条想法保存互斥分类、叠加层数、衰变链和当时的交谈对象。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThoughtEntry {
    pub key: String,
    pub label: String,
    pub mood_delta: i32,
    pub remaining_hours: f32,
    #[serde(default)]
    pub category: String,
    #[serde(default = "default_one")]
    pub stacks: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_thought: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_target: Option<String>,
    //只有用餐想法才保存菜品和每一层的剩余时间。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meal: Option<Box<MealMemory>>,
}

fn default_one() -> u8 {
    1
}

//日常接触和交谈会留下印象，超过一天后再次提起时态度可能改变。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(crate) struct SubjectMemory {
    pub subject: TalkSubject,
    pub sentiment: i8,
    pub emote: Option<u8>,
    pub last_time: f32,
}

//居民从互相问候到靠近、提起话题、接话、回应，最后各自道别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum ConversationStage {
    Greeting = 0,
    Move = 1,
    Subject = 2,
    Reaction = 3,
    Conclusion = 4,
    Bridge(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConversationOutcome {
    Agreement,
    Indifferent,
    Disagreement,
}

//气泡跟随本人的动作，允许上一句在对方已经接话时继续显示。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConversationCue {
    Subject(TalkSubject, i8),
    Question,
    Exclamation,
    Generic,
    Reaction(TalkSubject, i8),
}

//会话共用阶段与接话倒计时，各自保存剩余动作时长。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ConversationState {
    pub partner_id: u32,
    pub initiator: bool,
    pub speaking: bool,
    //当前居民的授课者，双方都能授课时各自指向对方。
    pub teacher: Option<u32>,
    pub subject: TalkSubject,
    pub sentiment: Option<i8>,
    pub remaining: f32,
    pub stage: ConversationStage,
    pub timer: f32,
    pub outcome: ConversationOutcome,
}

// 居民对话/想法世界空间气泡
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BubbleKind {
    Conversation(ConversationCue),
    ChatPositive,
    ChatNeutral,
    ChatNegative,
    PetHeart,
    PetChicken,
    PetPelt,
    PetSurprise,
    Hungry,
    Sleepy,
    Admire { item: ResourceId, loved: bool },
    Alert,
}

//闹钟在早上七点五十九分触发，报告保留十个游戏小时。
pub const DAILY_REPORT_HOURS: std::ops::Range<f32> = (7.0 + 59.0 / 60.0)..(17.0 + 59.0 / 60.0);

//保留发布时的城名、日期和两项分数，答复前不随库存变化。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DailyImmigrationReport {
    pub date: crate::calendar::GameCalendar,
    pub town_name: String,
    pub town_size: usize,
    pub food_available: u32,
    pub food_target: u32,
    //只有移民审核计入炉火奖励，日报保留审核当天的明细。
    pub net_worth: u32,
    pub hearth_bonus: u32,
    pub net_worth_target: u32,
    pub pending_decision: bool,
    pub admitted_id: Option<u32>,
}

impl DailyImmigrationReport {
    //日报对粮食取两位、净值取三位有效数字。
    fn significant(value: f64, digits: i32) -> u32 {
        let scale = 10f64.powi(digits - value.log10().ceil() as i32);
        ((value * scale).round() / scale).round() as u32
    }

    //按当前人口计算下一名居民所需的粮食分数。
    pub fn vanilla_food_target(num_citizens: usize) -> u32 {
        let n = num_citizens as f64;
        let denom = ((51.0 - n) / 10.0).max(1.0);
        let extra = ((n - 7.0) / denom).max(0.0) * 150.0;
        Self::significant((50.0 + extra).floor().max(50.0), 2)
    }

    //按当前人口取两条净值曲线中的较大值。
    pub fn vanilla_net_worth_target(num_citizens: usize) -> u32 {
        let n = num_citizens as f64;
        let a = (n - 6.0).max(0.5) * 550.0 + (n - 9.0).max(0.0) * 100.0;
        let b = (n.powf(1.94) - 18.0 * n) * 100.0 + (1000.0 * n).min(9300.0);
        Self::significant(a.max(b).max(275.0), 3)
    }

    //粮食分数达到当天人口所需的门槛。
    pub fn food_met(&self) -> bool {
        self.food_available >= self.food_target
    }

    //城镇净值含当日炉火奖励。
    pub fn net_worth_met(&self) -> bool {
        self.net_worth >= self.net_worth_target
    }

    //移民只考核粮食和净值，士气由界面实时展示。
    pub fn all_met(&self) -> bool {
        self.food_met() && self.net_worth_met()
    }
}

//优先腾出最早的临时想法，保留职业热情和带后续变化的近期经历。
fn make_thought_space(thoughts: &mut Vec<ThoughtEntry>) {
    if thoughts.len() < 32 { return; }
    let index = thoughts.iter().position(|t| t.remaining_hours < f32::MAX && t.next_thought.is_none())
        .or_else(|| thoughts.iter().position(|t| t.remaining_hours < f32::MAX))
        .unwrap_or(0);
    thoughts.remove(index);
}

//同类想法互斥，已有想法只刷新内容和时长。
pub fn upsert_thought(citizen: &mut Citizen, key: &str, label: &str, mood_delta: i32, hours: f32) {
    let category = thought_category_of(key);
    if !category.is_empty() {
        citizen.thoughts.retain(|t| t.key == key || t.category != category);
    }
    if let Some(t) = citizen.thoughts.iter_mut().find(|t| t.key == key) {
        if t.label != label {
            t.label.clear();
            t.label.push_str(label);
        }
        t.mood_delta = mood_delta;
        t.remaining_hours = hours;
        if t.category != category {
            t.category.clear();
            t.category.push_str(category);
        }
        return;
    }
    make_thought_space(&mut citizen.thoughts);
    citizen.thoughts.push(ThoughtEntry {
        key: key.to_string(),
        label: label.to_string(),
        mood_delta,
        remaining_hours: hours,
        category: category.to_string(),
        stacks: 1,
        next_thought: None,
        conversation_target: None,
        meal: None,
    });
}

//按想法目录处理互斥、叠层及到期时的后续想法。
pub fn add_vanilla_thought(
    citizen: &mut Citizen,
    catalog: Option<&TraitsAndThoughtsCatalog>,
    thought_key: &str,
    fallback_label: &str,
    fallback_delta: i32,
    fallback_hours: f32,
) {
    if matches!(thought_key, "stonehearth:thoughts:violence:townmember_died"
        | "stonehearth:thoughts:violence:saved_from_mortal_wounds"
        | "stonehearth:thoughts:social:animal:booped")
        && citizen.has_trait_uri("stonehearth:traits:callous")
    {
        return;
    }
    if let Some(cat) = catalog
        && let Some(tid) = cat.find_thought(thought_key)
    {
        add_defined_thought(citizen, cat.get_thought(tid), fallback_hours);
        return;
    }
    upsert_thought(citizen, thought_key, fallback_label, fallback_delta, fallback_hours);
}

//按已解析的定义应用互斥和叠加规则，返回本次实际生效的想法。
pub(crate) fn add_defined_thought<'a>(
    citizen: &'a mut Citizen,
    def: &sh_assets::vanilla::VanillaThoughtDef,
    fallback_hours: f32,
) -> &'a mut ThoughtEntry {
    let dur = def.duration_hours.unwrap_or(fallback_hours).max(0.5);
    let delta = def.happiness_delta.round() as i32;
    if def.mutually_exclusive {
        citizen.thoughts.retain(|t| t.key == def.key || t.category != def.category);
    }
    if let Some(index) = citizen.thoughts.iter().position(|t| t.key == def.key) {
        let existing = &mut citizen.thoughts[index];
        if def.stackable && existing.stacks < def.max_stacks.max(1) {
            existing.stacks += 1;
        }
        existing.mood_delta = delta * i32::from(existing.stacks);
        existing.remaining_hours = dur;
        existing.next_thought = def.next_thought.clone();
        return existing;
    }
    make_thought_space(&mut citizen.thoughts);
    citizen.thoughts.push(ThoughtEntry {
        key: def.key.clone(),
        label: def.display_name.clone(),
        mood_delta: delta,
        remaining_hours: dur,
        category: def.category.clone(),
        stacks: 1,
        next_thought: def.next_thought.clone(),
        conversation_target: None,
        meal: None,
    });
    citizen.thoughts.last_mut().unwrap()
}

fn thought_category_of(key: &str) -> &str {
    match key {
        "starving" | "famished" | "hungry" | "good_meal" | "ate_food" => "hunger",
        "fatigued" | "tired" | "slept_well" | "slept_ground" | "slept_shared"
        | "slept_bed" | "slept_in_comfy_bed" | "well_rested" | "slept_outside" => "sleep",
        "sheltered_warmth" | "warm_coat" | "freezing" | "rain_wet" | "sandstorm_dust"
        | "sunny_day" | "lucky_day" | "titanstorm_dread" => "weather",
        "appeal_good" | "appeal_bad" | "appeal_bedroom" => "appeal",
        "dark" | "very_dark" => "darkness",
        _ => key.rsplit_once(':').map_or("", |(cat, _)| cat),
    }
}

//先推进想法的持续时间，再按每游戏小时的心情压力趋向目标。
pub fn recompute_happiness_with_catalog(
    citizen: &mut Citizen,
    sim_hours: f32,
    vanilla: Option<&sh_assets::vanilla::VanillaData>,
    base_happiness: f32,
) {
    let mut chained: Vec<String> = Vec::new();
    for t in &mut citizen.thoughts {
        if t.meal.is_some() {
            t.age_meal(sim_hours);
        } else {
            t.remaining_hours -= sim_hours;
        }
        if t.remaining_hours <= 0.0
            && let Some(nxt) = t.next_thought.take()
        {
            chained.push(nxt);
        }
    }
    citizen.thoughts.retain(|t| t.remaining_hours > 0.0);
    for nxt_key in chained {
        add_vanilla_thought(citizen, vanilla.map(|v| &v.traits_thoughts), &nxt_key, &nxt_key, 0, f32::MAX);
    }

    let baseline = personal_happiness_baseline(citizen, base_happiness);
    let raw_sum: f32 = citizen.thoughts.iter().map(|t| t.mood_delta as f32).sum();
    let target = (baseline + raw_sum).clamp(0.0, 100.0);
    citizen.morale_target = target;
    let diff = target - citizen.happiness;
    let speed = happiness_pressure(citizen, vanilla);
    let step = speed.signum() * (speed.abs() * sim_hours).min(diff.abs());
    citizen.happiness = (citizen.happiness + step).clamp(0.0, 100.0);
}

//档案和实际结算共用特质修正后的基准心情。
pub fn personal_happiness_baseline(citizen: &Citizen, base: f32) -> f32 {
    base + citizen.trait_effects.baseline
}

//模拟和档案中的趋势箭头共用每游戏小时的心情变化速度。
pub fn happiness_pressure(citizen: &Citizen, vanilla: Option<&sh_assets::vanilla::VanillaData>) -> f32 {
    let diff = citizen.morale_target - citizen.happiness;
    let scale = if citizen.trait_effects.pressure != 0.0 { citizen.trait_effects.pressure } else { 1.0 };
    let pressure_scale = vanilla.map_or(0.14, |v| v.constants.mood.pressure_scale);
    let minimum = vanilla.map_or(3.0, |v| v.constants.mood.min_pressure);
    let speed = (diff * pressure_scale * scale).powi(2) + minimum;
    if diff < 0.0 { -speed } else { speed }
}

//统计建筑、家具、库存和金币的净值。
pub fn compute_town_net_worth(world: &GameWorld) -> u32 {
    world.players.iter().find(|p| p.player_id == 0).map_or(world.gold, |p| p.net_worth)
}

//食物分数与城镇账本同步，份数仅用于进食。
pub fn food_score_for(world: &GameWorld, owner: u8) -> u32 {
    world.town(owner).scores.edibles
}

//供本地脚本查询主城的平均士气。
pub fn compute_town_morale(world: &GameWorld) -> f32 {
    morale_for(world, 0)
}

//按居民归属统计士气，排除构装体。
pub fn morale_for(world: &GameWorld, owner: u8) -> f32 {
    let mut sum = 0.0;
    let mut count = 0;
    for c in &world.citizens {
        if c.owner == owner && c.race != crate::entity::CitizenRace::Construct {
            sum += c.happiness;
            count += 1;
        }
    }
    if count > 0 { sum / count as f32 } else { 50.0 }
}

//场景任务使用未按个人偏好调整的环境总分。
pub fn local_appeal_score(world: &GameWorld, pos: glam::Vec3) -> f32 {
    local_appeal_score_personal(world, pos, None)
}

//场景任务需要总分，居民的美观想法则按采样分母和偏好加成归一化。
pub fn local_appeal_score_personal(world: &GameWorld, pos: glam::Vec3, prefs: Option<&mut ItemPreferences>) -> f32 {
    sample_appeal(world, world.territory_at(pos), pos, prefs, None)
}

impl GameWorld {
    //只有居民需要重新观察周围时才刷新索引，增删或移动物件会使对应图层失效。
    pub(crate) fn sync_appeal_index(&mut self) {
        let grid = &mut self.spatial;
        let size = (self.terrain.size_x(), self.terrain.size_z());
        let fixtures = Some((grid.layout.furniture, self.furniture.len()));
        if grid.appeal_furniture != fixtures {
            grid.furniture.reset(size.0, size.1);
            for (i, f) in self.furniture.iter().enumerate() {
                grid.furniture.insert(i, f.pos.x.floor() as i32, f.pos.z.floor() as i32);
            }
            grid.appeal_furniture = fixtures;
        }
        let items = Some((grid.layout.items, self.dropped_items.len()));
        if grid.appeal_items != items {
            grid.loose_items.reset(size.0, size.1);
            for (i, item) in self.dropped_items.iter().enumerate() {
                grid.loose_items.insert(i, item.pos.x.floor() as i32, item.pos.z.floor() as i32);
            }
            grid.appeal_items = items;
        }
    }
}

//保持原数组顺序，物品偏好和加分在索引更新前后完全一致。
fn nearby<'a, T>(layer: &crate::nav::SpatialLayer, current: bool, entries: &'a [T], eye: glam::Vec3, radius: f32)
    -> impl Iterator<Item = &'a T> {
    let mut indices = Vec::new();
    if current {
        layer.query_radius(eye, radius, &mut indices);
        indices.sort_unstable();
    }
    entries.iter().take(if current { 0 } else { entries.len() }).chain(indices.into_iter().map(|i| &entries[i]))
}

//居民、访客和场所任务按同一个半径统计家具与物资。
pub(crate) fn sample_appeal(
    world: &GameWorld,
    owner: u8,
    pos: glam::Vec3,
    mut prefs: Option<&mut ItemPreferences>,
    mut seen: Option<&mut Vec<ResourceId>>,
) -> f32 {
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::sample_appeal"));
    let plant_mult = world.town(owner).plant_appeal_mult();
    let rules = &world.resources.mood_rules().appeal;
    let radius_squared = (rules.radius * rules.radius) as f32;
    let mut score = 0.0_f32;
    let mut loved = None;
    let mut liked = Vec::new();
    let eye = if prefs.is_some() { pos + glam::Vec3::Y * 2.0 } else { pos };
    let grid = &world.spatial;
    let fixtures = grid.appeal_furniture == Some((grid.layout.furniture, world.furniture.len()));
    for f in nearby(&grid.furniture, fixtures, &world.furniture, eye, rules.radius as f32) {
        if !f.built {
            continue;
        }
        if f.pos.distance_squared(eye) <= radius_squared {
            let id = world.resources.find(&f.uri);
            let catalog_appeal = id.map_or(0.0, |rid| world.resources.get(rid).meta.appeal);
            if catalog_appeal != 0.0 && let Some(items) = seen.as_mut() && let Some(item) = id
                && !items.contains(&item)
            {
                items.push(item);
            }
            let mut value = if prefs.is_some() || catalog_appeal != 0.0 {
                id.map_or(0.0, |id| f.quality.placed_appeal(&world.resources, id, plant_mult))
            } else {
                let base = if f.is_bed || f.uri.contains("chair") || f.uri.contains("table") { 4.5 }
                    else if f.uri.contains("lantern") || f.uri.contains("lamp") || f.uri.contains("brazier")
                        || f.uri.contains("flower") || f.uri.contains("banner") || f.is_fire_source() { 6.5 }
                    else { 1.5 };
                f.quality.appeal(&world.resources, base)
            };
            if let Some(p) = prefs.as_deref_mut() && let Some(id) = id {
                match p.discover(id) {
                    Some(Preference::Dislike) => value = rules.disliked,
                    Some(Preference::Love) if loved.is_none() => loved = Some(id),
                    Some(Preference::Like) if !liked.contains(&id) => liked.push(id),
                    _ => {}
                }
            }
            score += value;
        }
    }
    if prefs.is_some() {
        world.visit_scenery_appeal(eye, rules.radius, |pos, value| {
            if pos.distance_squared(eye) <= radius_squared { score += value; }
        });
    } else {
        //住房任务单独核算陈设，不把附近的树林算作房间装饰。
        score += world.corruption_appeal(eye, radius_squared);
    }
    let items = grid.appeal_items == Some((grid.layout.items, world.dropped_items.len()));
    for item in nearby(&grid.loose_items, items, &world.dropped_items, eye, rules.radius as f32) {
        if item.pos.distance_squared(eye) <= radius_squared {
            let def = world.resources.get(item.kind);
            if def.meta.appeal < 0.0 {
                //腐败食物和脏污物品即便在堆场内仍然影响环境。
                score += item.quality.appeal(&world.resources, def.meta.appeal);
            } else if prefs.is_none() && item.stored_slot.is_none() {
                score -= 0.8;
            }
        }
    }
    if let Some(p) = prefs {
        p.admired = loved.or_else(|| liked.first().copied());
        let bonus = liked.len().checked_sub(1).and_then(|i| rules.liked_bonuses.get(i)).copied().unwrap_or(0.0)
            + if loved.is_some() { rules.loved_bonus } else { 0.0 };
        return score / rules.denominator * (1.0 + bonus);
    }
    //任务场所另计净空和开阔度。
    score.clamp(-40.0, 80.0)
}

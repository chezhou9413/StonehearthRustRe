use sh_assets::i18n as lang;
use glam::{IVec2, IVec3, Vec3};
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::traits_thoughts::TraitsAndThoughtsCatalog;

use crate::calendar::SIM_SECONDS_PER_HOUR;
use crate::survival::{TalkSubject, add_vanilla_thought};
use crate::voxel_world::NAV_TERRAIN_SOLID;
use crate::{Citizen, CitizenTask, GameWorld, PropKind, TownBannerBuff, VoxelWorld, WeatherKind};

const RADIUS: i32 = 7;
const NEUTRAL: f32 = 17.0;
const UPDATE_MINUTES: f32 = 20.0;

//保存两次采样间的空间感受和入睡时的卧室状态，读档后接着累计。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Environment {
    space_in: f32,
    darkness_in: f32,
    minutes: f32,
    weighted_space: f32,
    score: f32,
    pub(super) sleep_hours: f32,
    calorie_hours_left: f32,
    recovery_hours_left: f32,
    pub(super) health_remainder: f32,
    //玩家读过预警后仍保留编号，直到这次险情解除。
    pub(super) critical_alert: Option<u32>,
    outside: bool,
    roommate: bool,
}

//按世界和居民编号固定各自的生理周期，查询不会推进随机数。
pub(crate) fn personal_interval(world_seed: u32, id: u32, [min, max]: [u16; 2]) -> f32 {
    let seed = world_seed ^ id.wrapping_mul(2654435761);
    let span = u32::from(max - min) + 1;
    let roll = seed.wrapping_mul(2246822519) ^ seed.rotate_right(13);
    (u32::from(min) + roll % span) as f32 / 3600.0
}

impl Environment {
    //日历为每名居民选定一次重复周期，跳过恢复时仍推进计时。
    pub(super) fn recovery_due(&mut self, hours: f32, seed: u32, id: u32, limits: [u16; 2]) -> bool {
        Self::cycles(&mut self.recovery_hours_left, hours, seed.rotate_left(13) ^ 0x8765_ab21, id, limits) > 0
    }

    //保留本次消耗后剩余的时间，下次到点时继续按同一间隔结算。
    pub(super) fn calorie_cycles(&mut self, hours: f32, world_seed: u32, id: u32, limits: [u16; 2]) -> u32 {
        Self::cycles(&mut self.calorie_hours_left, hours, world_seed, id, limits)
    }

    //消耗和恢复的间隔独立抽取，到期前只做减法。
    fn cycles(left: &mut f32, hours: f32, seed: u32, id: u32, limits: [u16; 2]) -> u32 {
        if *left > hours {
            *left -= hours;
            return 0;
        }
        let interval = personal_interval(seed, id, limits);
        if *left == 0.0 { *left = interval; }
        *left -= hours;
        let mut cycles = 0;
        while *left <= 0.0 {
            *left += interval;
            cycles += 1;
        }
        cycles
    }
}

impl GameWorld {
    //自动灯在天黑或天气表指定的暗天点亮。
    pub fn is_dark_for_lamps(&self) -> bool {
        self.calendar.is_night || self.dark_weather() || self.resources.biomes[self.biome.slot as usize].cavern.is_some()
    }

    //暗天时日出不触发熄火。
    pub(crate) fn dark_weather(&self) -> bool {
        matches!(self.weather,
            WeatherKind::Rain | WeatherKind::Thunderstorm | WeatherKind::Snow | WeatherKind::Blizzard
            | WeatherKind::Sandstorm | WeatherKind::Sandy | WeatherKind::Foggy)
    }
}

//按游戏分钟积分。完整心情更新之间上一条采样持续有效，跨界的时间留给下一段。
pub(super) fn sample(world: &mut GameWorld, i: usize, dt: f32, catalog: Option<&TraitsAndThoughtsCatalog>) {
    let c = &mut world.citizens[i];
    let feet = c.cell_pos();
    let sleeping = matches!(c.anim_state, crate::AnimState::Sleep | crate::AnimState::SleepFlat);
    let roll = c.id.wrapping_mul(2654435761) ^ (world.tick_count as u32).wrapping_mul(2246822519);
    let state = &mut c.environment;
    if state.space_in == 0.0 && state.darkness_in == 0.0 {
        state.score = NEUTRAL;
        state.space_in = 5.0 + (roll % 301) as f32 / 60.0;
        state.darkness_in = 30.0 + (roll.rotate_left(13) % 901) as f32 / 60.0;
    }
    let minutes = dt * (60.0 / SIM_SECONDS_PER_HOUR);
    state.minutes += minutes;
    state.weighted_space += state.score * minutes;
    let mut average = None;
    if state.minutes >= UPDATE_MINUTES {
        state.minutes -= UPDATE_MINUTES;
        let excess = state.score * state.minutes;
        average = Some((state.weighted_space - excess) / UPDATE_MINUTES);
        state.weighted_space = excess;
    }
    state.space_in -= minutes;
    if state.space_in <= 0.0 {
        state.space_in += 5.0 + (roll % 301) as f32 / 60.0;
        state.score = if world.towns[c.owner as usize].has_banner(TownBannerBuff::Strength) {
            NEUTRAL
        } else {
            room_score(&world.terrain, feet, sleeping)
        };
    }
    state.darkness_in -= minutes;
    let check_dark = state.darkness_in <= 0.0;
    if check_dark {
        state.darkness_in += 30.0 + (roll.rotate_left(13) % 901) as f32 / 60.0;
    }
    if let Some(score) = average {
        update_space(c, score, catalog);
    }
    //默认关闭黑暗心情惩罚，话题观察仍然生效。
    if check_dark && in_darkness(world, feet, sleeping) {
        world.encounter_subject(i, TalkSubject::Darkness);
    }
}

//用互斥阈值替换上次的感受，隐藏中性项。
fn update_space(c: &mut Citizen, score: f32, catalog: Option<&TraitsAndThoughtsCatalog>) {
    let limit = |key: &str, default| {
        catalog.and_then(|cat| cat.get_thought(cat.find_thought(key)?).max_threshold).unwrap_or(default)
    };
    let (key, label, delta) = if score < limit("stonehearth:thoughts:space:very_cramped", 11.0) {
        ("stonehearth:thoughts:space:very_cramped", lang::tr("sim.world_gameplay.s_too_crowded_here"), -8)
    } else if score < limit("stonehearth:thoughts:space:cramped", 14.0) {
        ("stonehearth:thoughts:space:cramped", lang::tr("sim.world_gameplay.s_little_crowded_here"), -4)
    } else if score >= limit("stonehearth:thoughts:space:neutral", 20.0) {
        ("stonehearth:thoughts:space:spacious", lang::tr("sim.world_gameplay.s_big_room"), 6)
    } else {
        c.thoughts.retain(|t| !t.key.starts_with("stonehearth:thoughts:space:"));
        return;
    };
    add_vanilla_thought(c, catalog, key, label, delta, f32::MAX);
}

//白天只有头顶十格内首先撞到天然地形才算地下，人工楼板会截断探测。
fn in_darkness(world: &GameWorld, feet: IVec3, sleeping: bool) -> bool {
    let terrain = &world.terrain;
    if !world.calendar.is_night {
        let ceiling = (1..=10).map(|h| feet + IVec3::Y * h)
            .take_while(|p| terrain.in_bounds(p.x, p.y, p.z))
            .find(|p| terrain.is_blocked(p.x, p.y, p.z));
        if !ceiling.is_some_and(|p| terrain.nav_flags(p.x, p.y, p.z) & NAV_TERRAIN_SOLID != 0) {
            return false;
        }
    }
    let eyes = (feet + IVec3::Y * if sleeping { 1 } else { 2 }).as_vec3() + Vec3::splat(0.5);
    //火塘和灯具需要点亮且在视线范围内才能照亮居民。
    let visible = |cell: IVec3, uri: &str, hearth: bool| {
        if (cell - feet).abs().max_element() > 16 { return false; }
        let lamp = world.resources.find(uri).and_then(|id| world.resources.get(id).meta.lamp.as_ref());
        let (offset, radius) = match lamp {
            Some(spec) => (spec.light_origin, spec.light_radius),
            None if hearth => (Vec3::Y, 16.0),
            None => return false,
        };
        let light = cell.as_vec3() + Vec3::splat(0.5) + offset;
        light.distance_squared(eyes) <= radius * radius && terrain.has_line_of_sight(eyes, light)
    };
    let dark = world.is_dark_for_lamps();
    !world.furniture.iter().any(|f| f.is_lamp_lit(dark, &world.terrain)
        && visible(f.cell, &f.uri, false))
        && !world.props.iter().any(|p| p.kind == PropKind::Firepit && p.fire.is_lit()
            && visible(p.pos.floor().as_ivec3(), p.hearth_uri.as_deref().unwrap_or("stonehearth:decoration:firepit"), true))
}

//入睡时同时标记彼此可见的两位住客，避免同一刻起床时漏掉室友。
pub(crate) fn start_sleep(world: &mut GameWorld, i: usize, bed_pos: Vec3, yaw: f32) {
    let c = &mut world.citizens[i];
    c.pos = bed_pos;
    c.yaw = yaw;
    let feet = c.cell_pos();
    c.environment.outside = !world.terrain.has_roof(feet);
    c.environment.roommate = false;
    if c.environment.outside { return; }

    let eye = |p: IVec3| p.as_vec3() + Vec3::new(0.5, 1.5, 0.5);
    let radius = world.resources.sleep_rules().thresholds.nearby_bed_radius;
    let mut roommate = false;
    for (j, other) in world.citizens.iter_mut().enumerate() {
        if i == j || !(matches!(other.task, CitizenTask::Sleep { approach: Some(_), .. })
            || other.anim_state == crate::AnimState::SleepFlat) { continue; }
        let target = other.cell_pos();
        if (feet - target).abs().max_element() <= radius && world.terrain.has_line_of_sight(eye(feet), eye(target)) {
            other.environment.roommate = true;
            roommate = true;
        }
    }
    world.citizens[i].environment.roommate = roommate;
}

//睡眠结束和中途叫醒都按实际时长恢复困意，并在离床前评价卧室。
pub(crate) fn finish_sleep(world: &mut GameWorld, i: usize, bed_id: Option<u32>, ratio: f32) {
    let cat = world.resources.vanilla.clone();
    let thoughts = cat.as_ref().map(|v| &v.traits_thoughts);
    let c = &mut world.citizens[i];
    let rules = world.resources.sleep_rules();
    let rested = if bed_id.is_some() { rules.thresholds.rested_sleepiness }
        else { rules.thresholds.sleep_on_ground_rested_sleepiness };
    c.sleepiness = (c.sleepiness + (rested - c.sleepiness) * ratio).round();
    if c.effective_sleepiness(&world.resources) <= rules.thresholds.tired_thought_threshold {
        c.thoughts.retain(|t| t.category != "stonehearth:thoughts:sleepiness");
    }
    let pos = c.pos;
    let mut prefs = std::mem::take(&mut c.preferences);
    let appeal = crate::survival::sample_appeal(world, world.citizens[i].owner, pos, Some(&mut prefs), None);
    let groggy = bed_id.is_none() && world.citizens[i].diligence(world) < rules.ground_diligence;
    let c = &mut world.citizens[i];
    c.preferences = prefs;
    let key = &world.resources.mood_rules().appeal.level(appeal).thought_bedroom;
    crate::survival::add_vanilla_thought(c, thoughts, key, lang::tr("sim.world_gameplay.sleep_environment"), 0, f32::MAX);
    let Some(id) = bed_id else {
        if groggy {
            c.buffs.apply(crate::buffs::BuffKind::Groggy, rules.groggy_hours * SIM_SECONDS_PER_HOUR, c.id);
        }
        add_vanilla_thought(c, thoughts, "stonehearth:thoughts:sleeping:slept_on_ground", lang::tr("sim.world_gameplay.s_bed_sleep_only_floor"), -6, 12.0);
        world.journal_sleep(i, None);
        return;
    };
    let Some(bed) = world.furniture.iter().find(|f| f.id == id) else { return; };
    let owner = bed.owner_citizen == Some(c.id);
    let data = world.resources.find(&bed.uri)
        .and_then(|rid| world.resources.get(rid).meta.furniture.as_ref())
        .map(|s| (s.bed_score, s.shelter_threshold));
    if data.is_some_and(|(score, _)| score > rules.comfy_threshold) {
        add_vanilla_thought(c, thoughts, "stonehearth:thoughts:sleeping:slept_in_comfy_bed", lang::tr("sim.world_gameplay.bed_s_comfortable"), 4, 12.0);
    }
    if !owner {
        add_vanilla_thought(c, thoughts, "stonehearth:thoughts:sleeping:slept_in_shared_bed", lang::tr("sim.world_gameplay.beds_shared_others"), -2, 12.0);
    }
    if c.environment.outside {
        add_vanilla_thought(c, thoughts, "stonehearth:thoughts:sleeping:slept_outside", lang::tr("sim.world_gameplay.i_m_spending_night_open"), -3, 12.0);
    } else if owner && !c.environment.roommate {
        add_vanilla_thought(c, thoughts, "stonehearth:thoughts:sleeping:well_rested", lang::tr("sim.world_gameplay.s_good_rest"), 2, 12.0);
    }
    if let Some((score, threshold)) = data { world.journal_sleep(i, Some((score as u8, threshold))); }
}

//按四条正交射线的碰壁距离平移采样框，靠墙站立时仍能测到房间另一侧。
fn bounds(negative: i32, positive: i32) -> (i32, i32) {
    let shift = (RADIUS - negative).max(0) - (RADIUS - positive).max(0);
    (shift - RADIUS, shift + RADIUS)
}

//向采样框的角落逐格推进，遇到障碍时返回最后一个可见格。
fn corner(terrain: &VoxelWorld, origin: IVec3, x: i32, z: i32) -> IVec2 {
    let steps = x.abs().max(z.abs());
    let mut last = IVec2::ZERO;
    for step in 1..=steps {
        let p = (IVec2::new(x, z).as_vec2() * (step as f32 / steps as f32)).round().as_ivec2();
        if terrain.is_blocked(origin.x + p.x, origin.y, origin.z + p.y) { break; }
        last = p;
    }
    last
}

//八个顶点围成的面积乘上方净空，开平方得到空间分。露天和天然地面最高只得中性评价。
fn room_score(terrain: &VoxelWorld, feet: IVec3, sleeping: bool) -> f32 {
    let origin = feet + IVec3::Y * if sleeping { 1 } else { 2 };
    if terrain.is_blocked(origin.x, origin.y, origin.z) { return 0.0; }
    let reach = |dir: IVec3, limit: i32| {
        for d in 1..=limit {
            let p = origin + dir * d;
            if terrain.is_blocked(p.x, p.y, p.z) { return d - 1; }
        }
        limit
    };
    let west = reach(IVec3::NEG_X, RADIUS * 2);
    let east = reach(IVec3::X, RADIUS * 2);
    let north = reach(IVec3::NEG_Z, RADIUS * 2);
    let south = reach(IVec3::Z, RADIUS * 2);
    let (x1, x2) = bounds(west, east);
    let (z1, z2) = bounds(north, south);
    let points = [
        IVec2::new(east.min(x2), 0), corner(terrain, origin, x2, z2),
        IVec2::new(0, south.min(z2)), corner(terrain, origin, x1, z2),
        IVec2::new((-west).max(x1), 0), corner(terrain, origin, x1, z1),
        IVec2::new(0, (-north).max(z1)), corner(terrain, origin, x2, z1),
    ];
    let area2: i32 = points.iter().zip(points.iter().cycle().skip(1))
        .map(|(p, q)| p.x * q.y - p.y * q.x).sum();
    let score = (area2.abs() as f32 * 0.5 * reach(IVec3::Y, 3) as f32).sqrt();
    let floor = terrain.nav_flags(feet.x, feet.y - 1, feet.z);
    if floor & NAV_TERRAIN_SOLID == 0 && terrain.has_roof(feet) {
        score
    } else { score.min(NEUTRAL) }
}

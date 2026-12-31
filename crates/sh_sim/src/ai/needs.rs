use sh_assets::vanilla::meals::MealRules;

use crate::calendar::{FIXED_TICK_DT, SIM_SECONDS_PER_HOUR};
use crate::entity::{Citizen, CitizenTask};
use crate::world::GameWorld;
use sh_assets::vanilla::sleep::SleepRules;

//个人需求分别测试能否执行，不可用的床位或餐食不阻挡其他需求。
enum Need {
    Meal,
    Sleep,
    Recovery,
    Mod(bool),
}

//每个热量区间占一段相同的评分范围，贪吃只会拉长最上面一段。
fn hunger_score(c: &Citizen, rules: &MealRules) -> f32 {
    let energy = c.food_energy;
    if energy <= rules.starving { return 1.0; }
    let (band, low, high) = if energy <= rules.famished {
        (2.0, rules.starving, rules.famished)
    } else if energy <= rules.hungry {
        (1.0, rules.famished, rules.hungry)
    } else {
        (0.0, rules.hungry, c.max_food_energy(rules))
    };
    (band + (high - energy) / (high - low)) * rules.behavior.hunger_step
}

//餐点前后一小时按相差的分钟数降低门槛。刚吃过一份的居民更愿意接着吃。
fn meal_threshold(c: &Citizen, rules: &MealRules, hour: f32, tick: u64) -> f32 {
    let mut threshold = rules.behavior.hunger_step;
    let minute = (hour * 60.0).floor();
    for meal in rules.hours {
        let delta = minute - meal * 60.0;
        if (-60.0..60.0).contains(&delta) {
            threshold = rules.behavior.mealtime_threshold + threshold * delta.abs() / 60.0;
            break;
        }
    }
    if c.journal.last_meal_tick.is_some_and(|last|
        tick.saturating_sub(last) as f32 * FIXED_TICK_DT <= rules.recent_hours * SIM_SECONDS_PER_HOUR) {
        threshold -= rules.behavior.recent_meal_discount;
    }
    threshold
}

//按个人需求任务组的区间比较效用，先找到可行行动再中断手头工作。
pub(crate) fn try_daily_needs(world: &mut GameWorld, i: usize, meals: &MealRules, sleep: &SleepRules, hour: f32) {
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::try_daily_needs"));
    let c = &world.citizens[i];
    //日常留守允许离岗吃饭和休息，明确战术命令和手操仍由玩家决定何时结束。
    let order = world.current_order(c).0;
    let on_watch = matches!(order, crate::PartyOrder::Defend(_))
        && world.town(c.owner).orders.duty.get(&c.id) == Some(&order);
    if world.town(c.owner).town_alert
        || c.is_incapacitated()
        || matches!(c.task, CitizenTask::Manual { .. })
        || world.walk_response(c).is_some()
        || order != crate::PartyOrder::None && !on_watch
        || c.buffs.has(crate::buffs::BuffKind::Lightning)
    {
        return;
    }
    let idle = matches!(c.task, CitizenTask::Idle);
    let hunger = hunger_score(c, meals);
    //养伤期间只为更紧迫的一餐离床。先找到能走到的食物，再通知在途的草药师。
    if c.task.resting_from_injury() {
        let injury = 1.0 - c.hp / (c.max_hp * sleep.rest_when_injured);
        if c.food_energy <= meals.famished
            && meals.behavior.priority.score(hunger) > sleep.behavior.injury_priority.score(injury) {
            crate::survival_tasks::try_begin_eat(world, i);
        }
        return;
    }
    let effective = c.effective_sleepiness(&world.resources) + sleep.bedtime_boost(hour, c.has_trait_uri("stonehearth:traits:night_owl"));
    let rest_threshold = c.max_hp * sleep.rest_when_injured;
    let [regular, urgent] = world.need_scores(i);
    let mut candidates = [
        (Need::Meal, (hunger > 0.0 && hunger >= meal_threshold(c, meals, hour, world.tick_count))
            .then(|| meals.behavior.priority.score(hunger))),
        (Need::Sleep, (effective >= sleep.thresholds.min_sleepiness_to_sleep)
            .then(|| sleep.behavior.sleep_priority.score(sleep.urgency(effective)))),
        (Need::Recovery, (c.hp < rest_threshold || c.needs_condition_care(world))
            .then(|| sleep.behavior.injury_priority.score((1.0 - c.hp / rest_threshold).max(0.0)))),
        (Need::Mod(true), urgent),
        (Need::Mod(false), regular),
    ];
    candidates.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    for (need, score) in candidates {
        let Some(score) = score else { break };
        if !idle && !super::should_preempt_task(&world.citizens[i], score) { break; }
        let started = match need {
            Need::Meal => crate::survival_tasks::try_begin_eat(world, i),
            Need::Sleep => crate::survival_tasks::try_begin_sleep(world, i, false),
            Need::Recovery => crate::survival_tasks::try_begin_sleep(world, i, true),
            Need::Mod(urgent) => world.begin_mod_need(i, urgent),
        };
        if started { break; }
    }
}

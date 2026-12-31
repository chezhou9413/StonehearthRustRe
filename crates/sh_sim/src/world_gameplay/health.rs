use sh_assets::i18n as lang;
use sh_assets::defs::ResourceCatalog;
use sh_assets::vanilla::{VanillaData, health::CareClips};

use crate::{AnimState, Citizen, CitizenRace, CitizenTask, GameWorld, HumanAppearanceSpec};
use crate::survival::add_vanilla_thought;

//擦伤不显示图标，倒地时显示意志和救援状态。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Injury {
    Injured,
    Severe,
}

impl Citizen {
    //运动属性和状态栏都按当前生命判断，刚被治疗时无需等待下一次心情更新。
    pub fn injury(&self, resources: &ResourceCatalog) -> Option<Injury> {
        if self.race == CitizenRace::Construct || self.is_incapacitated() || self.hp <= 0.0 { return None; }
        let rules = resources.sleep_rules();
        if self.hp <= self.max_hp * rules.health.severe_ratio { Some(Injury::Severe) }
        else if self.hp <= self.max_hp * rules.rest_when_injured { Some(Injury::Injured) }
        else { None }
    }

    //受伤和重伤互斥，不叠乘。
    pub fn injury_speed(&self, resources: &ResourceCatalog) -> f32 {
        match self.injury(resources) {
            Some(Injury::Injured) => resources.sleep_rules().health.injured_speed,
            Some(Injury::Severe) => resources.sleep_rules().health.severe_speed,
            None => 1.0,
        }
    }

    //只有实际卧床养伤时获得意志力加成，预订床位、睡觉和等待离床不算。
    pub fn resting_in_bed(&self) -> bool {
        matches!(self.task, CitizenTask::Sleep { in_bed: true, approach: Some(_), for_injury: true, .. })
    }

    //魔像按自身骨架的响应帧交接工作，无需读取居民的护理动作。
    pub(crate) fn fiddle_seconds(&self, resources: &ResourceCatalog) -> f32 {
        if self.race == CitizenRace::Construct { return resources.careers.golem_fiddle_seconds; }
        self.care_clips(resources).treatment.end
    }

    //使用外观对应的动作，兽人和人类共用人形骨架。
    pub(crate) fn care_clips<'a>(&self, resources: &'a ResourceCatalog) -> &'a CareClips {
        let h = &resources.sleep_rules().health;
        match self.race {
            CitizenRace::Rabbit => &h.rabbit,
            CitizenRace::Goblin => &h.goblin,
            CitizenRace::Human | CitizenRace::Orc | CitizenRace::Custom(_) => {
                if HumanAppearanceSpec::decode(self.appearance_id).is_female { &h.female } else { &h.male }
            }
            CitizenRace::Construct => unreachable!("{}", lang::tr("sim.world_gameplay.s_need_bandage_graft")),
        }
    }

    //重伤或濒临饿死时可在闲暇中表现痛苦。
    pub(crate) fn can_despair(&self, resources: &ResourceCatalog) -> bool {
        self.race != CitizenRace::Construct && (self.injury(resources) == Some(Injury::Severe)
            || self.food_energy <= resources.meal_rules().starving)
    }
}

impl GameWorld {
    //低生命时按剩余点数或本次实损判断危险，同一次伤情只提醒本城一次。
    pub(crate) fn warn_if_critical(&mut self, i: usize, loss: f32) {
        let c = &self.citizens[i];
        if loss <= 0.0 || c.race == CitizenRace::Construct || c.hp <= 0.0 || c.is_incapacitated() { return; }
        let rules = &self.resources.sleep_rules().health;
        let threshold = c.max_hp * rules.alert_ratio;
        let alert_hp = rules.alert_hp;
        if c.environment.critical_alert.is_some() && c.hp + loss > threshold {
            self.clear_critical_alert(i);
        }
        let c = &self.citizens[i];
        if c.environment.critical_alert.is_some() || c.hp > threshold
            || (c.hp > alert_hp && c.hp > loss * 2.0) { return; }
        let (id, owner) = (c.id, c.owner);
        let title = lang::trf("sim.world_gameplay.life_danger", &[format_args!("{}", c.name)]);
        let message = lang::trf("sim.world_gameplay.s_only_one_thing_left", &[format_args!("{:.0}", c.hp.ceil()), format_args!("{:.0}", c.max_hp)]);
        let alert = self.push_bulletin(crate::BulletinKind::Alert, title, message, Some(id), Vec::new());
        self.bulletins[0].recipient = Some(owner);
        self.bulletins[0].zoom_to_citizen = Some(id);
        self.citizens[i].environment.critical_alert = Some(alert);
    }

    //只撤下当前预警，保留同一居民的救援、转职和升级通知。
    pub(crate) fn clear_critical_alert(&mut self, i: usize) {
        if let Some(id) = self.citizens[i].environment.critical_alert.take() {
            self.bulletins.retain(|b| b.id != id);
        }
    }

    //优先接单，闲逛时按权重选择待机动作。
    pub(crate) fn idle_despair(&mut self, i: usize) -> bool {
        let c = &self.citizens[i];
        if !c.can_despair(&self.resources) || self.town(c.owner).town_alert { return false; }
        let h = &self.resources.sleep_rules().health;
        let chance = h.despair_chance;
        let duration = c.care_clips(&self.resources).despair.end * f32::from(h.behavior.despair_repetitions);
        if c.anim_state == AnimState::Despair && c.anim_time < duration {
            self.citizens[i].idle_timer = (duration - c.anim_time).min(1.0);
            return true;
        }
        if self.next_rand_f32() >= chance {
            self.citizens[i].set_anim(AnimState::Idle, false);
            return false;
        }
        self.citizens[i].set_anim(AnimState::Despair, true);
        self.citizens[i].idle_timer = duration.min(1.0);
        true
    }
}

//按意志计算本周期生命恢复点数，结算整数部分并保留小数余量
fn regenerated_points(
    willpower: f32,
    multiplier: f32,
    exponent: f32,
    remainder: &mut f32,
) -> f32 {
    let total = (willpower.max(0.0) * multiplier).powf(exponent) + *remainder;
    let points = total.floor();
    *remainder = total - points;
    points
}

//按升序右开生命比例界线返回疼痛档位，达到最高界线时不再有疼痛
fn pain_band(fraction: f32, thresholds: &[f32; 4]) -> Option<usize> {
    thresholds.iter().position(|&limit| fraction < limit)
}

//战斗、饥荒或意志尚未恢复时错过当前周期，不把欠下的生命留到下次补发。
pub(super) fn regenerate(world: &mut GameWorld, i: usize) {
    let c = &world.citizens[i];
    if c.hp <= 0.0 || c.is_incapacitated() || c.guts < world.resources.max_guts()
        || c.food_energy <= world.resources.meal_rules().starving || matches!(c.task, CitizenTask::Fight { .. }) {
        return;
    }
    let h = &world.resources.sleep_rules().health;
    let willpower = c.willpower(world);
    let c = &mut world.citizens[i];
    let points = regenerated_points(willpower, h.multiplier, h.exponent, &mut c.environment.health_remainder);
    c.hp = (c.hp + points * c.healing_received(&world.resources, &world.mod_state)).min(c.max_hp);
}

//伤势跨档时替换互斥的疼痛想法，康复后清除，不把隐藏的中性项写进日记。
pub(super) fn update_pain(c: &mut Citizen, vanilla: &VanillaData) {
    let behavior = &vanilla.constants.sleep.health.behavior;
    let current = c.thoughts.iter().find(|t| t.category == "stonehearth:thoughts:health");
    let Some(band) = pain_band(c.hp / c.max_hp, &behavior.pain_limits) else {
        if current.is_some() { c.thoughts.retain(|t| t.category != "stonehearth:thoughts:health"); }
        return;
    };
    let key = &behavior.pain_thoughts[band];
    if current.is_some_and(|t| t.key == *key) { return; }
    add_vanilla_thought(c, &vanilla.traits_thoughts, key, f32::MAX);
}

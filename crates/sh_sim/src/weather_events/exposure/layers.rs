use super::{Active, Citizen, Exposure, GameWorld, Kind, MINUTE, Modifiers, Protection};
use crate::{AnimState, CitizenTask, buffs::BuffKind};
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::weather::exposure::{ColdWound, Whiteout};

//独立的天气层随原状态到期，转晴后仍保留下一次冻伤检查和惊慌剩余时间。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(crate) struct Secondary {
    pub(super) active: Active,
    storm: Option<Whiteout>,
    cower: f32,
}

impl Citizen {
    //同一时刻可能同时受寒、淋湿或遭冰雹，各状态的持续时间与退层相互独立。
    pub fn weather_effects(&self) -> impl Iterator<Item = Modifiers> + '_ {
        self.buffs.exposure.iter().chain(self.buffs.secondary_weather.iter().map(|s| &s.active)).map(|s| s.modifiers)
    }

    //强制蜷缩没有敌方目标。
    pub(crate) fn compelled_panic(&self) -> bool {
        self.buffs.secondary_weather.iter().any(|s| s.cower > 0.0)
    }
}

impl GameWorld {
    //严寒与白茫风暴都可能造成冻伤，只有第一次出现伤口时增加履历。
    pub(super) fn try_frostbite(&mut self, i: usize, rule: ColdWound) {
        let count = self.citizens[i].cold_wound_stacks();
        if count >= rule.stacks || self.next_rand_f32() >= rule.chance { return; }
        if count == 0 { self.record_stat(i, "buffs_gained/wound", 1); }
        let c = &mut self.citizens[i];
        c.buffs.cold_wound = Some((rule, count + 1));
        c.buffs.medical_rest_until = 0;
        self.refresh_citizen_health(i);
    }

    //每种附加天气只保留一份，在持续暴露时刷新。
    pub(super) fn add_secondary(&mut self, i: usize, effects: &[Exposure], protection: &Protection) {
        for effect in effects {
            let extra = &mut self.citizens[i].buffs.secondary_weather;
            let current = extra.iter_mut().find(|s| s.active.modifiers.kind == effect.modifiers.kind);
            let mut slot = current.as_deref().map(|s| s.active);
            let stacks = Active::next_stacks(slot, effect);
            Active::refresh(&mut slot, effect, protection, stacks);
            let mut active = slot.unwrap();
            if let Some(old) = current {
                old.active = active;
            } else {
                if let Some(storm) = effect.whiteout { active.pulse = storm.minutes * MINUTE; }
                extra.push(Secondary { active, storm: effect.whiteout, cower: 0.0 });
            }
            if let Some(storm) = effect.whiteout && stacks == effect.max_stacks && self.next_rand_f32() < storm.chance {
                self.storm_panic(i, storm.panic_minutes * MINUTE);
            }
        }
    }

    //梯子、倒地与传送期间不能原地蜷缩，先释放已有派工和物品预约。
    fn storm_panic(&mut self, i: usize, duration: f32) {
        let c = &self.citizens[i];
        let p = c.cell_pos();
        if c.is_incapacitated() || self.campaigns.titan.snared(c.id) || self.terrain.is_ladder(p.x, p.y, p.z)
            || c.buffs.has(BuffKind::Furious) || c.buffs.has(BuffKind::Lightning)
            || matches!(c.task, CitizenTask::Teleport { .. } | CitizenTask::DepartTown { .. }
                | CitizenTask::Promoting { .. } | CitizenTask::CollectTool(_)) { return; }
        crate::scheduler::interrupt_citizen_task(self, i, false);
        crate::survival_tasks::drop_held_item_now(self, i);
        let c = &mut self.citizens[i];
        c.buffs.secondary_weather.iter_mut().find(|s| s.storm.is_some()).unwrap().cower = duration;
        c.melee.cancel();
        c.attack_cd = 0.0;
        c.task = CitizenTask::Panic { threat: 0, cower: true };
        c.set_anim(AnimState::Cower, true);
    }

    //冰雹按生命比例伤害，遮阳帽减轻伤害且提高最低生命线。
    pub(super) fn advance_secondary(&mut self, i: usize, dt: f32, suspended: bool) {
        let c = &mut self.citizens[i];
        let mut frostbite = None;
        c.buffs.secondary_weather.retain_mut(|layer| {
            let active = &mut layer.active;
            if active.expired(dt) { return false; }
            if let Some(storm) = layer.storm {
                layer.cower = (layer.cower - dt).max(0.0);
                active.pulse -= dt;
                if active.pulse <= 0.0 {
                    active.pulse += storm.minutes * MINUTE;
                    if !suspended { frostbite = Some(storm); }
                }
            }
            if let Some(damage) = active.damage {
                active.pulse -= dt;
                if active.pulse <= 0.0 {
                    active.pulse += damage.minutes * MINUTE;
                    if !suspended && active.modifiers.kind == Kind::Hail {
                        let floor = (c.max_hp * damage.minimum).max(1.0);
                        if c.hp > floor { c.hp = (c.hp - c.max_hp * damage.amount).max(floor); }
                    }
                }
            }
            true
        });
        if let Some(storm) = frostbite && self.protection(&self.citizens[i]).cold < storm.immunity {
            self.try_frostbite(i, storm.wound);
        }
    }
}

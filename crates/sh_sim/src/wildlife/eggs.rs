use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::calendar::SIM_SECONDS_PER_HOUR as HOUR;
use crate::ecology::{CritterKind, LivestockKind};
use crate::{GameWorld, SimEvent};

//每只成年鸟在激活时确定一次产蛋周期，入栏、放归和读档保留同一计时器。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(super) struct EggClock {
    interval: f32,
    next: f32,
    paused: bool,
    cared_for: bool,
}

impl EggClock {
    //放归或营养不良会中止本轮产蛋，恢复后仍用这只鸟原来的周期。
    fn advance(&mut self, now: f32, paused: bool, cared_for: bool, multiplier: f32) -> bool {
        if paused {
            self.paused = true;
            self.cared_for = false;
            return false;
        }
        if self.paused {
            self.paused = false;
            self.next = now + self.interval;
        }
        if cared_for && !self.cared_for && self.next > now {
            self.next = now + (self.next - now) * multiplier;
        }
        self.cared_for = cared_for;
        if now < self.next { return false; }
        self.next += self.interval * if cared_for { multiplier } else { 1.0 };
        true
    }
}

impl GameWorld {
    //普通蛋与受精蛋是不同的物品。额外产出的受精蛋由玩家摆放后开始孵化。
    pub(crate) fn place_poyo_egg(&mut self, cell: glam::IVec3) {
        let index = self.spawn_critter(CritterKind::Grazing(LivestockKind::Poyo), cell);
        self.wild_critters[index].growth_left = LivestockKind::Poyo.pasture_definition(&self.resources).stages.growth_hours();
    }

    //波约鸟和鸵鸟在资源恢复时自行下蛋，巨鸭的同名配置位于实体数据而非组件。
    pub(super) fn step_eggs(&mut self) {
        let birds = self.wild_critters.iter().filter_map(|w| match w.kind {
            CritterKind::Ostrich => Some((w.id, w.pos, true, None, false)),
            CritterKind::Grazing(LivestockKind::Poyo) if !w.is_falling_poyo() && w.growth_left <= 0.0 =>
                Some((w.id, w.pos, false, None, w.pasture_visit.is_some_and(|v| v.released))),
            _ => None,
        });
        let mut layers: Vec<_> = birds.chain(self.livestock.iter().enumerate().filter_map(|(index, a)| {
            (a.kind == LivestockKind::Poyo && a.growth_left <= 0.0).then_some((a.id, a.pos, false, Some(index), false))
        })).collect();
        if layers.is_empty() {
            self.wildlife.eggs.clear();
            return;
        }
        layers.sort_unstable_by_key(|entry| entry.0);
        self.wildlife.eggs.retain(|id, _| layers.binary_search_by_key(id, |entry| entry.0).is_ok());
        let data = self.resources.vanilla.clone().expect("产蛋需要鸟类物种定义");
        let now = self.sim_time;
        for (id, point, large, index, released) in layers {
            let rule = if large { &data.animal_products.large_eggs } else { &data.animal_products.eggs };
            if !self.wildlife.eggs.contains_key(&id) {
                let interval = self.animal_renewal_hours(rule) * HOUR;
                self.wildlife.eggs.insert(id, EggClock { interval, next: now + interval, paused: false, cared_for: false });
            }
            let paused = released || index.is_some_and(|i| self.livestock[i].malnourished(&self.resources));
            let cared_for = index.is_some_and(|i| self.livestock[i].care_hours > 0.0);
            let clock = self.wildlife.eggs.get_mut(&id).unwrap();
            let ready = clock.advance(now, paused, cared_for, self.resources.herding.renewal_multiplier);
            if let Some(i) = index {
                let remaining = if paused { clock.interval } else { (clock.next - now).max(0.0) };
                self.livestock[i].renewal_left = remaining / HOUR;
            }
            if !ready { continue; }
            //只在产蛋时查一次围栏，走失但仍在册的鸟仍归原牧场，野鸟照常按落点判定。
            let owner = index.and_then(|i| self.pasture_zones.iter()
                .find(|p| p.id == self.livestock[i].pasture_id).map(|p| p.owner));
            let pos = Vec3::from_array(point);
            let cell = pos.floor().as_ivec3();
            crate::scheduler::place_owned_resource(self, rule.product.item, cell, None, owner);
            self.events.push(SimEvent::AnimalRenewed { pos });
            if let Some(extra) = &rule.product.extra {
                self.drop_animal_loot(owner, cell, extra);
            }
        }
    }
}

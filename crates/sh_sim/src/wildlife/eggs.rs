use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::calendar::SIM_SECONDS_PER_HOUR as HOUR;
use crate::ecology::{CritterKind, LivestockKind};
use crate::{GameWorld, SimEvent};

//鸟类和牧场按各自的产物定义结算，畜种也能直接指定固定周期。
#[derive(Clone, Copy)]
enum Output<'a> {
    Bird(&'a sh_assets::vanilla::animal_products::Renewal),
    Entity(&'a sh_assets::vanilla::animal_products::PastureProducts),
    Pasture((crate::ResourceId, u16)),
}

//每只成年鸟在激活时确定一次产蛋周期，入栏、放归和读档保留同一计时器。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(super) struct EggClock {
    interval: f32,
    next: f32,
    season_factor: f32,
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
    pub(crate) fn place_bird_egg(&mut self, owner: u8, uri: &str, cell: glam::IVec3) -> bool {
        let (bird, duration) = if uri == "stonehearth:poyo:egg" {
            let stages = &LivestockKind::Poyo.pasture_definition(&self.resources).stages;
            (CritterKind::Grazing(LivestockKind::Poyo), stages.growth_hours())
        } else {
            let Some(data) = &self.resources.vanilla else { return false };
            let family = &data.animal_products.ostrich_family;
            if self.resources.get(family.egg).uri != uri { return false; }
            (CritterKind::OstrichEgg(owner), Self::animal_interval(&mut self.rng_state, family.hatch, 1.0))
        };
        let index = self.spawn_critter(bird, cell);
        self.wild_critters[index].growth_left = duration;
        true
    }

    //野生和孵化成年的鸵鸟共用成年实体的产蛋规则，宠物和牧场按各自的定义结算。
    pub(super) fn step_eggs(&mut self) {
        let Some(data) = self.resources.vanilla.clone() else { return; };
        let products = &data.animal_products;
        let birds = self.wild_critters.iter().filter_map(|w| match w.kind {
            CritterKind::Ostrich => Some((w.id, w.pos, products.large_eggs.as_ref()?, None, false, None)),
            CritterKind::TownOstrich(owner) if w.growth_left == 0.0 =>
                Some((w.id, w.pos, products.large_eggs.as_ref()?, None, false, Some(owner))),
            CritterKind::ShopPet(kind, _) if kind == products.ostrich_family.pet && w.pet_of.is_some() =>
                Some((w.id, w.pos, &products.ostrich_family.pet_eggs, None, w.pet_malnourished(&self.resources),
                    self.pet_owner(w).map(|c| c.owner))),
            CritterKind::Grazing(LivestockKind::Poyo) if !w.is_falling_poyo() && w.growth_left <= 0.0 =>
                Some((w.id, w.pos, &products.eggs, None, w.pasture_visit.is_some_and(|v| v.released), None)),
            _ => None,
        });
        //模组畜种与鸟类共用暂停、关怀和存档时钟，按个体编号统一结算。
        let pasture = self.livestock.iter().enumerate().filter_map(|(index, a)| {
            if a.growth_left > 0.0 { return None; }
            let rule = if a.kind == LivestockKind::Poyo {
                Output::Bird(&products.eggs)
            } else {
                let fixed = a.kind.habitat(self).renewable?;
                let def = &data.ecology.pasture_animals[data.ecology.pasture_indices[a.kind.index()]];
                def.products.as_ref().map_or(Output::Pasture(fixed), Output::Entity)
            };
            Some((a.id, a.pos, rule, Some(index), false, None))
        });
        let mut layers: Vec<_> = birds.map(|(id, pos, rule, index, inactive, owner)|
            (id, pos, Output::Bird(rule), index, inactive, owner)).chain(pasture).collect();
        if layers.is_empty() {
            self.wildlife.eggs.clear();
            return;
        }
        layers.sort_unstable_by_key(|entry| entry.0);
        self.wildlife.eggs.retain(|id, _| layers.binary_search_by_key(id, |entry| entry.0).is_ok());
        let now = self.sim_time;
        for (id, point, rule, index, inactive, owner) in layers {
            let season_factor = match rule {
                Output::Entity(p) => p.seasons[self.season as usize],
                //野鸟按较长周期产蛋，入栏和放归时按剩余比例切换。
                Output::Bird(_) if owner.is_none() && index.is_none() => products.wild_egg_interval_multiplier,
                _ => 1.0,
            };
            if !self.wildlife.eggs.contains_key(&id) {
                let interval = match rule {
                    Output::Bird(rule) => self.animal_renewal_hours(rule),
                    Output::Entity(p) => self.animal_renewal_hours(&p.renewal),
                    Output::Pasture((_, hours)) => f32::from(hours),
                } * HOUR * season_factor;
                self.wildlife.eggs.insert(id, EggClock {
                    interval, next: now + interval, season_factor, paused: false, cared_for: false,
                });
            }
            let paused = inactive || index.is_some_and(|i| self.livestock[i].malnourished(&self.resources));
            let care = index.map(|i| &self.livestock[i]).filter(|a| a.care_hours > 0.0);
            let multiplier = care.map_or(1.0, |a| self.resources.herding.shepherd(a.improved_care).renewal_multiplier);
            let clock = self.wildlife.eggs.get_mut(&id).unwrap();
            //换季只折算尚未完成的时间，不重抽个体周期。
            if season_factor != clock.season_factor {
                let ratio = season_factor / clock.season_factor;
                clock.interval *= ratio;
                clock.next = now + (clock.next - now) * ratio;
                clock.season_factor = season_factor;
            }
            let ready = clock.advance(now, paused, care.is_some(), multiplier);
            if let Some(i) = index {
                let remaining = if paused { clock.interval } else { (clock.next - now).max(0.0) };
                self.livestock[i].renewal_left = remaining / HOUR;
            }
            if !ready { continue; }
            //只在产蛋时查一次围栏，走失但仍在册的鸟仍归原牧场，野鸟照常按落点判定。
            let owner = owner.or_else(|| index.and_then(|i| self.pasture_zones.iter()
                .find(|p| p.id == self.livestock[i].pasture_id).map(|p| p.owner)));
            let pos = Vec3::from_array(point);
            let cell = pos.floor().as_ivec3();
            let rate = index.map_or(1000, |i| self.livestock[i].kind.habitat(self).production);
            let rolls = self.animal_rolls(rate);
            if let Output::Entity(p) = rule
                && let Some(&species) = p.node_uri.as_ref().and_then(|uri| data.landmarks.gathering.get(uri))
                && let Some(owner) = owner {
                for _ in 0..rolls {
                    if self.place_gathering_node(Some(owner), species, cell).is_some() {
                        self.events.push(SimEvent::AnimalRenewed { pos });
                    }
                }
                continue;
            }
            let (item, extra) = match rule {
                Output::Bird(rule) => (Some(rule.product.item), rule.product.extra.as_ref()),
                Output::Entity(p) => ((!p.collect_node).then_some(p.renewal.product.item), p.renewal.product.extra.as_ref()),
                Output::Pasture((item, _)) => (Some(item), None),
            };
            if rolls > 0 { self.events.push(SimEvent::AnimalRenewed { pos }); }
            for _ in 0..rolls {
                if let Some(item) = item { crate::scheduler::place_owned_resource(self, item, cell, Default::default(), owner); }
                if let Some(extra) = extra {
                    self.drop_animal_loot(owner, cell, extra);
                }
            }
        }
    }
}

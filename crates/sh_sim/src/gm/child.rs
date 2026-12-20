use sh_assets::i18n as lang;
use crate::{BulletinKind, Citizen, GameWorld, WorkOrderFlags};
use glam::IVec3;
use serde::{Deserialize, Serialize};

//记录实际进食量、育幼物品品质和出生时抽出的成年属性。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Child {
    food: f32,
    pub(crate) hourly_loss: u8,
    care: [u8; 3],
    adult: [u8; 3],
}

impl GameWorld {
    //外族幼崽成年后继续使用出生王国的外观。
    pub fn birth_kingdom(&self, c: &Citizen) -> Option<u8> {
        self.town(c.owner).story.gm.foundlings.get(&c.id).copied()
            .or_else(|| self.players.iter().find(|p| p.player_id == c.owner)?.kingdom_profile)
    }

    //幼体有生活需求，可以进食和睡眠，成年前不能就业。
    pub fn is_child(&self, c: &Citizen) -> bool {
        self.town(c.owner).story.gm.children.contains_key(&c.id)
    }

    //奶瓶减半所需饱食量，进度随居民详情显示。
    pub fn child_growth(&self, c: &Citizen) -> Option<(f32, f32)> {
        let child = self.town(c.owner).story.gm.children.get(&c.id)?;
        let food = self.resources.vanilla.as_ref()?.kingdoms[self.birth_kingdom(c)? as usize].nursery.as_ref()?.food;
        Some((child.food, f32::from(food) / if child.care[1] > 0 { 2.0 } else { 1.0 }))
    }

    //首次扎营时补足远征队中缺少的本族居民，之后的伤亡不会再次触发。
    pub(super) fn check_founders(&mut self, owner: u8) {
        self.town_mut(owner).story.gm.founders_checked = true;
        let Some(profile) = self.kingdom_profile(owner) else { return };
        let min = usize::from(profile.minimum_founders);
        if min == 0 { return; }
        let race: crate::CitizenRace = profile.race.into();
        let count = self.citizens.iter().filter(|c| c.owner == owner && c.race == race).count();
        if count >= min { return; }
        let center = self.meal_camp_cell(owner);
        let mut positions = self.placement_cells(center, 20, 30);
        for _ in count..min {
            let Some((at, _)) = positions.find_map(|p| self.encounter_ground(p.x, p.z)) else {
                self.town_mut(owner).story.gm.founders_checked = false;
                break;
            };
            self.add_local_resident(owner, at.into());
            self.push_bulletin_for(owner, BulletinKind::Info, "i18n(sim.gm.people_coming_meet)".into(),
                "i18n(sim.gm.native_worker_found_new_camp)".into(), None, Vec::new());
            self.bulletins[0].focus_pos = Some(at);
        }
    }

    //沿用本族的姓名和特质抽取，在孵蛋台旁的第一处空格出生。
    pub(super) fn hatch_child(&mut self, owner: u8, cell: IVec3, basket: Option<u8>, hourly_loss: u8) -> bool {
        let Some((at, _)) = self.placement_cells(cell, 1, 2).find_map(|p| self.encounter_ground(p.x, p.z)) else { return false };
        let born = match basket {
            Some(slot) => self.add_foundling(owner, at.into(), slot),
            None => self.add_local_resident(owner, at.into()),
        };
        let Some(id) = born else { return false };
        let c = self.citizens.last_mut().unwrap();
        let adult = [c.mind, c.body, c.spirit];
        c.allowed_jobs = Some(Vec::new());
        c.work_orders = WorkOrderFlags { haul: false, mine: false, build: false, job: false };
        c.mind = 1;
        c.body = 1;
        c.spirit = 1;
        c.move_speed = crate::embark::RosterMember::move_speed_for_body(1);
        c.hp = 50.0;
        c.max_hp = 50.0;
        c.role = lang::tr("sim.gm.cubs").into();
        self.town_mut(owner).story.gm.children.insert(id, Child { food: 0.0, hourly_loss, adult, care: [0; 3] });
        self.refresh_player_summaries();
        true
    }

    //只在完整吃完一餐后增长。高级玩具、奶瓶和毯子分别改善智力、体魄和精神。
    pub(crate) fn grow_child(&mut self, i: usize, satisfaction: f32) {
        let c = &self.citizens[i];
        let (owner, id) = (c.owner, c.id);
        let Some(origin) = self.birth_kingdom(c) else { return };
        let Some(mut child) = self.town_mut(owner).story.gm.children.remove(&id) else { return };
        let data = self.resources.vanilla.clone().unwrap();
        let spec = data.kingdoms[origin as usize].nursery.as_ref().unwrap();
        let food = f32::from(spec.food);
        let supplies = spec.supplies.each_ref().map(|pair| pair.each_ref().map(|uri| self.resources.find(uri).unwrap()));
        for (slot, pair) in child.care.iter_mut().zip(supplies) {
            for level in (*slot as usize..2).rev() {
                if self.take_owned_item(owner, pair[level]).is_some() {
                    *slot = level as u8 + 1;
                    break;
                }
            }
        }
        child.food += satisfaction;
        if child.food <= food / if child.care[1] > 0 { 2.0 } else { 1.0 } {
            self.town_mut(owner).story.gm.children.insert(id, child);
            return;
        }
        if self.town(owner).story.gm.foundlings.contains_key(&id) {
            let tier = self.city_tier(owner).clamp(1, 3) as usize - 1;
            let merchant = spec.basket.as_ref().unwrap().merchants[tier].clone();
            let due = self.story_minute() + 1440;
            self.town_mut(owner).story.gm.helpers.insert(merchant, due);
        }
        let initial = child.adult;
        for (slot, value) in child.adult.iter_mut().enumerate() {
            if child.care[slot] != 2 { continue; }
            let (min, width) = if slot == 2 { (2, 7) } else { (1, 5) };
            for _ in 0..2 {
                let roll = min + (self.next_rand_u32() % width) as u8;
                if roll > *value { *value = roll; break; }
            }
        }
        let c = &mut self.citizens[i];
        [c.mind, c.body, c.spirit] = child.adult;
        let catalog = &data.traits_thoughts;
        let kingdom = &data.kingdoms[origin as usize];
        if let Some(rules) = &kingdom.customs {
            let key = &rules.founding[usize::from(kingdom.biome != self.biome)];
            crate::survival::add_defined_thought(c, catalog.get_thought(catalog.find_thought(key).unwrap()), 168.0);
        }
        if let Some(keys) = &spec.care_thoughts {
            for (slot, key) in keys.iter().enumerate() {
                if let Some(id) = catalog.find_thought(key) {
                    for _ in initial[slot]..child.adult[slot] {
                        crate::survival::add_defined_thought(c, catalog.get_thought(id), 24.0);
                    }
                }
            }
        }
        c.allowed_jobs = None;
        c.work_orders = WorkOrderFlags::default();
        c.role = c.job.label().to_owned();
        c.move_speed = crate::embark::RosterMember::move_speed_for_body(c.body);
        let name = c.name.clone();
        self.refresh_citizen_health(i);
        self.equipment_dirty = true;
        self.push_bulletin_for(owner, BulletinKind::Info, lang::message("sim.gm.growing_up", &[format_args!("{name}")]),
            "i18n(sim.gm.now_work_study)".into(), None, Vec::new());
        self.bulletins[0].zoom_to_citizen = Some(id);
    }
}

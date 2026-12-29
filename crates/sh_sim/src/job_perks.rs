use sh_assets::i18n::ExpectText as _;
use glam::Vec3;

use crate::animal_work::HerdAction;
use crate::ecology::{LivestockAnimal, LivestockKind, PastureVisit};
use crate::multiplayer::PlayerId;
use crate::world::GameWorld;

impl GameWorld {

    //统计本城已经安装的设备。
    pub fn refresh_town_caps(&mut self, owner: PlayerId) {
        let mut turret_count = 0u16;
        let mut trap_count = 0u16;
        for f in &self.furniture {
            if f.owner == owner && f.built && f.is_siege_gizmo() {
                if f.siege_is_turret {
                    turret_count = turret_count.saturating_add(1);
                } else {
                    trap_count = trap_count.saturating_add(1);
                }
            }
        }
        let t = self.town_mut(owner);
        t.turret_count = turret_count;
        t.trap_count = trap_count;
    }

    //地术师首次就职和复职共用同一套城镇配方。
    pub fn unlock_geomancer_helper_recipes(&mut self, owner: PlayerId) {
        let ids = self.resources.workshop_rules().settings.geomancer_unlocks.clone();
        self.unlock_recipes_for(owner, ids);
    }

    //两处剧情入口都可能授予泰坦护符，已学会的配方只登记一次。
    pub(crate) fn unlock_titan_wards(&mut self, owner: PlayerId) {
        let ids = self.resources.workshop_rules().settings.titan_ward_unlocks.clone();
        self.unlock_recipes_for(owner, ids);
    }

    //牧场面板选择尚未标记的成年个体，单只动物面板可撤销指令。
    pub(crate) fn mark_slaughter(&mut self, owner: PlayerId, pasture_id: u32, animal_id: u32) {
        if !self.pasture_zones.iter().any(|p| p.id == pasture_id && p.owner == owner) { return; }
        if let Some(a) = self.livestock.iter_mut().find(|a| a.pasture_id == pasture_id
            && if animal_id == 0 { a.can_slaughter(&self.resources) } else { a.id == animal_id && (a.can_slaughter(&self.resources) || a.slaughter_marked) }) {
            a.slaughter_marked = !a.slaughter_marked;
            self.job_requests[owner as usize].insert(crate::JobId::Shepherd);
            if a.slaughter_marked && !a.following() && !a.eating() {
                a.path.clear();
                a.moving = false;
            }
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }

    //牧羊人到达并完成动作后才结算产出。
    pub(crate) fn slaughter_pasture_animal(&mut self, owner: PlayerId, pasture_id: u32, animal_id: u32) -> bool {
        let Some(pz) = self.pasture_zones.iter().find(|z| z.id == pasture_id && z.owner == owner) else {
            return false;
        };
        let Some(kind) = pz.animal_kind else { return false };
        let Some(idx) = self.livestock.iter().position(|a| a.id == animal_id && a.pasture_id == pasture_id
            && a.growth_left <= 0.0 && !a.malnourished(&self.resources) && a.slaughter_marked) else { return false; };
        let data = self.resources.vanilla.clone().expect_text("sim.job_perks.rangeland_harvesting_requires_species_definition");
        let products = &data.animal_products;
        let rule = kind.habitat(self);
        let custom = rule.product.map(|item| sh_assets::vanilla::animal_products::Product { item, extra: None });
        let node = &data.ecology.pasture_animals[data.ecology.pasture_indices[kind.index()]].products;
        let product = match (node.as_ref().map(|p| &p.slaughter).or(custom.as_ref()), kind) {
            (Some(product), _) => product,
            (_, LivestockKind::Sheep) => &products.sheep,
            (_, LivestockKind::Poyo) => &products.poyo,
            (_, LivestockKind::Rabbit) => &products.rabbit,
            (_, LivestockKind::Custom(_)) => return false,
        };
        let animal = self.livestock.swap_remove(idx);
        let cell = Vec3::from_array(animal.pos).floor().as_ivec3();
        for _ in 0..self.animal_rolls(rule.production) {
            self.collect_animal_product(owner, cell, product);
        }
        self.request_job(owner, crate::JobId::Shepherd);
        self.ledger.mark_dirty();
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        true
    }

    //更换畜种或撤销围栏时先转入同类牧场，只有无处安置的动物才放归。
    pub fn release_pasture_livestock(&mut self, pasture_id: u32) {
        let Some(owner) = self.pasture_zones.iter().find(|p| p.id == pasture_id).map(|p| p.owner) else { return };
        //先取消旧围栏的领养、屠宰和送料，释放动物及物资预约。
        for i in 0..self.citizens.len() {
            let affected = match self.citizens[i].task {
                crate::CitizenTask::AnimalWork(work) => work.pasture == pasture_id,
                crate::CitizenTask::TendPasture { pasture_id: id, .. } => id == pasture_id,
                crate::CitizenTask::PetChat { pet_id } => self.livestock.iter()
                    .any(|a| a.id == pet_id && a.pasture_id == pasture_id),
                _ => false,
            };
            if affected { self.stop_work(i); }
        }
        self.rehome_livestock(owner, pasture_id);
        self.free_livestock(owner, |a| a.pasture_id == pasture_id);
    }

    //领队转职或永久离场时，只放归仍在其队伍里的动物。
    pub(crate) fn release_trailing_animals(&mut self, i: usize) {
        let (owner, who) = (self.citizens[i].owner, self.citizens[i].id);
        self.free_livestock(owner, |a| matches!(a.activity,
            HerdAction::Following(id) | HerdAction::AwaitingChange(id) if id == who));
    }

    //沿用动物编号和当前位置，原牧场腾出的名额可以立即补栏。
    fn free_livestock(&mut self, owner: PlayerId, release: impl Fn(&LivestockAnimal) -> bool) {
        let visit = PastureVisit::new(self, owner, true);
        let before = self.livestock.len();
        self.livestock.retain(|a| {
            if !release(a) { return true; }
            self.wild_critters.push(crate::ecology::WildCritter {
                pasture_visit: Some(visit),
                id: a.id,
                kind: crate::ecology::CritterKind::Grazing(a.kind),
                growth_left: a.growth_left,
                wool_left: if a.kind == LivestockKind::Sheep && a.growth_left == 0.0 {
                    a.renewal_left
                } else { 0.0 },
                pos: a.pos,
                yaw: a.yaw,
                wander_target: a.pos,
                pet_combat: None, pet_of: None, summoned_by: None,
                identity: None,
                pet: None,
                handler: None, lure: None, poultry: None, hunt: None, summon: None, escaping: false,
                idle_timer: 1.5,
                anim_time: a.anim_time,
                moving: false,
                path: Default::default(),
            });
            false
        });
        if self.livestock.len() != before {
            self.request_job(owner, crate::JobId::Shepherd);
            self.ledger.mark_dirty();
        }
    }
}

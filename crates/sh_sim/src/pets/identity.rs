use sh_assets::i18n::ExpectText as _;
use crate::{Citizen, CritterKind, GameWorld, WildCritter};

use super::pet_profile;

//放生时保留名字和离场时间，不再运行宠物的跟随、进食和对话。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct PetIdentity {
    name: String,
    release_at: Option<f32>,
}

impl WildCritter {
    //只在认主时生成一次，之后改名、保存与同步均沿用同一记录。
    pub fn pet_name(&self) -> Option<&str> {
        self.identity.as_ref().map(|p| p.name.as_str())
    }

    //放生宠物、放归牲畜和城外引种共用空闲离场流程。
    pub fn release_at(&self) -> Option<f32> {
        self.pasture_visit.map(|v| v.expires_at).or_else(|| self.identity.as_ref().and_then(|p| p.release_at))
    }
}

impl GameWorld {
    //主人在城外执行限时委托期间仍保留宠物归属。
    pub fn pet_owner(&self, animal: &WildCritter) -> Option<&Citizen> {
        let id = animal.pet_of?;
        self.citizens.iter().chain(self.away_citizens()).find(|c| c.id == id)
    }

    //王国通用名字与物种专用名字合并抽取，每个条目的权重相同。
    pub(crate) fn name_pet(&mut self, kind: CritterKind, who: u32) -> Box<PetIdentity> {
        let owner = self.citizens.iter().find(|c| c.id == who).expect_text("sim.pets.hearthlings_must_city_when_they").owner;
        let roll = self.next_rand_u32() as usize;
        let species = &pet_profile(kind, &self.resources).species;
        let data = self.resources.vanilla.as_ref().expect_text("sim.pets.name_pet_requires_definition_kingdom");
        let names = &data.ecology.kingdoms[self.player_kingdom(owner) as usize].pet_names;
        let common = &names["default"];
        let specific = names.get(species).map(Vec::as_slice).unwrap_or_default();
        let index = roll % (common.len() + specific.len());
        let name = if index < common.len() { &common[index] } else { &specific[index - common.len()] };
        Box::new(PetIdentity { name: name.clone(), release_at: None })
    }

    //服务端按当前归属复核请求，已放生的动物不能再改名。
    pub(crate) fn rename_pet(&mut self, owner: u8, animal: u32, name: &str) {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 40 || name.chars().any(char::is_control) { return; }
        let Some(i) = self.wild_critters.iter().position(|w| w.id == animal) else { return };
        if !self.pet_owner(&self.wild_critters[i]).is_some_and(|c| c.owner == owner) { return; }
        if let Some(identity) = self.wild_critters[i].identity.as_mut() {
            name.clone_into(&mut identity.name);
        }
    }

    //只有本城可放生。特质伴宠离开时同步移除主人身上的特质，包括暂时外派的居民。
    pub(crate) fn release_pet(&mut self, owner: u8, animal: u32) {
        let Some(wi) = self.wild_critters.iter().position(|w| w.id == animal) else { return };
        let w = &self.wild_critters[wi];
        let (Some(who), Some(pet)) = (w.pet_of, w.pet) else { return };
        let away = self.campaigns.active_quests.iter_mut().flat_map(|quest| match &mut quest.objective {
            crate::quests::QuestObjective::DispatchTimer { volunteers, .. } => volunteers.as_mut_slice(),
            _ => &mut [],
        });
        let Some(c) = self.citizens.iter_mut().chain(away).find(|c| c.id == who && c.owner == owner) else { return };
        if pet.companion {
            c.traits.retain(|t| *t != crate::embark::TraitId::AnimalCompanion);
            c.extra_traits.retain(|uri| uri != "stonehearth:traits:animal_companion");
            c.refresh_trait_effects(&self.resources);
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
        self.stop_pet_duties(wi);
    }

    //主动放生和主人永久离场共用清理流程，先通知还在互动的居民。
    pub(super) fn stop_pet_duties(&mut self, wi: usize) {
        let w = &self.wild_critters[wi];
        if let Some(pet) = w.pet { self.cancel_pet_chat(w.id, pet.action); }
        let hours = self.resources.vanilla.as_ref().expect_text("sim.pets.release_requires_animal_definition").animal_products.release_hours;
        let w = &mut self.wild_critters[wi];
        if let Some(identity) = w.identity.as_mut() {
            identity.release_at = Some(self.sim_time + hours * crate::calendar::SIM_SECONDS_PER_HOUR);
        }
        w.pet_of = None;
        w.pet = None;
        w.path.clear();
        w.moving = false;
        w.idle_timer = 0.0;
    }
}

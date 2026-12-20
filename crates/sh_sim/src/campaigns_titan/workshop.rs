use sh_assets::i18n::ExpectText as _;
use serde::{Deserialize, Serialize};

use super::HOUR;
use crate::{Citizen, GameWorld};

//拒绝派人时记录氏族自主建造的送达时间。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub enum TitanWorkshop {
    #[default]
    Locked,
    Working { returns_at: f32, declined: bool },
    AwaitingGift,
    Delivered,
}

impl GameWorld {
    //派遣前中断当前任务，释放预约并把手头和背包中的货物留在本城。
    pub(crate) fn take_amberstone_volunteer(&mut self, index: usize) -> Citizen {
        let id = self.citizens[index].id;
        crate::scheduler::interrupt_citizen_task(self, index, false);
        crate::survival_tasks::release_citizen_personal_locks(self, id);
        crate::survival_tasks::drop_held_item_now(self, index);
        let mut citizen = self.citizens.remove(index);
        self.release_unstaffed_batches(citizen.owner, citizen.job);
        let cell = citizen.cell_pos();
        for item in citizen.backpack.drain(..) {
            crate::scheduler::drop_carried_for(self, cell, item, Some(citizen.owner));
        }
        self.events.push(crate::SimEvent::CitizenDispatch { pos: citizen.pos });
        citizen.conversation = None;
        citizen
    }

    //派遣归来的访学与心情分别计时，委托经验不再追加好奇心。
    pub(crate) fn return_amberstone_volunteer(&mut self, mut citizen: Citizen, mission: crate::ClanDispatch) {
        if let Some((_, arrival)) = self.town_arrival(citizen.owner) {
            citizen.pos = arrival;
            citizen.home_cell = citizen.cell_pos();
        }
        citizen.path.clear();
        citizen.refresh_trait_effects(&self.resources);
        let stamina = self.job_benefits(&citizen).battle.stamina;
        citizen.sync_shrine(self.shrine_blessing(citizen.owner), &self.resources, stamina);
        self.events.push(crate::SimEvent::CitizenDispatch { pos: citizen.pos });
        let xp = if let crate::ClanDispatch::Mod { xp, .. } = mission {
            xp
        } else {
            let rules = self.resources.vanilla.as_ref().expect_text("sim.campaigns_titan.homecoming_requires_definition_clan");
            let task = mission.definition(self, citizen.owner);
            let thought = rules.traits_thoughts.get_thought(task.thought);
            citizen.buffs.apply(crate::buffs::BuffKind::AmberstoneVisit, rules.amberstone.visit.hours * HOUR, 0);
            crate::survival::add_defined_thought(&mut citizen, thought, thought.duration_hours.expect_text("sim.campaigns_titan.we_ve_checked_our_homecoming"));
            task.xp
        };
        let (owner, job) = (citizen.owner, citizen.job);
        self.introduce_crafter(&mut citizen);
        self.citizens.push(citizen);
        if job.is_crafter(&self.resources) { self.reconsider_workshop(owner, job); }
        self.reconsider_zone_work(owner, job);
        if xp > 0 { self.award_experience(self.citizens.len() - 1, xp as f32, false); }
    }

    //未派员时，氏族自行完工，两条对话分支分别等待八至十天、十八至二十天。
    pub(crate) fn delay_titan_workshop(&mut self, owner: u8, declined: bool) {
        let days = if declined { 18.0 } else { 8.0 } + self.next_rand_f32() * 2.0;
        self.towns[owner as usize].story.titan.workshop = TitanWorkshop::Working { returns_at: self.sim_time + days * 24.0 * HOUR, declined };
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //没有外派居民时使用独立的送达时间。
    pub(super) fn step_titan_workshop(&mut self, owner: u8) {
        let TitanWorkshop::Working { returns_at, declined } = self.towns[owner as usize].story.titan.workshop else { return };
        if self.sim_time < returns_at { return; }
        let entry = if declined { "50_titan_finished_weapon_despite_declining" } else { "50_titan_finished_weapon_without_help" };
        self.deliver_titan_workshop(owner, entry, "i18n(sim.campaigns_titan.clan_craftsmen_have_completed_their)");
    }

    //等待确认时停止计时，确保一件谢礼只生成一次。
    pub(crate) fn deliver_titan_workshop(&mut self, owner: u8, entry: &str, message: &str) {
        self.towns[owner as usize].story.titan.workshop = TitanWorkshop::AwaitingGift;
        self.offer_clan_gift(owner, 238, entry, "i18n(sim.campaigns_titan.amber_stone_finished)", message);
    }
}

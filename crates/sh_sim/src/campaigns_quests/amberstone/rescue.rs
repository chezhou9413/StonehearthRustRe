use sh_assets::i18n as lang;
use super::{BulletinKind, GameWorld, HOUR, P_BUNNY_ENVOY, State};
use crate::{GameModeKind, MonsterKind};
use crate::campaigns_step::EVT_AMBERSTONE_CANCEL;

const CRYSTAL: &str = "stonehearth:amberstone:charging_pedestal";

impl GameWorld {
    //关闭残留的充能放弃公告，避免重复确认。
    fn resolve_charging_cancel_bulletins(&mut self, owner: u8) {
        for b in &mut self.bulletins {
            if b.recipient == Some(owner) && b.ref_id == Some(EVT_AMBERSTONE_CANCEL) {
                b.resolved = true;
            }
        }
    }

    //核查充能基座是否仍在已放置家具、本城库存、居民随身或敌方战利品中。
    fn has_crystal(&self, owner: u8, id: sh_assets::defs::ResourceId) -> bool {
        self.furniture.iter().any(|f| f.owner == owner && (f.uri == CRYSTAL
            || f.storage.as_ref().is_some_and(|s| s.items.iter().any(|it| it.resource_id() == id))))
            || self.dropped_items.iter().any(|d| d.kind == id && (self.drop_owner(d) == Some(owner)
                || d.camp_loot.is_some_and(|loot| loot.stolen_from == Some(owner))))
            || self.citizens.iter().any(|c| c.owner == owner
                && (c.carrying == Some(id) || c.packed_items().any(|it| it.resource_id() == id)))
            || self.hostiles.iter().any(|m| m.target_town == Some(owner) && m.carried_loot.is_some_and(|it| it.resource_id() == id))
            || self.enemy_camps.iter().any(|c| c.owner == owner && c.stolen_loot.iter().any(|it| it.resource_id() == id))
    }

    //生成本次追逐的四名追兵，只有同一波次的狗头人参与完成判定。
    pub(super) fn start_pursuit(&mut self, owner: u8) -> bool {
        if self.towns[owner as usize].story.amberstone == State::Pursuit {
            return false;
        }
        let Some(where_from) = self.raid_origin(owner, 60.0) else {
            self.push_bulletin_for(owner, BulletinKind::Info, "i18n(sim.campaigns_quests.scouts_didn_t_arrive)".into(),
                "i18n(sim.campaigns_quests.roads_town_still_choice_give)".into(), None, Vec::new());
            return false;
        };
        let group = [MonsterKind::Wolf, MonsterKind::Wolf, MonsterKind::KoboldArcher, MonsterKind::KoboldArcher];
        let wave = self.spawn_town_squad(Some(owner), where_from, &group, group.len());
        self.towns[owner as usize].story.amberstone_progress.pursuit_wave = wave;
        self.towns[owner as usize].story.amberstone = State::Pursuit;
        self.clan_message(owner, BulletinKind::Alert, "i18n(sim.campaigns_quests.stop_pursuits)",
            "i18n(sim.campaigns_quests.two_them_come_town_two)",
            P_BUNNY_ENVOY, None, Vec::new(), Some(where_from));
        true
    }

    //消灭追兵和上交药品共用回礼。
    pub(super) fn step_pursuit(&mut self, owner: u8) {
        let wave = self.towns[owner as usize].story.amberstone_progress.pursuit_wave;
        if self.hostiles.iter().any(|m| m.wave_id == wave && m.hp > 0.0 && m.kind == MonsterKind::KoboldArcher) { return; }
        self.clan_thanks(owner, super::Request::Pursuit);
    }

    //确认回礼后收走已放置或已收起入库的充能基座，解除阻挡。
    pub(super) fn reclaim_crystal(&mut self, owner: u8) {
        if let Some(index) = self.furniture.iter().position(|f| f.owner == owner && f.uri == CRYSTAL) {
            self.remove_furniture_raw(index);
            self.ledger.mark_dirty();
            return;
        }
        if let Some(id) = self.resources.find(CRYSTAL) && self.take_owned_item(owner, id).is_some() {
            self.ledger.mark_dirty();
        }
    }

    //充能基座落地后才会积蓄能量，夜袭最早在接受委托十六小时后的一点钟发生。
    pub(super) fn start_charging(&mut self, owner: u8) -> bool {
        if self.towns[owner as usize].story.amberstone == State::Charging {
            return false;
        }
        let Some(id) = self.resources.find(CRYSTAL) else {
            log::error!("{}", lang::tr("sim.campaigns_quests.capable_base_registered_unable_start"));
            return false;
        };
        if !self.has_crystal(owner, id) {
            self.clan_gift(owner, CRYSTAL, 1);
        }
        let until = 16.0 + (1.0 - self.calendar.hour - 16.0).rem_euclid(24.0);
        let p = &mut self.towns[owner as usize].story.amberstone_progress;
        p.charge = 0;
        p.ready_at = self.sim_time + HOUR;
        p.night_raid = self.sim_time + until * HOUR;
        self.towns[owner as usize].story.amberstone = State::Charging;
        self.clan_message(owner, BulletinKind::Quest, "i18n(sim.campaigns_quests.protect_power_base)",
            "i18n(sim.campaigns_quests.sets_energy_base_field_add)",
            P_BUNNY_ENVOY, Some(EVT_AMBERSTONE_CANCEL), vec!["i18n(sim.campaigns_quests.give_up_commission)".into()], Some(self.player_camp(owner).to_array()));
        true
    }

    //放弃后关闭取消入口并继续推进其他氏族事务。
    pub(crate) fn cancel_charging(&mut self, owner: u8) -> bool {
        if self.towns[owner as usize].story.amberstone != State::Charging { return false; }
        self.resolve_charging_cancel_bulletins(owner);
        self.wait_for_clan(owner, 22.0, 28.0);
        true
    }

    //夜袭按实际在场的基座判定，基座彻底丢失时结束本次委托，和平难度保留委托和回礼。
    pub(super) fn step_charging(&mut self, owner: u8) {
        let progress = &self.towns[owner as usize].story.amberstone_progress;
        let tick = self.sim_time >= progress.ready_at;
        let raid = self.sim_time >= progress.night_raid;
        if !tick && !raid { return; }
        if tick { self.towns[owner as usize].story.amberstone_progress.ready_at += HOUR; }
        if raid { self.towns[owner as usize].story.amberstone_progress.night_raid += 24.0 * HOUR; }
        if !self.furniture.iter().any(|f| f.owner == owner && f.built && !f.should_restock && f.uri == CRYSTAL) {
            if tick && self.resources.find(CRYSTAL).is_some_and(|id| !self.has_crystal(owner, id)) {
                self.resolve_charging_cancel_bulletins(owner);
                self.clan_note(owner, "i18n(sim.campaigns_quests.capable_commission_interruption)",
                    "i18n(sim.campaigns_quests.power_base_gone_mission_over)", P_BUNNY_ENVOY);
                self.wait_for_clan(owner, 22.0, 28.0);
            }
            return;
        }
        if tick { self.towns[owner as usize].story.amberstone_progress.charge += 2; }
        if self.towns[owner as usize].story.amberstone_progress.charge >= 70 {
            self.resolve_charging_cancel_bulletins(owner);
            self.clan_thanks(owner, super::Request::Crystal);
        } else if raid && self.game_mode != GameModeKind::Peaceful {
            let distance = 50.0 + self.next_rand_f32() * 200.0;
            if let Some(origin) = self.raid_origin(owner, distance) {
                let n = 2 + self.next_rand_u32() as usize % 2;
                self.spawn_town_squad(Some(owner), origin, &[MonsterKind::Wolf], n);
                self.clan_message(owner, BulletinKind::Alert, "i18n(sim.campaigns_quests.wolves_attracted_crystals)",
                    &lang::message("sim.campaigns_quests.wolf_approached_town_light", &[format_args!("{n}")]), P_BUNNY_ENVOY, None, Vec::new(), Some(origin));
            }
        }
    }
}

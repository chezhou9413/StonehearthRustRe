use super::{BulletinKind, GameWorld, HOUR, P_BUNNY_ENVOY, State};
use crate::{GameModeKind, MonsterKind};
use crate::campaigns_step::EVT_AMBERSTONE_CANCEL;

const CRYSTAL: &str = "stonehearth:amberstone:charging_pedestal";

impl GameWorld {
    //关闭残留的充能放弃公告，避免重复确认。
    fn resolve_charging_cancel_bulletins(&mut self) {
        for b in &mut self.bulletins {
            if b.kind == BulletinKind::Quest && b.ref_id == Some(EVT_AMBERSTONE_CANCEL) {
                b.resolved = true;
            }
        }
    }

    //核查充能基座是否仍在已放置家具、本城库存、居民随身或敌方战利品中。
    fn has_crystal(&self, id: sh_assets::defs::ResourceId) -> bool {
        self.furniture.iter().any(|f| f.owner == 0 && (f.uri == CRYSTAL
            || f.storage.as_ref().is_some_and(|s| s.items.iter().any(|it| it.resource_id() == id))))
            || self.dropped_items.iter().any(|d| d.kind == id && self.drop_owner(d) == 0)
            || self.citizens.iter().any(|c| c.owner == 0
                && (c.carrying == Some(id) || c.packed_items().any(|it| it.resource_id() == id)))
            || self.hostiles.iter().any(|m| m.carried_loot.is_some_and(|it| it.resource_id() == id))
            || self.enemy_camps.iter().any(|c| c.stolen_loot.iter().any(|it| it.resource_id() == id))
    }

    //生成本次追逐的四名追兵，只有同一波次的狗头人参与完成判定。
    pub(super) fn start_pursuit(&mut self) -> bool {
        if self.campaigns.amberstone == State::Pursuit {
            return false;
        }
        let Some(where_from) = self.raid_origin(0, 60.0) else {
            self.push_bulletin(BulletinKind::Info, "追兵未能抵达".into(),
                "没有通往城镇的道路，仍可选择赠送药物。".into(), None, Vec::new());
            return false;
        };
        let group = [MonsterKind::Wolf, MonsterKind::Wolf, MonsterKind::KoboldArcher, MonsterKind::KoboldArcher];
        let wave = self.spawn_town_squad(Some(0), where_from, &group, group.len());
        self.campaigns.amberstone_progress.pursuit_wave = wave;
        self.campaigns.amberstone = State::Pursuit;
        self.clan_message(BulletinKind::Alert, "阻拦追兵",
            "两名狗头人带着两匹狼接近城镇，赶走狗头人就能保护逃亡者。",
            P_BUNNY_ENVOY, None, Vec::new(), Some(where_from));
        true
    }

    //消灭追兵和上交药品共用原版回礼。
    pub(super) fn step_pursuit(&mut self) {
        let wave = self.campaigns.amberstone_progress.pursuit_wave;
        if self.hostiles.iter().any(|m| m.wave_id == wave && m.hp > 0.0 && m.kind == MonsterKind::KoboldArcher) { return; }
        self.clan_thanks(super::Request::Pursuit);
    }

    //确认回礼后收走已放置或已收起入库的充能基座，解除阻挡。
    pub(super) fn reclaim_crystal(&mut self) {
        if let Some(index) = self.furniture.iter().position(|f| f.owner == 0 && f.uri == CRYSTAL) {
            self.remove_furniture_raw(index);
            self.ledger.mark_dirty();
            return;
        }
        if let Some(id) = self.resources.find(CRYSTAL) && self.take_owned_item(0, id).is_some() {
            self.ledger.mark_dirty();
        }
    }

    //充能基座落地后才会积蓄能量，夜袭最早在接受委托十六小时后的一点钟发生。
    pub(super) fn start_charging(&mut self) -> bool {
        if self.campaigns.amberstone == State::Charging {
            return false;
        }
        let Some(id) = self.resources.find(CRYSTAL) else {
            log::error!("充能基座未登记，无法开始委托");
            return false;
        };
        if !self.has_crystal(id) {
            self.clan_gift(CRYSTAL, 1);
        }
        let until = 16.0 + (1.0 - self.calendar.hour - 16.0).rem_euclid(24.0);
        let p = &mut self.campaigns.amberstone_progress;
        p.charge = 0;
        p.ready_at = self.sim_time + HOUR;
        p.night_raid = self.sim_time + until * HOUR;
        self.campaigns.amberstone = State::Charging;
        self.clan_message(BulletinKind::Quest, "守护充能基座",
            "从物品栏安放充能基座。落地后每小时增加 2 点，达到 70 点时氏族会取回基座。收起期间暂停充能。",
            P_BUNNY_ENVOY, Some(EVT_AMBERSTONE_CANCEL), vec!["放弃这次委托".into()], Some(self.camp_center.to_array()));
        true
    }

    //放弃后关闭取消入口并继续推进其他氏族事务。
    pub(crate) fn cancel_charging(&mut self) -> bool {
        if self.campaigns.amberstone != State::Charging { return false; }
        self.resolve_charging_cancel_bulletins();
        self.wait_for_clan(22.0, 28.0);
        true
    }

    //夜袭按实际在场的基座判定，基座彻底丢失时结束本次委托，和平难度保留委托和回礼。
    pub(super) fn step_charging(&mut self) {
        let progress = &self.campaigns.amberstone_progress;
        let tick = self.sim_time >= progress.ready_at;
        let raid = self.sim_time >= progress.night_raid;
        if !tick && !raid { return; }
        if tick { self.campaigns.amberstone_progress.ready_at += HOUR; }
        if raid { self.campaigns.amberstone_progress.night_raid += 24.0 * HOUR; }
        if !self.furniture.iter().any(|f| f.owner == 0 && f.built && !f.should_restock && f.uri == CRYSTAL) {
            if tick && self.resources.find(CRYSTAL).is_some_and(|id| !self.has_crystal(id)) {
                self.resolve_charging_cancel_bulletins();
                self.clan_note("充能委托中断",
                    "充能基座已不知所踪，本次充能委托结束。", P_BUNNY_ENVOY);
                self.wait_for_clan(22.0, 28.0);
            }
            return;
        }
        if tick { self.campaigns.amberstone_progress.charge += 2; }
        if self.campaigns.amberstone_progress.charge >= 70 {
            self.resolve_charging_cancel_bulletins();
            self.clan_thanks(super::Request::Crystal);
        } else if raid && self.game_mode != GameModeKind::Peaceful {
            let distance = 50.0 + self.next_rand_f32() * 200.0;
            if let Some(origin) = self.raid_origin(0, distance) {
                let n = 2 + self.next_rand_u32() as usize % 2;
                self.spawn_town_squad(Some(0), origin, &[MonsterKind::Wolf], n);
                self.clan_message(BulletinKind::Alert, "狼群被水晶吸引",
                    &format!("{n} 匹狼循着亮光接近了城镇。"), P_BUNNY_ENVOY, None, Vec::new(), Some(origin));
            }
        }
    }
}

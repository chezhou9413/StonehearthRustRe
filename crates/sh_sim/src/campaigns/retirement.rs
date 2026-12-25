use sh_assets::i18n::ExpectText as _;
use crate::{CampKind, CitizenTask, GameWorld, QuestObjective};

impl crate::TownState {
    //生成器和等待节点保留离线时剩余的时间，已在地图上的单位、天气和庆典继续模拟。
    pub(crate) fn resume_story(&mut self, now: f32, hour: f32, elapsed: f32) {
        if let Some((_, due)) = &mut self.town_step { *due += elapsed; }
        if let Some(due) = &mut self.town_progression.reembark_hour {
            *due += elapsed / crate::calendar::SIM_SECONDS_PER_HOUR;
        }
        self.story.tribute.resume(elapsed);
        self.story.khan.resume(elapsed);
        self.story.visits.resume(elapsed);
        self.story.wild.resume(now, elapsed);
        self.story.amberstone_progress.resume(self.story.amberstone, now, hour, elapsed);
        if let crate::campaigns_titan::TitanWorkshop::Working { returns_at, .. } = &mut self.story.titan.workshop {
            *returns_at += elapsed;
        }
    }
}

impl GameWorld {
    //王国的等待节点在掉线时暂停。地图上的战斗、移动和已经启动的特效仍照常推进。
    pub(crate) fn story_hour(&self, owner: u8) -> f32 {
        let now = self.calendar.total_day() as f32 * 24.0 + self.calendar.hour;
        let elapsed = self.town(owner).story.suspended_at.map_or(0.0, |at| self.sim_time - at);
        now - elapsed / crate::calendar::SIM_SECONDS_PER_HOUR
    }

    //永久移除玩家前收回该城镇的剧情实体。普通掉线保留进度，重连后继续。
    pub(crate) fn retire_town_story(&mut self, owner: u8, transfer: bool) {
        for link in self.mod_state.maps.extract_if(.., |link| link.owner == owner) {
            let crew = self.campaigns.expeditions.unmount(link.map).expect("模组地图必须持有外派队伍");
            self.mod_state.text.remove(&link.state_key());
            if transfer { self.citizens.extend(crew); }
        }
        self.remove_town_herds(owner);
        self.cancel_titan_crisis(owner);
        let visits = &self.towns[owner as usize].story.visits;
        if let Some(gate) = visits.dragon_gate() { gate.set_gate(&mut self.terrain, false); }
        self.wild_critters.retain(|w| !visits.has_cat(w.id));
        self.campaigns.ceremonies.retain(|c| c.owner != owner);
        self.campaigns.raiders.retain(|raid| raid.band.owner != owner);
        self.campaigns.raid_searches.retain(|raid| raid.owner != owner);
        for q in self.campaigns.active_quests.extract_if(.., |q| q.owner == owner) {
            //转让时外派居民一并转入接收方，提前返乡不发放未完成的委托奖励。
            if let QuestObjective::DispatchTimer { map, .. } = q.objective {
                let crew = self.campaigns.expeditions.unmount(map).expect("外派任务必须持有队伍");
                if transfer { self.citizens.extend(crew); }
            }
        }
        if transfer {
            for c in self.citizens.iter_mut().filter(|c| c.owner == owner) {
                if matches!(c.task, CitizenTask::VictoryParty { .. }) {
                    c.task = CitizenTask::Idle;
                    c.path.clear();
                }
            }
        }
        let mut cargo = Vec::new();
        for h in self.hostiles.extract_if(.., |h| h.target_town == Some(owner)) {
            self.enemy_memory.remove(&h.id);
            if let Some(item) = h.carried_loot { cargo.push((h.pos, item)); }
        }
        let data = self.resources.vanilla.as_ref().expect_text("sim.campaigns.battle_clean_up_requires_definition");
        for c in self.enemy_camps.extract_if(.., |c| c.owner == owner) {
            if c.has_layout() { c.sync_layout(&mut self.terrain, data, None, false); }
            cargo.extend(c.stolen_loot.into_iter().map(|item| (c.center, item)));
        }
        self.campaigns.crypt_ruins.retain_mut(|c| {
            if c.owner != owner { return true; }
            if matches!(c.kind, CampKind::Ruin(_)) {
                c.owner = 0;
                return true;
            }
            c.sync_layout(&mut self.terrain, data, None, false);
            false
        });
        if transfer {
            for (pos, item) in cargo {
                let cell = glam::Vec3::from_array(pos).floor().as_ivec3();
                crate::scheduler::drop_carried_for(self, cell, item, Some(0));
            }
        }
        self.topology.ensure_fresh(&mut self.terrain);
        self.mod_state.actions.retain(|a| a.0 != owner);
        self.mod_state.stories.retain(|s| s.0 != owner);
        self.mod_state.notices.retain(|e| e.owner != owner);
        self.mod_state.component_events.retain(|e| e.owner != owner);
        self.mod_state.timers.retain(|_, timers| {
            timers.retain(|t| t.owner != owner);
            !timers.is_empty()
        });
    }
}

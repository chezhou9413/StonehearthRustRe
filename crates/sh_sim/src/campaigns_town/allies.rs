use crate::{Citizen, GameWorld, SimEvent};
use glam::{IVec3, Vec3};
use sh_assets::settlement_events::Settler;
use sh_assets::vanilla::kingdoms::Allies;

impl GameWorld {
    //临时援军在城内照常工作和战斗，不占入籍名额，也不能参加再出发。
    pub fn is_temporary_ally(&self, c: &Citizen) -> bool {
        self.town(c.owner).story.gm.allies.iter().flatten().any(|(_, ids)| ids.contains(&c.id))
    }

    //核对已祝福的实物，移走或拆除神龛期间不能召唤。
    fn ally_shrine(&self, owner: u8) -> Option<(&Allies, IVec3)> {
        let path = self.town(owner).town_progression.tier3_shrine?;
        let spec = self.town_campaign(owner)?.allies[path as usize].as_ref()?;
        let shrine = self.trial_monument(owner, &self.town_trial(owner, 3, path).new_facility_uri)?;
        Some((spec, shrine.cell))
    }

    //城镇按钮与服务端使用同一游戏时钟。
    pub(crate) fn story_minute(&self) -> u64 {
        u64::from(self.calendar.total_day()) * 1440 + (self.calendar.hour * 60.0) as u64
    }

    //两组盟友可同时在场，各自到时撤离。
    pub fn ally_cooldown(&self, owner: u8, workers: bool) -> Option<u64> {
        self.ally_shrine(owner)?;
        Some(self.town(owner).story.gm.allies[workers as usize].as_ref()
            .map_or(0, |(until, _)| until.saturating_sub(self.story_minute())))
    }

    //先找齐可站立位置，避免地形阻塞时消耗一整轮召唤。
    pub(crate) fn summon_allies(&mut self, owner: u8, workers: bool) {
        let group = workers as usize;
        if self.town(owner).story.gm.allies[group].is_some() { return; }
        let Some((spec, center)) = self.ally_shrine(owner) else { return };
        let spec = spec.clone();
        let points: Vec<_> = self.placement_cells(center, 3, 5)
            .filter_map(|p| self.encounter_ground(p.x, p.z).map(|(pos, _)| Vec3::from_array(pos)))
            .take(spec.count as usize).collect();
        if points.len() != spec.count as usize { return; }
        let pool = &spec.groups[group];
        let total = pool.iter().map(|entry| u32::from(entry.weight)).sum::<u32>();
        let mut ids = Vec::with_capacity(points.len());
        for pos in points {
            let mut roll = self.next_rand_u32() % total;
            let pick = pool.iter().find(|entry| {
                if roll < u32::from(entry.weight) { return true; }
                roll -= u32::from(entry.weight);
                false
            }).unwrap();
            let job = pick.jobs[self.next_rand_u32() as usize % pick.jobs.len()].clone();
            let mut allowed_jobs = vec!["stonehearth:jobs:worker".to_owned()];
            let level = if job == allowed_jobs[0] { 1 } else {
                allowed_jobs.push(job.clone());
                2 + (self.next_rand_u32() % 5) as u8
            };
            let ally = Settler {
                name: "i18n(sim.campaigns_town.ally)".into(), job, level, race: pick.race.clone(), female: self.next_rand_u32() % 2 == 0,
                allowed_jobs, equipment: Vec::new(), attributes: None, traits: Vec::new(), companion: None,
            };
            if let Some(id) = self.create_story_settler(owner, &ally, Some(pos)) { ids.push(id); }
        }
        let until = self.story_minute() + u64::from(spec.minutes);
        self.town_mut(owner).story.gm.allies[group] = Some((until, ids));
        self.refresh_player_summaries();
    }

    //先中止任务并归还物品，再解除床位、巡逻和生产预约。
    pub(crate) fn step_allies(&mut self, owner: u8, now: u64) {
        for group in 0..2 {
            let slot = &mut self.town_mut(owner).story.gm.allies[group];
            if slot.as_ref().is_none_or(|(until, _)| *until > now) { continue; }
            let (_, ids) = slot.take().unwrap();
            for id in ids {
                let Some(i) = self.citizens.iter().position(|c| c.id == id && c.owner == owner) else { continue };
                self.release_cargo(i);
                self.finish_personal_order(i);
                self.return_personal_gear(i);
                let c = self.citizens.remove(i);
                self.cleanup_departed_citizen(owner, id, c.job);
                self.events.push(SimEvent::TravelerDeparted { pos: c.pos });
            }
            self.ledger.mark_dirty();
            self.refresh_town_caps(owner);
            self.refresh_player_summaries();
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }
}

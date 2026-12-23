use sh_assets::i18n as lang;
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::goblin_tribute;
use crate::campaigns_tribute::pillage::Warband;
use super::{GameModeKind, GameWorld, HOUR, Progress, Rules, Stage, Tier, camps::kind};

//进攻队独立于驻军。首领倒下只取消下一次派兵。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Expedition {
    band: Warband,
    tier: Tier,
    index: usize,
    thieves: bool,
    cleanup: f32,
    leaving: Vec<(u32, f32)>,
}

impl Progress {
    //堆场任务由窃贼队伍自己分配货物，其他人执行进攻地点命令。
    pub(crate) fn pillage_goal(&self, wave: u32) -> Option<IVec3> {
        self.raids.iter().find(|r| r.band.wave == wave && !r.thieves).map(|r| r.band.destination)
    }
}

impl GameWorld {
    //战后按仍然摆放的各色锣筛选候选任务，再用任务边的权重选取一队。
    pub(super) fn repeat_khan_raid(&mut self, owner: u8, rules: &Rules) {
        let mut choices = Vec::new();
        let mut total = 0;
        for tier in Tier::COLORS {
            let challenge = &rules.challenges[&tier];
            if self.has_challenge_gong(owner, &challenge.gong) {
                total += challenge.repeat_weight;
                choices.push((tier, total));
            }
        }
        if total == 0 { return; }
        let draw = self.loot_count([1, total]);
        let (tier, _) = choices.into_iter().find(|&(_, end)| draw <= end).unwrap();
        let camp = &rules.camps[&tier];
        if let Some(center) = self.campaign_camp_site(owner, camp.distance, 1, &[]) {
            self.launch_khan_raid(owner, tier, center, None, rules);
        }
    }

    //守军从本营出发，战后挑战只创建来袭者，不复制营帐和宝箱。
    fn launch_khan_raid(&mut self, owner: u8, tier: Tier, center: [f32; 3], camp: Option<u32>, rules: &Rules) {
        let config = &rules.challenges[&tier].raids;
        let total = config.choices.iter().map(|r| r.weight).sum();
        let mut draw = self.loot_count([1, total]);
        let index = config.choices.iter().position(|r| {
            if draw <= r.weight { return true; }
            draw -= r.weight;
            false
        }).unwrap();
        let raid = &config.choices[index];
        self.topology.ensure_fresh(&mut self.terrain);
        let Some(members) = self.khan_positions(center, &raid.groups) else {
            log::warn!("{}", lang::trf("sim.campaigns_orcs.s_way_accommodate_whole_team", &[format_args!("{}", rules.camps[&tier].name)]));
            return;
        };
        let origin = Vec3::from_array(center).floor().as_ivec3();
        let destination = if let Some(range) = raid.pillage {
            let region = self.topology.region_of(origin);
            let Some(goal) = self.pillage_site(owner, range, &[region]) else {
                log::warn!("{}", lang::trf("sim.campaigns_orcs.attackers_unable_reach_main_city", &[format_args!("{}", rules.camps[&tier].name)]));
                return;
            };
            goal
        } else { origin };
        let squad: Vec<_> = members.iter().map(|&(role, _)| kind(role)).collect();
        let wave = self.spawn_town_squad(Some(owner), center, &squad, squad.len());
        self.place_khan_units(owner, tier, wave, members, rules);
        let thieves = raid.pillage.is_none();
        if thieves { self.send_khan_thieves(owner, wave, origin, camp); }
        let order = &self.resources.vanilla.as_ref().unwrap().tribute.aftermath.invasion;
        self.towns[owner as usize].story.khan.raids.push(Expedition {
            tier, index, thieves, cleanup: self.sim_time + config.cleanup * HOUR,
            band: Warband::new(owner, wave, destination, self.sim_time, order), leaving: Vec::new(),
        });
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //首批在答复时出发，后续按难度调整生成器间隔。已派出的队伍继续结算。
    pub(super) fn step_khan_raids(&mut self, owner: u8, rules: &Rules, orders: &goblin_tribute::Rules) {
        let now = self.sim_time;
        if self.towns[owner as usize].story.khan.raid_at.take_if(|at| now >= *at).is_some()
            && let Stage::Challenge(tier) = self.towns[owner as usize].story.orc_war
            && self.hostiles.iter().any(|h| Some(h.id) == self.towns[owner as usize].story.khan.boss && h.hp > 0.0)
            && let Some(camp) = self.enemy_camps.iter().find(|c| Some(c.id) == self.towns[owner as usize].story.khan.camp) {
            self.launch_khan_raid(owner, tier, camp.center, Some(camp.id), rules);
            let config = &rules.challenges[&tier].raids;
            self.towns[owner as usize].story.khan.sent += 1;
            if self.towns[owner as usize].story.khan.sent < config.limit {
                let delay = if config.game_mode_tuning && self.game_mode == GameModeKind::Hard {
                    config.delay.map(|h| (h * rules.hard_delay_modifier).round())
                } else { config.delay };
                self.towns[owner as usize].story.khan.raid_at = Some(self.khan_deadline(delay));
            }
        }
        if self.towns[owner as usize].story.khan.raids.is_empty() { return; }
        let mut raids = std::mem::take(&mut self.towns[owner as usize].story.khan.raids);
        raids.retain_mut(|raid| raid.step(self, rules, orders));
        self.towns[owner as usize].story.khan.raids = raids;
    }
}

impl Expedition {
    //到期后按成员分别抽取离场时刻，带在身上的物资留在地面，撤离不给击杀奖励。
    fn step(&mut self, world: &mut GameWorld, rules: &Rules, orders: &goblin_tribute::Rules) -> bool {
        let spec = &rules.challenges[&self.tier].raids;
        if world.sim_time < self.cleanup {
            if world.tick_count % 5 != 0 { return true; }
            let raid = &spec.choices[self.index];
            return self.band.step(world, raid.pillage, &raid.sighting, orders, false);
        }
        self.band.depart(world, &mut self.leaving, spec.departure)
    }
}

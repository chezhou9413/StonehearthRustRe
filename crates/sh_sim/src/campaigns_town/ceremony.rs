use glam::Vec3;
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::town_trials::Celebration;

use super::party::Guest;
use crate::calendar::SIM_SECONDS_PER_HOUR as HOUR;
use crate::{CitizenRace, CitizenTask, GameWorld, PropKind, SimEvent, TownBannerBuff};

//庆典只锁定被选中的那件实物。泰坦胜利没有设施替换。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Upgrade {
    tier: u8,
    path: u8,
    target: u32,
}

//时间点都使用模拟时间，暂停、存读档和联机同步不会重新计时。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(super) enum Stage {
    Gathering { until: f32, needed: usize },
    Showing { switch_at: f32 },
    Celebrating { end: f32, fireworks: Option<f32> },
    Leaving { until: f32 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TownCeremony {
    pub(crate) owner: u8,
    pub(super) center: Vec3,
    pub(super) guests: Vec<Guest>,
    pub(super) stage: Stage,
    pub(super) next_invite: f32,
    upgrade: Option<Upgrade>,
}

impl TownCeremony {
    //王国及选择的路线决定嘉宾、庆祝时长和播放的效果。
    pub(super) fn rules<'a>(&self, world: &'a GameWorld) -> &'a Celebration {
        if let Some(u) = self.upgrade {
            &world.town_trials(self.owner).celebrations[(u.tier - 1) as usize][u.path as usize]
        } else {
            &world.resources.vanilla.as_ref().expect("泰坦庆典需要战役目录").celebrations.victory
        }
    }

    //集结和演出期间禁止搬走目标，替换完成后解除保护。
    fn pending(&self, tier: u8) -> Option<u32> {
        self.upgrade.filter(|u| u.tier == tier && matches!(self.stage,
            Stage::Gathering { .. } | Stage::Showing { .. })).map(|u| u.target)
    }

    //原版设施效果在 switch 事件时切换模型，随后开始计时和燃放烟花。
    fn celebrate(&mut self, world: &mut GameWorld) {
        if let Some(u) = self.upgrade.filter(|u| u.tier >= 2) {
            let uri = world.town_trial(self.owner, u.tier, u.path).new_facility_uri.clone();
            if u.tier == 2 {
                if let Some(prop) = world.props.iter_mut().find(|p| p.id == u.target) {
                    if let Some(id) = world.resources.find(&uri) {
                        prop.scale = world.resources.get(id).scale;
                    }
                    prop.fire = crate::firepit::FireState::from_entity(&world.resources, &uri);
                    prop.hearth_uri = Some(uri);
                }
            } else if let Some(f) = world.furniture.iter_mut().find(|f| f.id == u.target && f.built) {
                f.uri = uri;
                f.init_storage(&world.resources);
            }
            world.ledger.mark_dirty();
        }
        world.rev_world_state = world.rev_world_state.wrapping_add(1);
        let rules = self.rules(world);
        let [base, spread] = rules.duration_hours;
        let fireworks = rules.fireworks.then_some(world.sim_time);
        let end = world.sim_time + (base + spread * world.next_rand_f32()) * HOUR;
        //庆祝开始时七成居民想交谈，保留原版的随机社交值，让谈话错开。
        let max = f32::from(world.resources.social_rules().human.maximum);
        for i in 0..world.citizens.len() {
            let c = &world.citizens[i];
            if c.owner == self.owner && c.race != CitizenRace::Construct && world.next_rand_f32() <= 0.7 {
                world.citizens[i].social_satisfaction = world.next_rand_f32() * 0.075 * max;
            }
        }
        self.stage = Stage::Celebrating { end, fireworks };
        for guest in &mut self.guests { guest.time = 0.0; }
    }

    //达到八成到场率或等满半小时即开始演出，不让远处居民阻塞晋升。
    fn advance(&mut self, world: &mut GameWorld) {
        let now = world.sim_time;
        match self.stage {
            Stage::Gathering { until, needed } => {
                let arrived = self.guests.iter().filter(|g| g.path.is_empty()).count()
                    + world.citizens.iter().filter(|c| c.owner == self.owner && c.path.is_empty()
                        && matches!(c.task, CitizenTask::VictoryParty { .. })).count();
                if arrived < needed && now < until { return; }
                if let Some(effect) = self.rules(world).effect {
                    let delay = world.resources.vanilla.as_ref().unwrap().celebrations.effects[effect].seconds;
                    self.stage = Stage::Showing { switch_at: now + delay };
                    world.events.push(SimEvent::TownUpgradeEffect { pos: self.center, effect });
                } else {
                    self.celebrate(world);
                }
            }
            Stage::Showing { switch_at } if now >= switch_at => self.celebrate(world),
            Stage::Celebrating { end, .. } if now >= end => {
                self.stage = Stage::Leaving { until: now + HOUR };
                self.guests.retain_mut(|g| world.plan_guest_exit(self.owner, g));
                world.release_victory_citizens(self.owner);
            }
            Stage::Celebrating { end, fireworks: Some(at) } if now >= at => {
                world.events.push(SimEvent::VictoryFireworks { pos: self.center });
                let next = now + (10.0 + 10.0 * world.next_rand_f32()) * HOUR / 60.0;
                self.stage = Stage::Celebrating { end, fireworks: Some(next) };
            }
            _ => {}
        }
    }
}

impl GameWorld {
    //世界里的旗帜在变形前保持初始外观，城镇加成在作出选择时已经生效。
    pub fn displayed_banner(&self, owner: u8) -> TownBannerBuff {
        if self.campaigns.ceremonies.iter().any(|c| c.owner == owner && c.pending(1).is_some()) {
            TownBannerBuff::None
        } else {
            self.town(owner).banner_buff
        }
    }

    //只保护晋升时已选中的那一座纪念碑。
    pub fn ceremony_monument(&self, id: u32) -> bool {
        self.campaigns.ceremonies.iter().any(|c| c.pending(3) == Some(id))
    }

    //拆楼也会移走图纸中的固定配件。
    pub fn ceremony_in_building(&self, site: u32) -> bool {
        self.campaigns.ceremonies.iter().filter_map(|c| c.pending(3))
            .any(|target| self.furniture.iter().any(|f| f.id == target && f.building_id == Some(site)))
    }

    //集结时开始播放本城配乐，来客离场时交还昼夜曲表。
    pub fn town_celebrating(&self, owner: u8) -> bool {
        self.campaigns.ceremonies.iter().any(|p| p.owner == owner && !matches!(p.stage, Stage::Leaving { .. }))
    }

    //先按实际摆放位置选中设施，再派人前往。
    pub(crate) fn schedule_ceremony(&mut self, owner: u8, tier: u8, path: u8, center: Vec3) -> Vec3 {
        let (target, pos) = if tier < 3 {
            let kind = if tier == 1 { PropKind::CampStandard } else { PropKind::Firepit };
            let Some(prop) = self.props.iter().find(|p| p.kind == kind && p.owner == owner) else { return center };
            (prop.id, prop.pos)
        } else {
            let trial = self.town_trial(owner, tier, path);
            let Some(monument) = self.trial_monument(owner, &trial.old_facility_uri) else { return center };
            (monument.id, monument.pos)
        };
        self.start_ceremony(owner, pos, Some(Upgrade { tier, path, target }));
        pos
    }

    //泰坦胜利优先在本城炉火旁聚会。
    pub(crate) fn start_victory_party(&mut self, owner: u8) {
        let pos = self.props.iter().find(|p| p.kind == PropKind::Firepit && p.owner == owner)
            .map_or_else(|| self.player_camp(owner), |p| p.pos);
        self.start_ceremony(owner, pos, None);
    }

    //按原版庆典恢复到场前的饱食、睡意和社交需求，不解除伤病或战斗任务。
    fn start_ceremony(&mut self, owner: u8, pos: Vec3, upgrade: Option<Upgrade>) {
        let mut party = TownCeremony {
            owner, center: pos, upgrade, guests: Vec::new(), next_invite: self.sim_time,
            stage: Stage::Gathering { until: self.sim_time + HOUR / 2.0, needed: 0 },
        };
        self.invite_guests(&mut party);
        let rules = party.rules(self);
        let mut topics: Vec<_> = rules.subjects.iter().copied().map(crate::survival::TalkSubject::Item).collect();
        if rules.town_subject { topics.push(crate::survival::TalkSubject::Town); }
        let mut count = party.guests.len();
        for c in self.citizens.iter_mut().filter(|c| c.owner == owner && c.race != CitizenRace::Construct) {
            c.food_energy = c.max_food_energy(self.resources.meal_rules());
            c.sleepiness = 0.0;
            c.social_satisfaction = f32::from(self.resources.social_rules().human.maximum);
            for &topic in &topics { c.preferences.remember(topic, 1, self.sim_time); }
            count += 1;
        }
        if let Stage::Gathering { needed, .. } = &mut party.stage {
            *needed = (count * 4).div_ceil(5);
        }
        self.campaigns.ceremonies.push(party);
    }

    //同一张地图允许不同城镇同时晋升，散场行为和计时相互独立。
    pub(crate) fn step_ceremonies(&mut self, dt: f32) {
        if self.campaigns.ceremonies.is_empty() { return; }
        let mut ceremonies = std::mem::take(&mut self.campaigns.ceremonies);
        ceremonies.retain_mut(|party| {
            party.advance(self);
            self.step_party(party, dt)
        });
        self.campaigns.ceremonies = ceremonies;
    }
}

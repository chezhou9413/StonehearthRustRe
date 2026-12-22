use sh_assets::i18n::ExpectText as _;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use sh_assets::{encounters::devices::Device, vanilla::town_trials::Celebration};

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
    festival: Option<String>,
    pub(super) instruments: Vec<(u32, Vec3, u16)>,
    notes_due: f32,
}

impl TownCeremony {
    //城镇晋升时居民优先前来观礼。
    pub(super) fn town_upgrade(&self) -> bool { self.upgrade.is_some() }

    //王国及选择的路线决定嘉宾、庆祝时长和播放的效果。
    pub(super) fn rules<'a>(&self, world: &'a GameWorld) -> &'a Celebration {
        if let Some(key) = &self.festival {
            &world.resources.vanilla.as_ref().unwrap().celebrations.festivals[key]
        } else if let Some(u) = self.upgrade {
            &world.town_trials(self.owner).celebrations[(u.tier - 1) as usize][u.path as usize]
        } else {
            &world.resources.vanilla.as_ref().expect_text("sim.campaigns_town.titan_celebrations_need_battle_catalogue").celebrations.victory
        }
    }

    //集结和演出期间禁止搬走目标，替换完成后解除保护。
    fn pending(&self, tier: u8) -> Option<u32> {
        self.upgrade.filter(|u| u.tier == tier && matches!(self.stage,
            Stage::Gathering { .. } | Stage::Showing { .. })).map(|u| u.target)
    }

    //设施效果在 switch 事件时切换模型，随后开始计时和燃放烟花。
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
                if let Some(shrine) = world.custom_shrine(self.owner) {
                    for i in 0..world.citizens.len() {
                        let c = &world.citizens[i];
                        if c.owner != self.owner || c.race == CitizenRace::Construct || c.job == crate::jobs::JobId::Worker { continue; }
                        while world.citizens[i].job_level < shrine.job_start_level && world.job_can_level(&world.citizens[i]) {
                            let last = world.citizens[i].job_level + 1 == shrine.job_start_level;
                            world.raise_job_level(i, last);
                        }
                    }
                }
            }
            world.ledger.mark_dirty();
        }
        world.rev_world_state = world.rev_world_state.wrapping_add(1);
        let rules = self.rules(world);
        let [base, spread] = rules.duration_hours;
        let fireworks = rules.fireworks.then_some(world.sim_time);
        if self.festival.is_some() && self.instruments.is_empty() && let Some(key) = &rules.thought {
            let catalog = &world.resources.vanilla.as_ref().unwrap().traits_thoughts;
            if let Some(thought) = catalog.find_thought(key) {
                let def = catalog.get_thought(thought);
                for c in world.citizens.iter_mut().filter(|c| c.owner == self.owner && c.race != CitizenRace::Construct) {
                    crate::survival::add_defined_thought(c, def, 24.0);
                }
            }
        }
        let end = world.sim_time + (base + spread * world.next_rand_f32()) * HOUR;
        //庆祝开始时七成居民想交谈，保留随机社交值，让谈话错开。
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
        if matches!(self.stage, Stage::Celebrating { end, .. } if now < end) && !self.instruments.is_empty() && now >= self.notes_due {
            self.notes_due = now + 2.0;
            for &(_, at, index) in &self.instruments {
                let action = &world.resources.encounters.alterations.options[index as usize];
                if let Some(Device::Concert { height_cm, .. }) = action.device && let Some(effect) = action.effect_index {
                    let pos = at + Vec3::Y * (f32::from(height_cm) * 0.01);
                    world.events.push(SimEvent::AlterEffect { pos, effect });
                }
            }
        }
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
        self.campaigns.ceremonies.iter().any(|c| c.pending(3) == Some(id) || c.instruments.iter().any(|i| i.0 == id))
    }

    //拆楼也会移走图纸中的固定配件。
    pub fn ceremony_in_building(&self, site: u32) -> bool {
        self.campaigns.ceremonies.iter().flat_map(|c| c.pending(3).into_iter().chain(c.instruments.iter().map(|i| i.0)))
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
        self.start_ceremony(owner, pos, Some(Upgrade { tier, path, target }), None, Vec::new());
        pos
    }

    //泰坦胜利优先在本城炉火旁聚会。
    pub(crate) fn start_victory_party(&mut self, owner: u8) {
        let pos = self.props.iter().find(|p| p.kind == PropKind::Firepit && p.owner == owner)
            .map_or_else(|| self.player_camp(owner), |p| p.pos);
        self.start_ceremony(owner, pos, None, None, Vec::new());
    }

    //节庆也由居民走到炉边参加，时长与烟花由当前剧情决定。
    pub(crate) fn start_festival_party(&mut self, owner: u8, ceremony: &str) {
        let rules = &self.resources.vanilla.as_ref().unwrap().celebrations.festivals[ceremony];
        let pos = rules.center.as_deref().and_then(|uri| self.trial_monument(owner, uri).map(|f| f.pos))
            .or_else(|| self.props.iter().find(|p| p.kind == PropKind::Firepit && p.owner == owner).map(|p| p.pos))
            .unwrap_or_else(|| self.player_camp(owner));
        self.start_ceremony(owner, pos, None, Some(ceremony.into()), Vec::new());
    }

    //以乐器为中心按方形距离逐层连接，允许通过中间的鼓把两端串成一场演奏。
    pub(crate) fn start_concert(&mut self, owner: u8, idx: usize, ceremony: &str, index: u16, radius: u8) {
        let first = &self.furniture[idx];
        let mut band = vec![(first.id, first.pos, index)];
        let mut candidates = self.furniture.iter().filter_map(|f| {
            if !f.built || f.owner != owner || f.id == first.id || f.should_restock || self.fixture_relocating(f.id)
                || self.dismantling_fixture(f) { return None; }
            let (n, Device::Concert { ceremony: key, .. }) = self.resources.encounters.alterations.device(&f.uri)? else { return None };
            (key == ceremony).then_some((f.id, f.pos, n))
        }).collect::<Vec<_>>();
        let mut i = 0;
        while i < band.len() {
            let center = band[i].1;
            candidates.retain(|&entry| {
                let linked = (entry.1 - center).abs().max_element() <= f32::from(radius);
                if linked { band.push(entry); }
                !linked
            });
            i += 1;
        }
        self.start_ceremony(owner, first.pos, None, Some(ceremony.into()), band);
    }

    //集结完成后切换到演奏者选择的曲目，散场立即交还环境配乐。
    pub fn concert_track(&self, owner: u8) -> Option<u16> {
        self.campaigns.ceremonies.iter().find_map(|p| {
            if p.owner != owner || !matches!(p.stage, Stage::Celebrating { .. }) { return None; }
            Some(p.instruments.first()?.2)
        })
    }

    //按庆典恢复到场前的饱食、睡意和社交需求，不解除伤病或战斗任务。
    fn start_ceremony(&mut self, owner: u8, pos: Vec3, upgrade: Option<Upgrade>, festival: Option<String>,
        instruments: Vec<(u32, Vec3, u16)>) {
        let mut party = TownCeremony {
            owner, center: pos, upgrade, festival, instruments, notes_due: 0.0, guests: Vec::new(), next_invite: self.sim_time,
            stage: Stage::Gathering { until: self.sim_time + HOUR / 2.0, needed: 0 },
        };
        self.invite_guests(&mut party);
        let rules = party.rules(self);
        let mut topics: Vec<_> = rules.subjects.iter().copied().map(crate::survival::TalkSubject::Item).collect();
        if rules.town_subject { topics.push(crate::survival::TalkSubject::Town); }
        let factor = if party.instruments.is_empty() { 1.0 } else { 0.5 };
        let thought = if !party.instruments.is_empty() && let Some(key) = &rules.thought {
            let catalog = &self.resources.vanilla.as_ref().unwrap().traits_thoughts;
            catalog.find_thought(key).map(|id| catalog.get_thought(id))
        } else { None };
        let mut count = party.guests.len();
        for c in self.citizens.iter_mut().filter(|c| c.owner == owner && c.race != CitizenRace::Construct) {
            c.food_energy += (c.max_food_energy(self.resources.meal_rules()) - c.food_energy) * factor;
            c.sleepiness *= 1.0 - factor;
            c.social_satisfaction += (f32::from(self.resources.social_rules().human.maximum) - c.social_satisfaction) * factor;
            if let Some(def) = thought {
                crate::survival::add_defined_thought(c, def, def.duration_hours.unwrap_or(24.0));
            }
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

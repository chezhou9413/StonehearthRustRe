use sh_assets::i18n as lang;
use crate::{BulletinKind, CitizenTask, GameWorld, PlacedFurniture};
use crate::combat::SiegeTarget;
use crate::embark::GameModeKind;
use crate::jobs::JobId;
use crate::pathfinder::find_path_to_any;
use crate::scheduler::adjacent_preferred_cells;
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::kingdoms::encounters::Nursery;

//工人到达前可取消。产蛋后计时、生命值和每次袭击的编号都随城镇保存。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum Nest {
    Waiting(Option<u32>),
    Egg { origin: u8, pos: Vec3, hp: f32, hatch: u64, attacks: Vec<u64>, waves: Vec<u32> },
}

impl super::GmGraphRunner {
    //同一座城可以同时孵化多枚蛋，每支袭击队只认自己的目标。
    pub(crate) fn egg_target(&self, wave: u32) -> Option<(SiegeTarget, Vec3)> {
        self.nests.iter().find_map(|(&id, nest)| match nest {
            Nest::Egg { waves, pos, hp, .. } if *hp > 0.0 && waves.contains(&wave) => Some((SiegeTarget::Nest(id), *pos)),
            _ => None,
        })
    }

    //受击时立即停止锁定已经破碎的蛋。
    pub(crate) fn egg_position(&self, id: u32) -> Option<Vec3> {
        match self.nests.get(&id)? {
            Nest::Egg { hp, pos, .. } if *hp > 0.0 => Some(*pos),
            _ => None,
        }
    }

    //未开始孵化的台座不能被当成蛋攻击。
    pub(crate) fn hurt_egg(&mut self, id: u32, damage: f32) -> bool {
        let Some(Nest::Egg { hp, .. }) = self.nests.get_mut(&id) else { return false };
        *hp -= damage;
        true
    }
}

impl GameWorld {
    //其他王国可从渔获中找到一只蛋篮，和当次有效的渔获按权重抽取。
    pub(crate) fn find_egg_basket(&mut self, owner: u8, cell: IVec3, weight: u32) -> Option<crate::ResourceId> {
        let data = self.resources.vanilla.clone().unwrap();
        let home = self.players.iter().find(|p| p.player_id == owner)?.kingdom_profile;
        for (i, kingdom) in data.kingdoms.iter().enumerate() {
            let Some(b) = kingdom.nursery.as_ref().and_then(|n| n.basket.as_ref()) else { continue };
            if Some(i as u8) == home || self.town(owner).story.gm.welcomed.contains(&b.item) { continue; }
            if self.next_rand_u32() % (weight + u32::from(b.weight)) < weight { continue; }
            self.town_mut(owner).story.gm.welcomed.insert(b.item.clone());
            self.nest_notice(owner, cell.as_vec3(), lang::tr("sim.gm.s_egg_basket_catch"), lang::tr("sim.gm.put_basket_safe_place_protect"));
            return self.resources.find(&b.item);
        }
        None
    }

    //带蛋的篮子落地即开始孵化，无需所在城镇有同族工人。
    pub(crate) fn install_egg_basket(&mut self, idx: usize) {
        let f = &self.furniture[idx];
        let Some(data) = self.resources.vanilla.clone() else { return };
        let Some((origin, spec)) = data.kingdoms.iter().enumerate().find_map(|(i, k)| {
            let spec = k.nursery.as_ref()?;
            (spec.basket.as_ref()?.item == f.uri).then_some((i as u8, spec))
        }) else { return };
        let (owner, id, pos) = (f.owner, f.id, f.pos);
        let nest = self.lay_egg(origin, spec, pos, self.story_minute());
        self.town_mut(owner).story.gm.nests.insert(id, nest);
    }

    //摆好且没有拆装任务的台座才显示孵化命令。
    pub fn nursery(&self, f: &PlacedFurniture) -> Option<&Nursery> {
        let spec = self.kingdom_profile(f.owner)?.nursery.as_ref()?;
        (spec.pedestals.contains(&f.uri) && f.built && !f.should_restock && !self.fixture_relocating(f.id)
            && !self.dismantling_fixture(f)).then_some(spec)
    }

    //没有孵化任务时渲染器无需巡视家具。
    pub fn has_nests(&self) -> bool {
        self.towns.iter().any(|t| !t.story.gm.nests.is_empty())
    }

    //搬迁、拆除和收起使用同一把设施锁。
    pub fn nest_locked(&self, id: u32) -> bool {
        self.towns.iter().any(|t| t.story.gm.nests.contains_key(&id))
    }

    //仅为有蛋的台座绘制额外的模型。
    pub fn egg_model(&self, f: &PlacedFurniture) -> Option<&str> {
        let Nest::Egg { origin, .. } = self.town(f.owner).story.gm.nests.get(&f.id)? else { return None };
        Some(&self.resources.vanilla.as_ref()?.kingdoms[*origin as usize].nursery.as_ref()?.egg)
    }

    //选中台座时显示剩余时长和防守状态。
    pub fn nest_status(&self, f: &PlacedFurniture) -> Option<String> {
        match self.town(f.owner).story.gm.nests.get(&f.id)? {
            Nest::Waiting(_) => Some(lang::tr("sim.gm.waiting_clan_workers_produce_eggs").into()),
            Nest::Egg { hatch, hp, .. } => {
                let left = hatch.saturating_sub(self.story_minute());
                if left == 0 && self.population_full(f.owner) {
                    return Some(lang::tr("sim.gm.shell_breaking_soon_please_make").into());
                }
                Some(lang::trf("sim.gm.life_egg_distance_hatching_time", &[format_args!("{:.0}", hp.max(0.0)),
                    format_args!("{}", left / 60),
                    format_args!("{}", left % 60)]))
            }
        }
    }

    //同一条命令只允许空闲到等待，或等待到取消。
    pub(crate) fn request_egg(&mut self, owner: u8, id: u32, cancel: bool) {
        let Some(f) = self.furniture.iter().find(|f| f.id == id && f.owner == owner) else { return };
        if self.nursery(f).is_none() { return; }
        let pos = f.pos;
        let nests = &mut self.town_mut(owner).story.gm.nests;
        if cancel {
            if matches!(nests.get(&id), Some(Nest::Waiting(_))) { nests.remove(&id); }
            return;
        }
        if nests.contains_key(&id) { return; }
        nests.insert(id, Nest::Waiting(None));
        if !self.citizens.iter().any(|c| c.owner == owner && c.job == JobId::Worker && !self.is_child(c)) {
            self.nest_notice(owner, pos, lang::tr("sim.gm.workers_lay_eggs"), lang::tr("sim.gm.please_let_adult_worker"));
        }
    }

    //在台座位置发出提示，联机只通知所属玩家。
    fn nest_notice(&mut self, owner: u8, pos: Vec3, title: &str, message: &str) {
        self.push_bulletin_for(owner, BulletinKind::Info, title.into(), message.into(), None, Vec::new());
        self.bulletins[0].focus_pos = Some(pos.to_array());
    }

    //选择可到达台座的空闲本族工人，保留途中被警报、睡眠和救援打断的能力。
    fn send_parent(&mut self, owner: u8, cell: IVec3, worker: &mut Option<u32>) -> bool {
        let goals = adjacent_preferred_cells(&self.terrain, cell);
        if goals.is_empty() { return false; }
        let race: crate::CitizenRace = self.kingdom_profile(owner).unwrap().race;
        let assigned = worker.and_then(|id| self.citizens.index_of(id));
        for i in assigned.into_iter().chain((0..self.citizens.len()).filter(|&i| Some(i) != assigned)) {
            let c = &self.citizens[i];
            if c.owner != owner || c.race != race || c.job != JobId::Worker || c.working_for.is_some()
                || c.is_incapacitated() || c.carrying.is_some() || self.is_child(c) || self.on_expedition(c) { continue; }
            if Some(i) == assigned && matches!(c.task, CitizenTask::MoveTo) { return false; }
            if !matches!(c.task, CitizenTask::Idle) { continue; }
            let start = c.cell_pos();
            if goals.contains(&start) { return true; }
            if let Some(path) = find_path_to_any(&self.terrain, start, &goals) {
                *worker = Some(c.id);
                self.citizens[i].path = path.into();
                self.citizens[i].task = CitizenTask::MoveTo;
                return false;
            }
        }
        false
    }

    //随机延迟只在产蛋时抽取一次，和平模式没有袭击。
    fn lay_egg(&mut self, origin: u8, spec: &Nursery, pos: Vec3, now: u64) -> Nest {
        let peaceful = self.game_mode == GameModeKind::Peaceful;
        let mut due = |[lo, hi]: [u32; 2]| now + u64::from(lo + self.next_rand_u32() % (hi - lo + 1));
        let hatch = due(spec.incubation);
        let attacks = if peaceful { Vec::new() }
            else { spec.attacks.iter().copied().map(due).collect() };
        Nest::Egg { origin, pos, hp: f32::from(spec.health), hatch, attacks, waves: Vec::new() }
    }

    //按模拟分钟处理孵化和偷蛋，蛋破碎后停止后续袭击。
    pub(super) fn step_nursery(&mut self, owner: u8, now: u64) {
        let arrivals: Vec<_> = self.town(owner).story.gm.helpers.iter().filter(|&(_, due)| *due <= now)
            .map(|(key, _)| key.clone()).collect();
        for key in arrivals {
            if self.invite_merchant(owner, &key, 0).is_some() {
                self.town_mut(owner).story.gm.helpers.remove(&key);
            }
        }
        if self.town(owner).story.gm.nests.is_empty() { return; }
        let data = self.resources.vanilla.clone().unwrap();
        let home = self.players.iter().find(|p| p.player_id == owner).unwrap().kingdom_profile;
        let mut nests = std::mem::take(&mut self.town_mut(owner).story.gm.nests);
        nests.retain(|&id, nest| {
            let Some(idx) = self.furniture.iter().position(|f| f.id == id && f.owner == owner && f.built) else { return false };
            let f = &self.furniture[idx];
            let (cell, point) = (f.cell, f.pos);
            let slot = match nest { Nest::Waiting(_) => home.unwrap(), Nest::Egg { origin, .. } => *origin };
            let spec = data.kingdoms[slot as usize].nursery.as_ref().unwrap();
            let basket = spec.basket.as_ref().is_some_and(|b| b.item == f.uri);
            match nest {
                Nest::Waiting(worker) => {
                    if self.send_parent(owner, cell, worker) {
                        *nest = self.lay_egg(slot, spec, point, now);
                        self.nest_notice(owner, point, lang::tr("sim.gm.new_clan_egg"), lang::tr("sim.gm.protect_egg_until_cub_breaks"));
                    }
                }
                Nest::Egg { hp, hatch, attacks, waves, .. } => {
                    if *hp <= 0.0 {
                        if basket { self.remove_furniture_raw(idx); }
                        self.nest_notice(owner, point, lang::tr("sim.gm.clan_s_balls_broken"), if basket { lang::tr("sim.gm.basket_damaged") } else { lang::tr("sim.gm.hatchet_reused") });
                        return false;
                    }
                    if now >= *hatch {
                        if self.population_full(owner) || !self.hatch_child(owner, cell, basket.then_some(slot), spec.hourly_loss) { return true; }
                        if basket { self.remove_furniture_raw(idx); }
                        self.nest_notice(owner, point, lang::tr("sim.gm.little_coblin_born"), lang::tr("sim.gm.feed_cubs_food_bottles_toys"));
                        return false;
                    }
                    if attacks.first().is_some_and(|&at| now >= at) {
                        let size = self.immigration_capacity(owner).0.max(1) as u32;
                        if let Some(index) = self.pick_wave(&spec.raids, size) {
                            let raid = &spec.raids[index];
                            let Some(origin) = self.campaign_camp_site(owner, [32, 64], 2, &[[0, 0]]) else { return true };
                            let wave = self.spawn_profile_wave(owner, origin, raid, size);
                            waves.push(wave);
                            self.push_bulletin_for(owner, BulletinKind::Combat, raid.title.clone(),
                                "i18n(sim.gm.attackers_their_way_egg_hatch)".into(), None, Vec::new());
                            self.bulletins[0].raid_wave = Some(wave);
                            self.bulletins[0].focus_pos = Some(origin);
                        }
                        attacks.remove(0);
                    }
                }
            }
            true
        });
        self.town_mut(owner).story.gm.nests = nests;
    }
}

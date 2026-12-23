use sh_assets::i18n::ExpectText as _;
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
use sh_assets::i18n::resolve_text;
use sh_assets::vanilla::{VanillaData, raids::wild::{Kind, Rules, Site, Sorties}};

use crate::{BulletinKind, CampKind, GameWorld};
use crate::calendar::SIM_SECONDS_PER_HOUR;
use crate::campaigns_step::CampRaider;
use crate::campaigns_tribute::scouts::{footprint, prop};
use crate::storage::{CarriedItem, ItemQuality};

mod golem;

//开局与第一波进攻共用等待节点，后续生成、夜间出发和在途事件分别保存。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct State {
    pub(crate) remaining: Option<f32>,
    pending: Vec<(Kind, f32)>,
    sites: Vec<Live>,
}

//营地可以在驻军阵亡后继续派兵，兽群则在最后一名成员阵亡后结束。
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Live {
    kind: Kind,
    wave: u32,
    camp: Option<u32>,
    sighted: bool,
    sortie_at: f32,
    night: Option<(usize, f32)>,
    walk: Option<golem::Walk>,
}

impl State {
    //推迟等候中的据点和出兵，错过的夜袭留到相同钟点。
    pub(crate) fn resume(&mut self, now: f32, elapsed: f32) {
        for (_, at) in &mut self.pending { *at += elapsed; }
        for site in &mut self.sites {
            site.sortie_at += elapsed;
            if let Some((_, at)) = &mut site.night && *at < now {
                let day = 24.0 * SIM_SECONDS_PER_HOUR;
                *at += ((now - *at) / day).ceil() * day;
            }
        }
    }

    //阵亡奖励只来自实际出场的模板。
    pub(crate) fn contains(&self, wave: u32) -> bool {
        self.sites.iter().any(|s| s.wave == wave)
    }

    //游荡任务给大石魔下达移动命令，分裂出来的小石魔沿用普通战斗行为。
    pub(crate) fn goal(&self, wave: u32) -> Option<IVec3> {
        self.sites.iter().find(|s| s.wave == wave)?.walk.as_ref()?.goal()
    }
}

impl GameWorld {
    //普通等待按时长计算，指定时刻从当前游戏时钟起算。
    fn wild_due(&mut self, [base, extra]: [f32; 2], clock: bool) -> f32 {
        let hours = if clock { (base - self.calendar.hour).rem_euclid(24.0) } else { base };
        self.sim_time + self.encounter_delay([hours, extra]) * SIM_SECONDS_PER_HOUR
    }

    //第一层包含空事件。第二层只在符合活动数量要求的分支之间抽签。
    fn choose_wild(&mut self, owner: u8, rules: &Rules, worth: u32) {
        let [mut basic, mut advanced, empty] = rules.weights;
        //原版天数读取世界日历，军力和财富才按遭遇所属的城镇计算。
        if self.encounter_days() < rules.days && self.town_military_strength(owner) < rules.military { basic = 0; }
        if worth < rules.worth { advanced = 0; }
        let roll = self.loot_count([1, basic + advanced + empty]);
        if roll > basic + advanced { return; }
        let biome = &self.resources.biomes[self.biome.slot as usize].id;
        let kingdom = self.kingdom_profile(owner);
        let candidates = rules.sites.iter().filter(|&(&kind, site)| {
            if site.biome.as_ref().is_some_and(|(id, required)| (id == biome) != *required)
                || kingdom.is_some_and(|k| site.excluded_kingdom.as_ref() == Some(&k.id)) { return false; }
            if site.advanced != (roll > basic) { return false; }
            let count = match kind {
                Kind::Crypt => self.enemy_camps.iter().filter(|c| c.owner == owner && c.kind == CampKind::UndeadCrypt).count(),
                Kind::Wolves | Kind::Alligators | Kind::Golem | Kind::Pack(_) =>
                    self.towns[owner as usize].story.wild.sites.iter().filter(|s| s.kind == kind).count(),
                _ => self.enemy_camps.iter().filter(|c| c.owner == owner && c.kind == CampKind::Wild(kind)).count(),
            };
            count <= site.active_limit as usize
        }).collect::<Vec<_>>();
        let total = candidates.iter().map(|(_, s)| s.weight).sum::<u32>();
        if total == 0 { return; }
        let mut pick = self.loot_count([1, total]);
        for (&kind, site) in candidates {
            if pick <= site.weight {
                let due = self.wild_due(site.delay, site.at_clock);
                self.towns[owner as usize].story.wild.pending.push((kind, due));
                break;
            }
            pick -= site.weight;
        }
    }

    //有火塘的营地预留整块占地。宝箱在选址时先检查所属王国和实际可放置的地面。
    fn wild_site(&mut self, owner: u8, kind: Kind, site: &Site, data: &VanillaData) -> Option<([f32; 3], Vec<[i32; 2]>)> {
        let mut blocked: Vec<_> = site.supplies.iter().map(|&(offset, _)| offset).collect();
        if let Some(stock) = &site.stock { blocked.push(stock.offset); }
        let center = if let Some(fire) = &site.fire {
            let (lo, hi) = footprint(fire);
            for x in lo.x..hi.x {
                for z in lo.y..hi.y { blocked.push([x, z]); }
            }
            self.camp_on_plots(owner, site.distance, site.radius, &blocked, &[(lo, hi)])?
        } else if kind == Kind::Chest {
            let chest = &data.treasure.camps["zombie_chest"];
            let kingdom = &data.ecology.kingdoms[self.player_kingdom(owner) as usize].kingdom_uri;
            if chest.kingdom.as_ref().is_some_and(|k| k != kingdom) { return None; }
            let worth = self.town(owner).scores.net_worth();
            let tier = chest.tiers.range(..=worth).next_back()?.1;
            let item = self.resources.find(&tier.uri).expect_text("sim.campaigns_wild.camp_chest_must_registered");
            let [x, z] = chest.offset;
            let yaw = (chest.rotation as f32).to_radians();
            blocked.push(chest.offset);
            self.find_camp_site(owner, site.distance, site.radius, &blocked, |world, p| {
                let (x, z) = (p.x + x, p.z + z);
                world.terrain.surface_y(x, z).is_some_and(|y| world.treasure_fits(item, IVec3::new(x, y + 1, z), yaw))
            })?
        } else {
            self.campaign_camp_site(owner, site.distance, site.radius, &[])?
        };
        Some((center, blocked))
    }

    //驻军整队都能落地后再安装建筑、战利品和堆场，不给兽群创建空据点。
    fn start_wild(&mut self, owner: u8, kind: Kind, data: &VanillaData) {
        if kind == Kind::Crypt {
            self.spawn_wild_crypt(owner);
            return;
        }
        let rules = &data.raid_parties.wild;
        let site = &rules.sites[&kind];
        let Some((center, blocked)) = self.wild_site(owner, kind, site, data) else { return };
        let origin = Vec3::from_array(center).floor().as_ivec3();
        let first = self.hostiles.len();
        let Some((wave, _)) = self.form_encounter(owner, origin, &site.groups, 1, &blocked) else { return };
        let camp = if site.fire.is_some() || kind == Kind::Chest {
            let id = self.place_enemy_camp(owner, CampKind::Wild(kind), kind.label(), center, Vec::new());
            for h in self.hostiles.iter_mut().skip(first) { h.camp_id = Some(id); }
            if let Some(fire) = &site.fire {
                let camp = self.enemy_camps.last_mut().expect_text("sim.campaigns_wild.camps_established");
                camp.props.push(prop(fire));
                camp.install_layout(&mut self.terrain, data);
            }
            if let Some(stock) = &site.stock { self.install_raid_stores(id, std::slice::from_ref(stock)); }
            self.scout_camp(id);
            for &([dx, dz], rid) in &site.supplies {
                let (x, z) = (origin.x + dx, origin.z + dz);
                let y = self.terrain.surface_y(x, z).expect_text("sim.campaigns_wild.camp_materials_verified_ground");
                let item = CarriedItem::new(rid, ItemQuality::Normal, 1);
                crate::scheduler::drop_carried_for(self, IVec3::new(x, y + 1, z), item, Some(owner));
            }
            Some(id)
        } else { None };
        let walk = (kind == Kind::Golem).then(|| golem::Walk::new(self, origin, &rules.golem));
        self.towns[owner as usize].story.wild.sites.push(Live {
            kind, wave, camp, walk, night: None, sighted: false, sortie_at: self.sim_time,
        });
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //每座城镇单独抽取野外事件，未落营和离线期间暂停计时。
    pub(crate) fn step_wild(&mut self, owner: u8, dt: f32, waves: &mut Vec<CampRaider>) {
        let Some(threats) = self.raid_rules() else { return };
        let (daily, modifier) = (threats.daily, threats.generator_modifier);
        let Some(remaining) = self.towns[owner as usize].story.wild.remaining else { return };
        let data = self.resources.vanilla.clone().expect_text("sim.campaigns_wild.field_missions_require_battle_data");
        let rules = &data.raid_parties.wild;
        let left = remaining - dt / SIM_SECONDS_PER_HOUR;
        self.towns[owner as usize].story.wild.remaining = Some(if left > 0.0 { left } else {
            let delay = self.encounter_delay(daily);
            self.choose_wild(owner, rules, self.town(owner).scores.net_worth());
            delay + left
        });
        if self.tick_count % 5 != 0 { return; }
        while let Some(i) = self.towns[owner as usize].story.wild.pending.iter().position(|&(_, due)| self.sim_time >= due) {
            let (kind, _) = self.towns[owner as usize].story.wild.pending.remove(i);
            self.start_wild(owner, kind, &data);
        }
        let mut sites = std::mem::take(&mut self.towns[owner as usize].story.wild.sites);
        sites.retain_mut(|s| {
            let site = &rules.sites[&s.kind];
            let mut members = self.hostiles.iter().filter(|m| m.wave_id == s.wave);
            let active = s.camp.is_some_and(|id| self.enemy_camps.iter().any(|c| c.id == id));
            if !active && members.clone().next().is_none() { return false; }
            //战斗警报由交战触发，出击小队的目击警报由各自的袭扰任务处理。
            if !s.sighted && let Some(title) = &site.alert
                && let Some(m) = members.find(|h| h.hp > 0.0 && (h.target_citizen.is_some() || h.hp < h.max_hp)) {
                let pos = m.pos;
                s.sighted = true;
                self.push_bulletin_for(owner, BulletinKind::Alert, resolve_text(title), s.kind.label().into(), None, Vec::new());
                self.bulletins[0].focus_pos = Some(pos);
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
            }
            if active && let (Some(camp), Some(sorties)) = (s.camp, &site.raids) {
                s.sortie(self, owner, camp, sorties, modifier, waves);
            }
            s.walk.as_mut().is_none_or(|walk| walk.step(self, owner, s.wave, &rules.golem))
        });
        self.towns[owner as usize].story.wild.sites = sites;
    }
}

impl Live {
    //定时出击与夜间等待分开，等待中的夜袭不会覆盖同一营地的其他队伍。
    fn sortie(&mut self, world: &mut GameWorld, owner: u8, camp: u32, rules: &Sorties, modifier: f32, waves: &mut Vec<CampRaider>) {
        if let Some((i, at)) = self.night && world.sim_time >= at {
            self.night = None;
            world.send_wild_raid(owner, camp, self.kind, i, rules, waves);
            return;
        }
        if world.sim_time < self.sortie_at { return; }
        let interval = if rules.game_mode_tuning && modifier != 1.0 {
            rules.interval.map(|h| (h * modifier).round())
        } else { rules.interval };
        self.sortie_at = world.wild_due(interval, false);
        let available: Vec<_> = rules.missions.iter().enumerate().filter(|(_, (clock, raid))| {
            (clock.is_none() || self.night.is_none()) && !raid.denied_hours.is_some_and(|hours| world.calendar.in_encounter_hours(hours))
        }).collect();
        if available.is_empty() { return; }
        let (index, (clock, _)) = available[world.loot_count([0, available.len() as u32 - 1]) as usize];
        if let Some(time) = clock {
            self.night = Some((index, world.wild_due(*time, true)));
        } else {
            world.send_wild_raid(owner, camp, self.kind, index, rules, waves);
        }
    }
}

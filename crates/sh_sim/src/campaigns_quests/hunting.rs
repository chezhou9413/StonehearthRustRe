use sh_assets::i18n::ExpectText as _;
use std::collections::{HashMap, HashSet};
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::animal_products::{Migrant, Migration};

use crate::calendar::{FIXED_TICK_DT, SIM_SECONDS_PER_HOUR as HOUR};
use crate::ecology::{BulletinKind, CritterKind, WildCritter};
use crate::embark::GameModeKind;
use crate::farming::{FarmPlotCell, FarmPlotState};
use crate::pathfinder::{find_path, find_path_to_any};
use crate::scheduler::adjacent_or_self_cells;
use crate::world::GameWorld;

//每座北方城镇保存独立的生成间隔、延迟出场和仍在场的迁徙群。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct Hunting {
    roll_left: f32,
    pending: Option<(f32, String)>,
    herds: Vec<Herd>,
}

//兽群出场和首次目击分别计时。公告关闭后保留编号，避免重复通知。
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Herd {
    mission: String,
    lifetime_left: f32,
    notice: Option<u32>,
    animals: Vec<Member>,
}

//袭田动物记住目的地与来路，破坏一株作物后撤离。
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Member {
    id: u32,
    origin: IVec3,
    crop: Option<(u32, IVec3)>,
}

//刚翻过的地和休耕地不能吸引饥饿兽群。
fn growing(plot: &FarmPlotCell) -> bool {
    matches!(plot.state, FarmPlotState::Growing { .. } | FarmPlotState::Mature { .. } | FarmPlotState::Renewing { .. })
}

impl GameWorld {
    //城镇离场时一并撤销迁徙和袭田任务，已被别的玩家收养的动物留在世界中。
    pub(crate) fn remove_town_herds(&mut self, owner: u8) {
        let hunt = std::mem::take(&mut self.town_mut(owner).hunting);
        if hunt.herds.is_empty() { return; }
        let ids: HashSet<_> = hunt.herds.iter().flat_map(|h| h.animals.iter().map(|m| m.id)).collect();
        self.wild_critters.retain(|w| !ids.contains(&w.id) || !w.available_to_hunt());
        self.bulletins.retain(|b| !hunt.herds.iter().any(|h| h.notice == Some(b.id)));
    }

    //生成时间、权重和出场条件随城镇的王国及游戏难度变化。
    pub(crate) fn step_northern_alliance_hunt(&mut self) {
        if self.tick_count % 20 != 0 { return; }
        let data = self.resources.vanilla.clone().expect_text("sim.campaigns_quests.hunting_requires_animal_kingdom");
        let campaign = &data.animal_products.hunting;
        let hard = usize::from(self.game_mode == GameModeKind::Hard);
        if self.towns.iter().any(|t| !t.hunting.herds.is_empty()) {
            self.spatial.battle_wildlife.rebuild(&self.wild_critters, |w| w.id);
            if self.towns.iter().any(|t| t.hunting.herds.iter().any(|h| h.notice.is_none())) {
                self.index_active_citizens();
            }
        }
        let mut nearby = Vec::new();
        for idx in 0..self.players.len() {
            let player = &self.players[idx];
            let owner = player.player_id;
            if !player.is_camp_placed { continue; }
            let online = player.online;
            let kingdom = &data.ecology.kingdoms[self.player_kingdom(owner) as usize];
            if kingdom.kingdom_uri != campaign.kingdom { continue; }
            let mut hunt = std::mem::take(&mut self.town_mut(owner).hunting);
            //断线时暂停生成器和清理等待，不冻结已经在地图上的动物。
            let dt = if online { 20.0 * FIXED_TICK_DT } else { 0.0 };
            hunt.herds.retain_mut(|herd| {
                herd.lifetime_left -= dt;
                let plan = campaign.mission(&herd.mission);
                self.update_herd(owner, herd, plan, &mut nearby)
            });
            if !online {
                self.town_mut(owner).hunting = hunt;
                continue;
            }
            if hunt.roll_left == 0.0 { hunt.roll_left = self.hunt_delay(campaign.first[hard]); }
            hunt.roll_left -= dt;
            if let Some((left, _)) = &mut hunt.pending { *left -= dt; }
            if hunt.pending.as_ref().is_some_and(|(left, _)| *left <= 0.0)
                && let Some((_, key)) = hunt.pending.take()
                && let Some(herd) = self.spawn_herd(owner, campaign.mission(&key))
            {
                hunt.herds.push(herd);
            }
            if hunt.roll_left <= 0.0 {
                hunt.roll_left = self.hunt_delay(campaign.daily[hard]);
                if self.next_rand_f32() < campaign.chance {
                    let plan = campaign.choose(self.next_rand_u32());
                    if plan.biome.is_none_or(|b| self.biome.slot == b)
                        && hunt.herds.iter().filter(|h| h.mission == plan.key).count() <= plan.active_limit
                        && (!plan.raid || self.farm_plots.iter().any(|p| p.owner == owner && growing(p)))
                    {
                        hunt.pending = Some((self.hunt_delay(plan.wait), plan.key.clone()));
                    }
                }
            }
            self.town_mut(owner).hunting = hunt;
        }
    }

    //固定等待段不消耗随机数。
    fn hunt_delay(&mut self, [base, spread]: [f32; 2]) -> f32 {
        let delay = if spread > 0.0 { base + self.next_rand_f32() * spread } else { base };
        delay * HOUR
    }

    //按田地边界选最近的有作物农田，不因某一垄刚收割而改变目标。
    fn raid_targets(&self, owner: u8, center: Vec3) -> Vec<(u32, IVec3)> {
        let fields: HashMap<_, _> = self.farm_plots.iter().filter(|p| p.owner == owner && growing(p))
            .map(|p| (p.zone_id, p.cell.y)).collect();
        let nearest = self.farm_zones.iter().filter(|z| z.owner == owner).filter_map(|z| {
            let &y = fields.get(&z.id)?;
            let lo = z.origin_xz;
            let hi = lo + z.size_xz;
            let closest = center.clamp(Vec3::new(lo.x as f32, y as f32, lo.y as f32),
                Vec3::new(hi.x as f32, y as f32, hi.y as f32));
            Some((closest.distance_squared(center).to_bits(), z.id))
        }).min();
        let Some((_, zone)) = nearest else { return Vec::new() };
        self.farm_plots.iter().filter(|p| p.owner == owner && p.zone_id == zone && growing(p))
            .map(|p| (zone, p.cell)).collect()
    }

    //普通迁徙自由漫步，袭田动物先确认能走到目标植株才入场。
    fn spawn_herd(&mut self, owner: u8, plan: &Migration) -> Option<Herd> {
        let kind = match plan.species {
            Migrant::Trappable(s) => s.into(),
            Migrant::Boar => CritterKind::Boar,
            Migrant::DuckDuck => CritterKind::DuckDuck,
            Migrant::Ostrich => CritterKind::Ostrich,
        };
        let cell = self.outside_town(owner, plan.distance, plan.spread, |world, cell, _| {
            crate::traveler::departure::flat_ground(world, cell)
        })?;
        let center = (cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5)).to_array();
        let count = self.loot_count(plan.members);
        let raid = plan.raid;
        let mut targets = if raid { self.raid_targets(owner, Vec3::from_array(center)) } else { Vec::new() };
        if raid && targets.is_empty() { return None; }
        let mut animals = Vec::new();
        for _ in 0..count {
            let angle = self.next_rand_f32() * std::f32::consts::TAU;
            let offset = self.next_rand_f32() * plan.spread as f32;
            let Some(pos) = self.formation_ground(center, offset * angle.cos(), offset * angle.sin()) else { continue };
            let origin = Vec3::from_array(pos).floor().as_ivec3();
            let (crop, path) = if raid {
                if targets.is_empty() { targets = self.raid_targets(owner, Vec3::from_array(center)); }
                let target = targets.swap_remove(self.next_rand_u32() as usize % targets.len());
                let goals = adjacent_or_self_cells(&self.terrain, target.1);
                let Some(path) = find_path_to_any(&self.terrain, origin, &goals) else { continue };
                (Some(target), path.into())
            } else { (None, Default::default()) };
            let id = self.alloc_entity_id();
            self.wild_critters.push(WildCritter {
                pasture_visit: None,
                id, kind, pos, yaw: angle, growth_left: 0.0, wool_left: 0.0, wander_target: pos, pet_combat: None, pet_of: None, summoned_by: None, identity: None,
                pet: None, handler: None, lure: None, poultry: None, hunt: None, summon: None, escaping: false,
                idle_timer: if raid { plan.lifetime_hours * HOUR } else { 2.0 },
                anim_time: 0.0, moving: false, path,
            });
            animals.push(Member { id, origin, crop });
        }
        if animals.is_empty() { return None; }
        Some(Herd { mission: plan.key.clone(), lifetime_left: plan.lifetime_hours * HOUR, notice: None, animals })
    }

    //任一敌视野兽的城镇首次目击时触发任务公告。
    fn herd_sighted(&self, pos: Vec3, nearby: &mut Vec<usize>) -> bool {
        let data = self.resources.vanilla.as_ref().expect_text("sim.campaigns_quests.found_herds_need_defined_vision");
        let sight = data.constants.battle.sight_sq.sqrt();
        self.players.iter().any(|p| p.is_camp_placed
            && data.ecology.kingdoms[self.player_kingdom(p.player_id) as usize].hostile_to_animals
            && self.town_sees(p.player_id, pos, sight, nearby))
    }

    //读档及逃跑后按原目的地继续袭田。已被领养或捕获的个体退出迁徙。
    fn update_herd(&mut self, owner: u8, herd: &mut Herd, plan: &Migration, nearby: &mut Vec<usize>) -> bool {
        let leaving = herd.lifetime_left <= 0.0;
        let mut sighted = None;
        herd.animals.retain_mut(|member| {
            let Some(i) = self.spatial.battle_wildlife.get(member.id) else { return false };
            let w = &self.wild_critters[i];
            if !w.available_to_hunt() {
                if plan.raid { self.wild_critters[i].idle_timer = 0.0; }
                return false;
            }
            if leaving {
                self.spatial.battle_wildlife.swap_remove_at(&mut self.wild_critters, i, |w| w.id);
                return false;
            }
            let pos = Vec3::from_array(w.pos);
            if herd.notice.is_none() && sighted.is_none() && self.herd_sighted(pos, nearby) {
                sighted = Some(w.pos);
            }
            if !plan.raid || !w.path.is_empty() { return true; }
            let start = pos.floor().as_ivec3();
            if let Some((zone, cell)) = member.crop.take()
                && let Some(plot) = self.farm_plots.iter().position(|p|
                    p.owner == owner && p.zone_id == zone && p.cell == cell && growing(p))
            {
                if (start - cell).abs().max_element() <= 1 {
                    self.clear_field_crop(plot);
                } else if let Some(path) = find_path_to_any(&self.terrain, start, &adjacent_or_self_cells(&self.terrain, cell)) {
                    member.crop = Some((zone, cell));
                    self.wild_critters[i].path = path.into();
                    return true;
                }
            }
            if start != member.origin && let Some(path) = find_path(&self.terrain, start, member.origin) {
                self.wild_critters[i].path = path.into();
                return true;
            }
            self.spatial.battle_wildlife.swap_remove_at(&mut self.wild_critters, i, |w| w.id);
            false
        });
        if herd.animals.is_empty() {
            if let Some(id) = herd.notice && let Some(b) = self.bulletins.iter_mut().find(|b| b.id == id) {
                b.resolved = true;
            }
            return false;
        }
        if let Some(pos) = sighted {
            let category = if plan.alert { BulletinKind::Alert } else { BulletinKind::Info };
            herd.notice = Some(self.push_bulletin(category, plan.title.clone(), String::new(), None, Vec::new()));
            let b = &mut self.bulletins[0];
            b.recipient = plan.owner_only.then_some(owner);
            b.focus_pos = Some(pos);
            b.expires_at = Some(self.sim_time + plan.notice_hours * HOUR);
        }
        true
    }
}

//北方联盟迁徙按任务距离进入可达平地，动物和目击通知随队伍一起清理。
#[test]
#[ignore = "需要本地媒体包和已构建的 sh_core.dll"]
fn campaign_hunt() {
    let mut w = crate::gameplay_tests::campaigns::towns();
    w.players[1].kingdom_idx = crate::embark::KingdomKind::NorthernAlliance as u8;
    let data = w.resources.vanilla.clone().unwrap();
    let plan = data.animal_products.hunting.migrations.iter().find(|m| !m.raid).unwrap();
    let mut herd = w.spawn_herd(1, plan).unwrap();
    assert!(!herd.animals.is_empty());
    w.spatial.battle_wildlife.rebuild(&w.wild_critters, |c| c.id);
    herd.lifetime_left = 0.0;
    assert!(!w.update_herd(1, &mut herd, plan, &mut Vec::new()));
    assert!(herd.animals.is_empty());
}

use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
use sh_assets::palette::BiomeKind;

use crate::calendar::SIM_SECONDS_PER_HOUR as HOUR;
use crate::ecology::{BulletinKind, CritterKind, WildCritter};
use crate::embark::{GameModeKind, KingdomKind};
use crate::farming::{FarmPlotCell, FarmPlotState};
use crate::pathfinder::{find_path, find_path_to_any};
use crate::scheduler::adjacent_or_self_cells;
use crate::world::GameWorld;

//每座北方城镇保存独立的生成间隔、延迟出场和仍在场的迁徙群。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct Hunting {
    next_roll: f32,
    pending: Option<(f32, CritterKind, bool)>,
    herds: Vec<Herd>,
}

//两小时后撤掉发现通知，七日后清理该群尚未驯养的野生动物。
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Herd {
    kind: CritterKind,
    raid: bool,
    arrived: f32,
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
    matches!(plot.state, FarmPlotState::Growing { .. } | FarmPlotState::Mature { .. })
}

impl GameWorld {
    //先抽出没与否，再等权选择十一条分支。未通过群系和农田校验时本轮落空。
    pub(crate) fn step_northern_alliance_hunt(&mut self) {
        if !self.is_camp_placed || self.tick_count % 20 != 0 { return; }
        for idx in 0..self.players.len() {
            let player = &self.players[idx];
            let owner = player.player_id;
            if !player.is_camp_placed || self.player_kingdom(owner) != KingdomKind::NorthernAlliance { continue; }
            let mut hunt = std::mem::take(&mut self.town_mut(owner).hunting);
            let hard = self.game_mode == GameModeKind::Hard;
            if hunt.next_roll == 0.0 {
                let delay = if hard { 16.0 + 4.0 * self.next_rand_f32() } else { 20.0 };
                hunt.next_roll = self.sim_time + delay * HOUR;
            }
            hunt.herds.retain_mut(|herd| self.update_herd(herd));
            if let Some((when, kind, raid)) = hunt.pending && self.sim_time >= when {
                hunt.pending = None;
                if let Some(herd) = self.spawn_herd(owner, kind, raid) { hunt.herds.push(herd); }
            }
            if self.sim_time >= hunt.next_roll {
                let delay = (24.0 + self.next_rand_f32() * 6.0) * if hard { 0.8 } else { 1.0 };
                hunt.next_roll = self.sim_time + delay * HOUR;
                if self.next_rand_f32() < 0.75 { hunt.pending = self.choose_herd(owner, &hunt); }
            }
            self.town_mut(owner).hunting = hunt;
        }
    }

    //同一类迁徙或袭田任务已有三批时，原版的数量校验会拒绝继续生成。
    fn choose_herd(&mut self, owner: u8, hunt: &Hunting) -> Option<(f32, CritterKind, bool)> {
        use CritterKind::{Boar, Caribou, Deer, Fox, Rabbit, Raccoon, Squirrel};
        let choices = [Rabbit, Raccoon, Deer, Caribou, Rabbit, Deer, Caribou, Fox, Squirrel, Raccoon, Boar];
        let idx = self.next_rand_u32() as usize % choices.len();
        let kind = choices[idx];
        let raid = idx < 4;
        if (kind == Deer && self.biome != BiomeKind::Temperate)
            || (matches!(kind, Caribou | Boar) && self.biome != BiomeKind::Arctic)
            || hunt.herds.iter().filter(|h| h.kind == kind && h.raid == raid).count() > 2
            || (raid && !self.farm_zones.iter().any(|z| z.owner == owner
                && self.farm_plots.iter().any(|p| p.zone_id == z.id && growing(p))))
        {
            return None;
        }
        let spread = if raid && kind == Raccoon { 6.0 } else { 3.0 };
        let when = self.sim_time + (3.0 + self.next_rand_f32() * spread) * HOUR;
        Some((when, kind, raid))
    }

    //在营地外五十至一百格寻找居民可达的干燥地面。
    fn herd_origin(&mut self, owner: u8) -> Option<[f32; 3]> {
        self.topology.ensure_fresh(&mut self.terrain);
        let home = self.players.iter().find(|p| p.player_id == owner)?.camp_center;
        let angle = self.next_rand_f32() * std::f32::consts::TAU;
        for n in 0..32 {
            let radius = 50.0 + self.next_rand_f32() * 50.0;
            let dir = angle + n as f32 * 2.39996;
            let x = (home[0] + dir.cos() * radius).floor() as i32;
            let z = (home[2] + dir.sin() * radius).floor() as i32;
            let Some((pos, region)) = self.encounter_ground(x, z) else { continue };
            if self.citizens.iter().any(|c| c.owner == owner && self.topology.region_of(c.cell_pos()) == region) {
                return Some(pos);
            }
        }
        None
    }

    //选择离兽群最近的有作物农田，每只动物分别挑选一株。
    fn raid_targets(&self, owner: u8, center: Vec3) -> Vec<(u32, IVec3)> {
        let nearest = self.farm_plots.iter().filter(|p| growing(p)
            && self.farm_zones.iter().any(|z| z.id == p.zone_id && z.owner == owner))
            .min_by_key(|p| p.world_center().distance_squared(center).to_bits());
        let Some(nearest) = nearest else { return Vec::new() };
        self.farm_plots.iter().filter(|p| p.zone_id == nearest.zone_id && growing(p))
            .map(|p| (p.zone_id, p.cell)).collect()
    }

    //普通迁徙自由漫步，袭田动物先确认能走到目标植株才入场。
    fn spawn_herd(&mut self, owner: u8, kind: CritterKind, raid: bool) -> Option<Herd> {
        use CritterKind::{Boar, Caribou, Deer, Rabbit, Raccoon};
        let center = self.herd_origin(owner)?;
        let (min, max, radius) = match (kind, raid) {
            (Caribou | Deer, true) => (2, 10, 15.0),
            (Rabbit, true) => (3, 6, 5.0),
            (Raccoon, true) => (1, 5, 5.0),
            (Rabbit, false) => (2, 3, 5.0),
            (Boar, false) => (1, 2, 5.0),
            _ => (1, 3, 5.0),
        };
        let count = min + self.next_rand_u32() % (max - min + 1);
        let mut targets = if raid { self.raid_targets(owner, Vec3::from_array(center)) } else { Vec::new() };
        if raid && targets.is_empty() { return None; }
        let mut animals = Vec::new();
        for _ in 0..count {
            let angle = self.next_rand_f32() * std::f32::consts::TAU;
            let offset = self.next_rand_f32() * radius;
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
                id, kind, pos, yaw: angle, growth_left: 0.0, wool_left: 0.0, wander_target: pos, pet_of: None, identity: None,
                pet: None, handler: None, lure: None, poultry: None, hunt: None, idle_timer: if raid { 168.0 * HOUR } else { 2.0 },
                anim_time: 0.0, moving: false, path,
            });
            animals.push(Member { id, origin, crop });
        }
        if animals.is_empty() { return None; }
        let species = kind.label();
        let n = animals.len();
        let (category, title, message) = if raid {
            (BulletinKind::Alert, format!("饥饿的{species}正在接近农田"),
                format!("{n} 只{species}正奔向农田。它们会啃食作物，随后离去。"))
        } else {
            (BulletinKind::Info, format!("发现迁徙的{species}"),
                format!("斥候在城外发现了 {n} 只{species}，它们会在附近停留一段时间。"))
        };
        let id = self.push_bulletin(category, title, message, None, Vec::new());
        if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == id) {
            b.recipient = Some(owner);
            b.focus_pos = Some(center);
        }
        Some(Herd { kind, raid, arrived: self.sim_time, notice: Some(id), animals })
    }

    //读档后野生动物的路径为空，按保存的植株和来路重建路线。已驯化的个体退出迁徙。
    fn update_herd(&mut self, herd: &mut Herd) -> bool {
        let age = self.sim_time - herd.arrived;
        herd.animals.retain_mut(|member| {
            let Some(i) = self.wild_critters.iter().position(|w| w.id == member.id) else { return false };
            let w = &self.wild_critters[i];
            if w.pet_of.is_some() || w.handler.is_some() {
                if herd.raid { self.wild_critters[i].idle_timer = 0.0; }
                return false;
            }
            if age >= 168.0 * HOUR {
                self.wild_critters.swap_remove(i);
                return false;
            }
            if !herd.raid || !w.path.is_empty() { return true; }
            let start = Vec3::from_array(w.pos).floor().as_ivec3();
            if let Some((zone, cell)) = member.crop.take()
                && let Some(plot) = self.farm_plots.iter().position(|p| p.zone_id == zone && p.cell == cell && growing(p))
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
            self.wild_critters.swap_remove(i);
            false
        });
        if (age >= 2.0 * HOUR || herd.animals.is_empty()) && let Some(id) = herd.notice.take()
            && let Some(b) = self.bulletins.iter_mut().find(|b| b.id == id)
        {
            b.resolved = true;
        }
        !herd.animals.is_empty()
    }
}

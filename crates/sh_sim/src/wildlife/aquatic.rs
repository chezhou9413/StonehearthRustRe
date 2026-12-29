use sh_assets::i18n::ExpectText as _;
use crate::{CritterKind, GameWorld, HarvestKind, VoxelWorld, calendar::TICKS_PER_HOUR, hydrology, storage::ItemQuality};
use glam::{IVec2, IVec3, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

//采集取消不改变孵化时间，采走后与采集点一起注销。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(crate) struct Roe {
    species: u16,
    owner: Option<u8>,
    hatches: u64,
}

//从水内或水面上方定位连续水柱，不会游入岩层另一侧的水池。
fn column(world: &GameWorld, mut p: IVec3) -> Option<(IVec3, f32)> {
    let wet = |y| world.terrain.get(p.x, y, p.z).is_water();
    if !wet(p.y) {
        if !wet(p.y - 1) { return None; }
        p.y -= 1;
    }
    let mut top = p;
    while wet(top.y + 1) { top.y += 1; }
    while wet(p.y - 1) { p.y -= 1; }
    let surface = f32::from(hydrology::stored_mass(world, top)) / f32::from(hydrology::MAX_WATER_MASS);
    Some((p, (top.y - p.y) as f32 + surface))
}

//自然生成只使用上方露天的水面，从场景落点向周围寻找。
pub(crate) fn water_site(terrain: &VoxelWorld, target: IVec2) -> Option<IVec3> {
    water_site_near(terrain, target, 8, false)
}

//在指定半径内寻找可放鱼的水格；扩展搜索时自上而下扫描水柱，兼容地表缓存未覆盖的水位。
pub(crate) fn water_site_near(terrain: &VoxelWorld, target: IVec2, max_radius: i32, scan_surface_water: bool) -> Option<IVec3> {
    for r in 0i32..=max_radius {
        for z in -r..=r {
            for x in -r..=r {
                if x.abs().max(z.abs()) != r { continue; }
                let (x, z) = (target.x + x, target.y + z);
                if let Some(y) = terrain.surface_y(x, z)
                    && terrain.get(x, y + 1, z).is_water()
                {
                    return Some(IVec3::new(x, y + 1, z));
                }
                if scan_surface_water {
                    // 部分地图的水面位于地形层之上，地表缓存只记录实体方块，这里从顶部找第一格水。
                    for y in (1..terrain.size_y() - 1).rev() {
                        let m = terrain.get(x, y, z);
                        if m.is_water() { return Some(IVec3::new(x, y, z)); }
                        if m.is_solid() { break; }
                    }
                }
            }
        }
    }
    None
}

//优先使用点击所在的水柱，支持地下水池。
pub(crate) fn water_landing(terrain: &VoxelWorld, p: IVec3, radius: i32) -> Option<IVec3> {
    for y in [p.y, p.y - 1] {
        if terrain.get(p.x, y, p.z).is_water() { return Some(IVec3::new(p.x, y, p.z)); }
    }
    if radius == 0 { return None; }
    water_site_near(terrain, IVec2::new(p.x, p.z), radius, true)
}

impl crate::WildCritter {
    //短暂露出水面时先进入濒死动作，到伤害间隔后才扣血。
    pub fn aquatic_health(&self, resources: &crate::ResourceCatalog) -> Option<(u16, u16)> {
        let CritterKind::Aquatic { species, fry, damage, .. } = self.kind else { return None };
        let def = &resources.activities.aquatic[species as usize];
        let max = def.stages[fry as usize].health;
        Some(((u32::from(max) * u32::from(100 - damage)).div_ceil(100) as u16, max))
    }
}

impl GameWorld {
    //巢群来自地形场景，幼鱼、成鱼和卵按原表的重复条目抽取。
    pub(super) fn spawn_aquatic_nest(&mut self, uri: &str, target: IVec2) -> bool {
        let Some((i, def)) = self.resources.activities.aquatic.iter().enumerate()
            .find(|(_, d)| d.roe == uri || d.stages.iter().any(|s| s.uri == uri)) else { return false };
        if let Some(p) = water_site(&self.terrain, target) {
            let species = i as u16;
            if def.roe == uri { self.spawn_roe(species, None, p); }
            else { self.spawn_swimmer(species, def.stages[1].uri == uri, None, p); }
        }
        true
    }

    //放生消耗已安装的活捕容器，不再返回同一份库存。
    pub(crate) fn release_aquatic(&mut self, idx: usize) {
        let f = &self.furniture[idx];
        if f.reserved_by.is_some() || f.building_id.is_some() { return; }
        let Some(i) = self.resources.activities.aquatic.iter().position(|d| d.captive == f.uri) else { return };
        let f = self.remove_furniture_raw(idx);
        let cell = column(self, f.cell).map_or(f.cell, |(bed, _)| bed);
        self.spawn_swimmer(i as u16, false, Some(f.owner), cell);
        self.ledger.mark_dirty();
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //任意水生动物使用模型定义的速度，在同一连续水层中选相邻目标。
    pub(crate) fn swim_modded(&mut self, i: usize, dt: f32, speed: f32) {
        let w = &self.wild_critters[i];
        let pos = Vec3::from_array(w.pos);
        let seeking = w.idle_timer <= 0.0;
        if seeking || (self.tick_count + u64::from(w.id)).is_multiple_of(10) {
            let cell = pos.floor().as_ivec3();
            let roll = w.id.wrapping_mul(2654435761) ^ self.tick_count as u32;
            let dirs = [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z];
            let mut target = None;
            if seeking {
                for n in 0..4 {
                    let q = cell + dirs[(roll as usize + n) % 4];
                    if let Some((p, d)) = column(self, q) && d > 0.2 && !self.terrain.is_blocked(p.x, p.y, p.z) {
                        target = Some(p.as_vec3() + Vec3::new(0.5, d * 0.5, 0.5));
                        break;
                    }
                }
            }
            let w = &mut self.wild_critters[i];
            if seeking || !self.terrain.get(cell.x, cell.y, cell.z).is_water() {
                w.wander_target = target.unwrap_or(pos).to_array();
                w.idle_timer = 1.0 + ((roll >> 4) & 31) as f32 / 16.0;
            }
        }
        let w = &mut self.wild_critters[i];
        w.anim_time += dt;
        move_swimmer(w, pos, speed * crate::animal_work::SPEED_UNIT, dt);
    }

    //使用与预览相同的水格放入活鱼。
    pub(crate) fn dev_spawn_aquatic(&mut self, species: u16, fry: bool, target: IVec3) -> bool {
        let Some(p) = water_landing(&self.terrain, target, 16) else { return false };
        self.spawn_swimmer(species, fry, None, p);
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        self.ledger.mark_dirty();
        true
    }

    //在阶段开始时只掷一次产卵周期，存读档保留该结果。
    pub(crate) fn spawn_swimmer(&mut self, species: u16, fry: bool, owner: Option<u8>, p: IVec3) {
        let i = self.spawn_critter(CritterKind::Aquatic { species, fry, owner, dry: 0, damage: 0 }, p);
        let roll = self.next_rand_f32();
        let def = &self.resources.activities.aquatic[species as usize];
        let w = &mut self.wild_critters[i];
        w.growth_left = f32::from(def.stages[fry as usize].duration);
        w.wool_left = f32::from(def.renewal[0]) + roll * f32::from(def.renewal[1]);
        w.idle_timer = 0.0;
    }

    //受精卵附着在河床，水面必须高于第一格。
    fn spawn_roe(&mut self, species: u16, owner: Option<u8>, p: IVec3) {
        if !self.terrain.get(p.x, p.y + 1, p.z).is_water() { return; }
        let lm = &self.resources.vanilla.as_ref().expect_text("sim.wildlife.underwater_collection_requires_scenery").landmarks;
        let key = lm.aquatic_roe[species as usize];
        let def = &lm.flora[key as usize];
        let kind = HarvestKind::flora(key, def, 0.0);
        if !self.harvest_footprint_free(kind, p) { return; }
        let id = self.insert_harvest_node(kind, p, 0.0, def.scale);
        let duration = self.resources.activities.aquatic[species as usize].incubation;
        self.wildlife.roe.insert(id, Roe { species, owner, hatches: self.tick_count + u64::from(duration) * TICKS_PER_HOUR });
    }

    //干涸立即损失受精卵，孵出的幼鱼沿用亲鱼的城镇归属。
    pub(super) fn step_roe(&mut self) {
        if self.wildlife.roe.is_empty() { return; }
        let mut removed = BTreeSet::new();
        let mut fry = Vec::new();
        for (&id, &roe) in &self.wildlife.roe {
            let p = self.harvest_node(id).expect_text("sim.wildlife.fertilized_eggs_lack_collection_points").cell;
            if !self.terrain.get(p.x, p.y + 1, p.z).is_water() {
                removed.insert(id);
            } else if roe.hatches <= self.tick_count {
                removed.insert(id);
                fry.push((roe, p));
            }
        }
        self.finish_harvest_removals(&removed);
        for (roe, p) in fry { self.spawn_swimmer(roe.species, true, roe.owner, p); }
    }

    //移动在连续水柱之间插值。检查水位和游向的时刻按个体错开，不对鱼群做地面寻路。
    pub(crate) fn swim_aquatic(&mut self, i: usize, dt: f32, hours: f32) -> bool {
        let w = &mut self.wild_critters[i];
        let CritterKind::Aquatic { species, mut fry, owner, mut dry, mut damage } = w.kind else { return true };
        let def = &self.resources.activities.aquatic[species as usize];
        w.anim_time += dt;
        w.growth_left -= hours;
        if w.growth_left <= 0.0 {
            if !fry { return false; }
            fry = false;
            w.growth_left = f32::from(def.stages[0].duration);
        }
        if !fry { w.wool_left -= hours; }
        let pos = Vec3::from_array(w.pos);
        let stage = &def.stages[fry as usize];
        let seeking = w.idle_timer <= 0.0;
        let inspect = seeking || (self.tick_count + u64::from(w.id)).is_multiple_of(10);
        let mut eggs = None;
        if inspect {
            let roll = w.id.wrapping_mul(2654435761) ^ (self.tick_count as u32).wrapping_mul(2246822519);
            let cell = pos.floor().as_ivec3();
            let water = column(self, cell);
            let enough = water.is_some_and(|(_, depth)| depth >= f32::from(stage.height) * 0.001);
            if enough { dry = 0; }
            else if dry == 0 { dry = 1; }
            let mut target = pos;
            if let Some((bed, depth)) = water {
                let level = |p: IVec3, d: f32| {
                    let f = (roll >> 16) as f32 / 65536.0;
                    let up = if d < f32::from(stage.depth) { 0.0 }
                        else if stage.bottom { d / (4.0 + f) } else { d / (2.0 + f * 3.0) };
                    p.as_vec3() + Vec3::new(0.5, up, 0.5)
                };
                target = level(bed, depth);
                if !fry && self.wild_critters[i].wool_left <= 0.0 && enough { eggs = Some(bed); }
                if seeking && enough {
                    let directions = [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z];
                    for k in 0..4 {
                        let q = cell + directions[(k + (roll >> 8) as usize) % 4];
                        if let Some((p, d)) = column(self, q)
                            && d >= f32::from(stage.height) * 0.001 && !self.terrain.is_blocked(p.x, p.y, p.z) {
                            target = level(p, d);
                            break;
                        }
                    }
                }
            } else {
                target.y = self.terrain.landing_y(cell) as f32;
            }
            let w = &mut self.wild_critters[i];
            if seeking || !enough {
                w.wander_target = target.to_array();
                w.idle_timer = 1.0 + (roll & 255) as f32 / 128.0;
            }
        }
        let w = &mut self.wild_critters[i];
        if dry != 0 {
            let pulse = u64::from(def.pulse) * TICKS_PER_HOUR / 60;
            if u64::from(dry).is_multiple_of(pulse) { damage += def.damage; }
            if damage >= 100 {
                if !fry {
                    let [lo, hi] = def.rolls;
                    let kind = def.product.expect_text("sim.wildlife.fish_fall_bound");
                    let count = lo + (self.next_rand_u32() % (u32::from(hi - lo) + 1)) as u8;
                    if count != 0 { self.drop_gathered_items(owner.unwrap_or(0), pos.floor().as_ivec3(),
                        vec![(kind, ItemQuality::Normal); count as usize]); }
                }
                return false;
            }
            dry = dry.saturating_add(1);
        }
        w.kind = CritterKind::Aquatic { species, fry, owner, dry, damage };
        let speed = f32::from(if dry != 0 { def.slow } else { stage.speed }) * crate::animal_work::SPEED_UNIT;
        move_swimmer(w, pos, speed, dt);
        if let Some(p) = eggs {
            let [base, spread] = def.renewal;
            w.wool_left = f32::from(base) + f32::from(spread) * ((w.id ^ self.tick_count as u32) % 1000) as f32 / 1000.0;
            self.spawn_roe(species, owner, p);
        }
        true
    }
}

//水生模组单位和可繁殖鱼类共享位移、朝向及动画切换。
fn move_swimmer(w: &mut crate::WildCritter, pos: Vec3, speed: f32, dt: f32) {
    w.idle_timer -= dt;
    let delta = Vec3::from_array(w.wander_target) - pos;
    if delta.x * delta.x + delta.z * delta.z > 0.0001 { w.yaw = delta.x.atan2(delta.z); }
    w.moving = delta.length_squared() > 0.0001;
    w.pos = (pos + delta.clamp_length_max(speed * dt)).to_array();
}

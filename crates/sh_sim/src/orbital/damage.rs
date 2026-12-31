use super::{BURST_HEIGHT, Kind, Shot, Strike, contact, solid};
use crate::{ConstructionPhase, GameWorld, VoxelMaterial, VoxelWorld, buffs::BuffKind};
use glam::{IVec3, Vec3};
use std::collections::{BTreeSet, HashSet};

//先按爆炸前的地形结算冲击。薄墙削弱爆压，厚掩体截断冲击，毒气和持续火焰不能穿墙。
fn exposure(t: &VoxelWorld, origin: Vec3, at: Vec3, d: &Strike, kind: Kind, direct: bool) -> f32 {
    let delta = at - origin;
    let dist2 = delta.length_squared();
    //空爆的半径是地面覆盖半径，垂直落差不应吃掉中心伤害。
    let range2 = if kind == Kind::Airburst { (dist2 - BURST_HEIGHT.powi(2)).max(0.0) } else { dist2 };
    let ratio = range2 / (d.radius * d.radius);
    if ratio >= 1.0 { return 0.0; }
    let mut energy = 1.0 - 0.75 * ratio;
    if dist2 > 0.64 && VoxelWorld::trace_cells(origin, delta, dist2.sqrt() - 0.45, |p| {
        if !solid(t, p) { return false; }
        let mat = t.get(p.x, p.y, p.z);
        if !direct || mat == VoxelMaterial::Bedrock || mat.is_water() { return true; }
        energy *= if kind == Kind::Rail { 0.48 }
            else if t.is_solid_support(p.x, p.y, p.z) { 0.25 }
            else { 0.55 };
        energy < 0.05
    }).is_some() { return 0.0; }
    energy
}

impl GameWorld {
    //轨道炮按生命上限择重，激光持续追踪最近的存活敌人。
    pub(super) fn orbital_lock(&self, center: Vec3, radius: f32, heavy: bool) -> Option<Vec3> {
        self.hostiles.iter().filter(|m| m.hp > 0.0 && !self.hostile_at_truce(m))
            .filter_map(|m| {
                let p = Vec3::from_array(m.pos) + Vec3::Y;
                let dist = p.distance_squared(center);
                (dist < radius * radius).then_some((p, if heavy { -m.max_hp } else { dist }))
            }).min_by(|a, b| a.1.total_cmp(&b.1)).map(|v| v.0)
    }

    //同一束激光每刻移动，伤害按固定间隔结算。毒气、燃烧和电磁场也会命中后来进入的单位。
    pub(super) fn resolve_orbital(&mut self, s: &mut Shot, d: &Strike, now: u64) {
        let age = now - s.hit;
        if s.kind == Kind::Confetti { return; }
        if s.kind == Kind::Smoke {
            self.terrain.smoke.push((s.pos, d.radius));
            return;
        }
        if s.kind == Kind::Laser {
            let dst = self.orbital_lock(s.target, d.spread, false).unwrap_or_else(|| {
                let phase = age as f32 * 0.04;
                s.target + Vec3::new(phase.sin(), 0.0, phase.cos()) * 6.0
            });
            s.aim += (dst - s.aim).clamp_length_max(0.95);
            s.pos = contact(&self.terrain, s.muzzle, s.aim);
            if age % 5 != 0 { return; }
        } else if age % 8 != 0 {
            return;
        } else if age == 0 && !matches!(s.kind, Kind::Airburst | Kind::Rail) {
            //上一发可能已掀掉屋顶，命中前用刚刚更新的地形重新求交。
            s.pos = contact(&self.terrain, s.muzzle, s.target);
        }
        let power = if age > 0 && s.kind == Kind::Napalm { d.damage * 0.15 } else { d.damage };
        let direct = d.crater > 0.0 && (age == 0 || s.kind == Kind::Laser);
        let origin = s.pos + Vec3::Y * (d.crater * 0.14).max(0.17);
        let scale_at = |terrain: &VoxelWorld, at| exposure(terrain, origin, at, d, s.kind, direct);
        for i in 0..self.citizens.len() {
            let c = &self.citizens[i];
            if c.is_incapacitated() { continue; }
            let scale = scale_at(&self.terrain, c.pos + Vec3::Y);
            if scale == 0.0 { continue; }
            if s.kind == Kind::Ems {
                if !c.buffs.has(BuffKind::Lightning) { crate::scheduler::interrupt_citizen_task(self, i, false); }
                self.citizens[i].buffs.apply(BuffKind::Lightning, 0.65, 0);
            } else {
                self.apply_citizen_damage(i, power * scale);
            }
        }
        for j in 0..self.hostiles.len() {
            let m = &self.hostiles[j];
            if m.hp <= 0.0 { continue; }
            let scale = scale_at(&self.terrain, Vec3::from_array(m.pos) + Vec3::Y);
            if scale == 0.0 { continue; }
            if s.kind == Kind::Ems { self.stun_trap_target(j, 0.42); }
            else { self.monster_hit(j, 0, sh_assets::native::abi::HIT_SKILL, power * scale); }
        }
        if power == 0.0 { return; }
        let mut prey = Vec::new();
        let mut pets = Vec::new();
        for w in &self.wild_critters {
            let p = Vec3::from_array(w.pos);
            let amount = power * scale_at(&self.terrain, p + Vec3::Y * 0.55);
            if amount > 0.0 {
                if w.pet_combat.is_some() { pets.push((w.id, amount)); }
                else if w.available_to_hunt() { prey.push((w.id, p, amount)); }
            }
        }
        for (id, amount) in pets { self.hit_pet_damage(id, amount, 1.0); }
        self.orbital_wildlife(s.owner, prey);
        let before = self.livestock.len();
        self.livestock.retain_mut(|a| {
            let p = Vec3::from_array(a.pos) + Vec3::Y * 0.55;
            let amount = power * scale_at(&self.terrain, p);
            a.hp = a.hp.saturating_sub(amount.ceil() as u8);
            a.hp > 0
        });
        if before != self.livestock.len() { self.rev_world_state = self.rev_world_state.wrapping_add(1); }
        if direct { self.crater(s.pos, d, s.kind); }
    }

    //冲击能折断外围树木、撕开墙面。实际挖坑的范围小于地表灼烧范围。
    fn crater(&mut self, pos: Vec3, d: &Strike, kind: Kind) {
        let tree_radius = d.radius * 0.85;
        let trees: BTreeSet<_> = self.nearby_harvest_nodes(pos, tree_radius + 6.0)
            .filter(|n| !n.depleted && n.kind.is_tree() && n.collision_bounds().is_some_and(|(lo, hi)|
                pos.distance_squared(pos.clamp(lo.as_vec3(), hi.as_vec3())) <= tree_radius * tree_radius))
            .map(|n| n.id).collect();
        for &id in &trees {
            let (lo, hi) = self.harvest_node(id).unwrap().collision_bounds().unwrap();
            self.terrain.remove_collision_box(lo, hi);
        }
        self.finish_harvest_removals(&trees);

        let wall = d.crater * 1.25;
        let scorch = if kind == Kind::Napalm { tree_radius } else { wall };
        let extent = Vec3::new(scorch, wall, scorch);
        let lo = (pos - extent).floor().as_ivec3().max(IVec3::ZERO);
        let hi = (pos + extent).floor().as_ivec3();
        let mut cells = Vec::new();
        for y in lo.y..=hi.y {
            for z in lo.z..=hi.z {
                for x in lo.x..=hi.x {
                    let p = IVec3::new(x, y, z);
                    let dist2 = (p.as_vec3() + 0.5).distance_squared(pos);
                    if dist2 > scorch * scorch || !self.terrain.fixture_support_at(p) { continue; }
                    let mat = self.terrain.get(x, y, z);
                    if !mat.is_solid() {
                        if dist2 <= wall * wall { cells.push(p); }
                    } else if kind != Kind::Laser && dist2 <= d.crater * d.crater {
                        cells.push(p);
                    } else if VoxelMaterial::GRASSES.contains(&mat) || mat == VoxelMaterial::Dirt {
                        self.set_terrain_voxel(p, VoxelMaterial::SoilDark);
                    }
                }
            }
        }
        self.break_blocks(None, cells.into_iter());
    }

    //工地只撤销实际砌好的部分，清理旧预约并由剩余支点重建施工依赖。
    pub(crate) fn blast_site(&mut self, i: usize, part: HashSet<IVec3>) {
        crate::build_scheduler::cancel_site_jobs(self, self.buildings[i].id);
        let site = &mut self.buildings[i];
        for v in &mut site.voxels {
            if v.placed && part.contains(&v.world_cell) {
                v.placed = false;
                self.terrain.remove_built_solid(v.world_cell);
                if v.kind == sh_assets::building_template::BuildVoxelKind::Road {
                    self.terrain.set_road_cell(v.world_cell + IVec3::Y, false);
                }
            }
        }
        if site.phase == ConstructionPhase::Paused { site.paused_resume_phase = Some(ConstructionPhase::Building); }
        else { site.phase = ConstructionPhase::Building; }
        site.mesh_dirty = true;
        site.unveil = None;
        site.unreachable_cells.clear();
        site.plan = Default::default();
        site.prepare_plan(&self.terrain, &self.resources);
        self.recount_building(i);
        self.spatial.layout.buildings += 1;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        for p in part { crate::hydrology::notify_air_opened(self, p); }
    }
}

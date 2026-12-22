use sh_assets::i18n::{self as lang, ExpectText as _};
use glam::{IVec2, IVec3, Vec3};
use std::collections::{BTreeSet, HashSet};

use crate::voxel_world::{VoxelMaterial, scenery::material};
use crate::{GameWorld, HarvestKind};

const CASTLE: &str = "stonehearth/data/models/landmark/64x_encounter_dragonborn_king.qb";

//以地标原点为中心，画刷从负三十二格延伸到正三十一格。
fn horizontal(p: IVec3) -> IVec2 {
    IVec2::new(p.x, p.z)
}

impl GameWorld {
    //营地占地不能覆盖任何玩家的建设、耕作、矿井和已经改变的地形。
    fn dragon_site_free(&self, center: IVec3) -> bool {
        let lo = horizontal(center) - IVec2::splat(32);
        let hi = horizontal(center) + IVec2::splat(31);
        let overlaps = |a: IVec2, b: IVec2| a.cmple(hi).all() && b.cmpge(lo).all();
        let inside = |p: IVec3| overlaps(horizontal(p), horizontal(p));
        if self.terrain.scenery_footprints.iter().any(|&(a, b)| overlaps(a, b))
            || self.buildings.iter().any(|s| overlaps(horizontal(s.origin), horizontal(s.origin + s.size)))
            || self.furniture.iter().any(|f| inside(f.cell))
            || self.props.iter().any(|p| inside(p.pos.floor().as_ivec3()))
            || self.mining_zones.iter().any(|z| overlaps(horizontal(z.min), horizontal(z.max)))
            || self.trapping_zones.iter().any(|z| overlaps(z.min_xz, z.max_xz))
            || self.pasture_zones.iter().any(|z| overlaps(z.min_xz.into(), z.max_xz.into()))
            || self.standalone_ladders.iter().any(|l| inside(l.base))
            || self.growing_saplings.iter().any(|s| inside(s.cell))
            || self.dropped_items.iter().any(|i| inside(i.cell))
            || self.citizens.iter().any(|c| inside(c.cell_pos()))
            || self.wild_critters.iter().any(|w| (w.pet_of.is_some() || w.pet.is_some() || w.handler.is_some())
                && inside(Vec3::from_array(w.pos).floor().as_ivec3()))
            || self.livestock.iter().any(|a| inside(Vec3::from_array(a.pos).floor().as_ivec3()))
            || self.travelers.iter().any(|t| inside(t.pos.floor().as_ivec3()))
            || self.visitor_poses().any(|(_, a)| inside(Vec3::from_array(a.position).floor().as_ivec3()))
            || self.hostiles.iter().any(|h| inside(Vec3::from_array(h.pos).floor().as_ivec3()))
            || self.enemy_camps.iter().any(|c| inside(Vec3::from_array(c.center).floor().as_ivec3()))
            || self.voxel_diffs.iter().any(|(p, _)| inside(p))
        {
            return false;
        }
        for z in lo.y..=hi.y {
            for x in lo.x..=hi.x {
                if !self.terrain.is_dry_ground(x, z)
                    || self.surface_stockpile_at(x, z)
                    || self.terrain.surface_y(x, z).is_none_or(|y| (y + 1 - center.y).abs() > 3
                        || self.farm_lookup.contains_key(&IVec3::new(x, y + 1, z)))
                {
                    return false;
                }
            }
        }
        !self.harvest_nodes.iter().any(|n| {
            let (start, end) = n.footprint_bounds();
            overlaps(start, end - IVec2::ONE) && (n.harvest_owner.is_some() || n.reserved_by.is_some()
                || matches!(n.kind, HarvestKind::EvilRoot | HarvestKind::Bramble(_) | HarvestKind::GiftBerry))
        })
    }

    //在战役给出的城外范围选址，追兵和来信城镇必须在同一个可达区域。
    fn dragon_site(&mut self, owner: u8) -> Option<(IVec3, [f32; 3])> {
        self.topology.ensure_fresh(&mut self.terrain);
        let regions: HashSet<_> = self.citizens.iter().filter(|c| c.owner == owner && !c.is_incapacitated())
            .map(|c| self.topology.region_of(c.cell_pos())).filter(|id| *id != 0).collect();
        let home = self.player_camp(owner);
        let [near, far] = self.resources.vanilla.as_ref().expect_text("sim.campaigns_visitors.castle_needs_definition_dragon_king")
            .visits.castle_distance.map(|v| v as f32);
        let heading = self.next_rand_f32() * std::f32::consts::TAU;
        for i in 0..96 {
            let angle = heading + 2.39996 * i as f32;
            let distance = near + (far - near) * self.next_rand_f32();
            let x = (home.x + angle.cos() * distance).floor() as i32;
            let z = (home.z + angle.sin() * distance).floor() as i32;
            if x < 32 || z < 36 || x + 32 > self.terrain.size_x() || z + 32 > self.terrain.size_z() { continue; }
            let Some((origin, region)) = self.encounter_ground(x, z - 35) else { continue };
            if !regions.contains(&region) { continue; }
            let center = IVec3::new(x, origin[1] as i32, z);
            if center.y + 16 >= self.terrain.size_y() || self.players.iter().any(|p| p.is_camp_placed
                && Vec3::from_array(p.camp_center).distance_squared(center.as_vec3()) < near * near) { continue; }
            if self.visits().filter_map(|v| v.dragon_guard).any(|g| {
                let offset = Vec3::from_array(g.king) - center.as_vec3();
                offset.x.abs() < 64.0 && offset.z.abs() < 80.0
            }) { continue; }
            if self.dragon_site_free(center) { return Some((center, origin)); }
        }
        None
    }

    //按地标颜色写入土层、石墙与金矿，清除城内天然障碍，保留原有基岩。
    pub(super) fn place_dragon_castle(&mut self, owner: u8) -> Option<([f32; 3], [f32; 3], [f32; 3], [f32; 3])> {
        let (anchor, enemy) = self.dragon_site(owner)?;
        let data = self.resources.vanilla.clone()?;
        let catalog = &data.landmarks;
        let brush = self.resources.biomes[self.biome.slot as usize].dragon_castle.as_deref().unwrap_or(CASTLE);
        let model = match catalog.brush(brush) {
            Ok(model) => model,
            Err(e) => { log::warn!("{}", lang::trf("sim.campaigns_visitors.i_t_read_dragon_king", &[format_args!("{brush}"), format_args!("{e}")])); return None; }
        };
        //按完整占地清理跨边界的自然障碍，避免城堡边缘残留碰撞体。
        let lo = horizontal(anchor) - IVec2::splat(32);
        let hi = horizontal(anchor) + IVec2::splat(31);
        let mut removed = BTreeSet::new();
        for n in &self.harvest_nodes {
            let (start, end) = n.footprint_bounds();
            if !(start.cmple(hi).all() && (end - IVec2::ONE).cmpge(lo).all()) { continue; }
            if let Some((min, max)) = n.collision_bounds() { self.terrain.remove_collision_box(min, max); }
            removed.insert(n.id);
        }
        self.finish_harvest_removals(&removed);
        let mut plants = Vec::new();
        for matrix in model.matrices {
            let [w, h, _] = matrix.size;
            for (index, [r, g, b, a]) in matrix.voxels.into_iter().enumerate() {
                if a == 0 { continue; }
                let n = index as u32;
                let p = anchor + matrix.pos + IVec3::new((n % w) as i32, (n / w % h) as i32, (n / w / h) as i32);
                if p.y <= 0 || self.terrain.get(p.x, p.y, p.z) == VoxelMaterial::Bedrock { continue; }
                let rgb = [r, g, b];
                if let Some(tag) = catalog.terrain_tags.get(&rgb).and_then(|tag| material(tag, catalog)) {
                    if p.y == anchor.y - 1 {
                        let top = self.terrain.surface_y(p.x, p.z).unwrap();
                        for y in anchor.y..=top { self.set_terrain_voxel(IVec3::new(p.x, y, p.z), VoxelMaterial::Air); }
                    }
                    if self.terrain.get(p.x, p.y, p.z) != tag { self.set_terrain_voxel(p, tag); }
                } else {
                    match rgb {
                        [0, 255, 1] => plants.push((p, HarvestKind::OakTree(2))),
                        [0, 207, 0] if self.next_rand_u32() % 2 == 0 => plants.push((p, HarvestKind::OakTree(0))),
                        [200, 255, 200] if self.next_rand_u32() % 2 == 0 => plants.push((p, HarvestKind::Silkweed)),
                        _ => {}
                    }
                }
            }
        }
        for (p, kind) in plants {
            if self.terrain.is_walkable(p.x, p.y, p.z) && (p.x - anchor.x).abs() > 2 {
                self.try_spawn_harvest_node(kind, p, 0.0, 0.1);
            }
        }
        //画刷改变地面和城墙后，野生动物在附近空地重新落脚。
        for w in &mut self.wild_critters {
            let pos = Vec3::from_array(w.pos).floor().as_ivec3();
            let delta = horizontal(pos - anchor);
            if delta.min_element() < -32 || delta.max_element() > 31 { continue; }
            w.path.clear();
            w.moving = false;
            if self.terrain.is_walkable(pos.x, pos.y, pos.z) { continue; }
            let at = IVec3::new(pos.x, anchor.y, pos.z);
            let near = (0_i32..=32).find_map(|r| {
                (-r..=r).flat_map(|i| [(i, -r), (i, r), (-r, i), (r, i)]).find_map(|(x,z)| {
                    let p = at + IVec3::new(x, 0, z);
                    self.terrain.is_walkable(p.x, p.y, p.z).then_some(p)
                })
            });
            if let Some(p) = near {
                w.pos = (p.as_vec3() + Vec3::new(0.5, 0.0, 0.5)).to_array();
                w.wander_target = w.pos;
            }
        }
        self.topology.ensure_fresh(&mut self.terrain);
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        let center = anchor.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
        let king = center + Vec3::new(-2.0, 2.0, 8.0);
        let egg = center + Vec3::new(-1.0, 0.0, 3.0);
        let gate = center + Vec3::new(0.5, 0.0, -23.0);
        Some((king.to_array(), egg.to_array(), gate.to_array(), enemy))
    }
}

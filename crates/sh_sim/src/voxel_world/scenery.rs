use super::{CHUNK_SIZE, MAP_TILE, TerrainKind, VanillaWorldBlueprint, VoxelMaterial, VoxelWorld, sample_blueprint_column};
use glam::{IVec2, IVec3};
use sh_assets::vanilla::landmarks::Landmarks;
use crate::geomancy::Marker;
use std::collections::{HashMap, HashSet};

//遮罩与外观画刷允许使用不同的矩阵边距，按画刷坐标而非数组下标查找底材。
fn mask_color(mask: &sh_assets::qb::QbModel, p: IVec3) -> Option<[u8; 3]> {
    mask.matrices.iter().find_map(|matrix| {
        let local = (p - matrix.pos).as_uvec3();
        if !local.cmplt(glam::UVec3::from_array(matrix.size)).all() { return None; }
        let [r, g, b, a] = matrix.get(local.x, local.y, local.z);
        (a != 0).then_some([r, g, b])
    })
}

//把场景标记表的地层名称映射到模拟可开挖的材质。
pub(crate) fn material(tag: &str) -> Option<VoxelMaterial> {
    use VoxelMaterial::*;
    Some(match tag {
        "null" => Air, "bedrock" => Bedrock, "rock_layer_1" => Rock1, "rock_layer_2" => Rock2,
        "rock_layer_3" => Rock3, "rock_layer_4" => Rock4, "rock_layer_5" => Rock5,
        "rock_layer_6" | "rock_layer_7" | "rock_layer_8" => Rock6, "dirt" => Dirt,
        "dirt_edge_1" => DirtEdge, "grass" => Grass, "grass_edge_1" => GrassEdge1,
        "grass_edge_2" => GrassEdge2, "grass_hills" => GrassHills, "grass_hills_edge_1" => GrassHillsEdge1,
        "grass_hills_edge_2" => GrassHillsEdge2, "soil_light" => SoilLight, "soil_dark" => SoilDark,
        "coal" => CoalVein, "copper_ore" => CopperVein, "tin_ore" => TinVein, "iron_ore" => IronVein,
        "silver_ore" => SilverVein, "gold_ore" => GoldVein, "color_water" => WaterDeep,
        "color_water_lowered" => WaterShallow, _ => return None,
    })
}

impl VoxelWorld {
    //种子、选址和挂载内容相同，开局、读档和联机重建会得到同一份地标地形。
    pub(crate) fn place_scenery(&mut self, offset: IVec2, bp: &VanillaWorldBlueprint, catalog: &Landmarks) -> Vec<Marker> {
        let mut markers = Vec::new();
        let seed = bp.seed;
        let biome = bp.biome;
        let profile = bp.profile;
        let mut rng = seed ^ (offset.x as u32).rotate_left(7) ^ (offset.y as u32).rotate_left(17) ^ 0x6d2b79f5;
        let mut rand = |n: u32| { rng = rng.wrapping_mul(1664525).wrapping_add(1013904223); ((u64::from(rng) * u64::from(n)) >> 32) as u32 };
        let mut used = HashSet::new();
        let mut tags: HashMap<_, _> = catalog.terrain_tags.iter()
            .filter_map(|(k,t)| material(t).map(|v| (*k, (v, false)))).collect();
        tags.extend(catalog.entities.iter().filter_map(|(k, e)| material(e.tag).map(|v| (*k, (v, true)))));
        let mimic = catalog.terrain_tags.iter().find_map(|(c,t)| (t == "color_mimic_tag").then_some(*c));
        let tile = MAP_TILE as i32;
        for tz in 0..self.size_z()/tile {
            for tx in 0..self.size_x()/tile {
                if rand(3) == 0 { continue; }
                for _ in 0..8 {
                    let x = tx * tile + tile/4 + rand((tile/2) as u32) as i32;
                    let z = tz * tile + tile/4 + rand((tile/2) as u32) as i32;
                    if (x-self.size_x()/2).abs().max((z-self.size_z()/2).abs()) < 100 { continue; }
                    let col = sample_blueprint_column(bp, x + offset.x, z + offset.y);
                    if !self.is_dry_ground(x, z) { continue; }
                    let habitat = match col.kind {
                        TerrainKind::Water => continue, TerrainKind::Mountains => "mountains",
                        TerrainKind::Foothills => "foothills", TerrainKind::Plains if col.forest_density >= 2 => "forest",
                        TerrainKind::Plains => "plains",
                    };
                    let eligible = |(i, l): &(usize, &sh_assets::vanilla::landmarks::Landmark)|
                        !used.contains(i) && l.supports(biome) && l.weight > 0 && (l.habitats.is_empty() || l.habitats.iter().any(|h| h == habitat));
                    let pool = catalog.entries.iter().enumerate().filter(eligible);
                    let total = pool.clone().map(|(_,l)| l.weight).sum::<u32>();
                    if total == 0 { continue; }
                    let mut ticket = rand(total);
                    let Some((index, landmark)) = pool.into_iter().find(|(_,l)| {
                        if ticket < l.weight { true } else { ticket -= l.weight; false }
                    }) else { continue; };
                    let y = self.surface_y(x,z).unwrap();
                    let turns = landmark.rotation.unwrap_or_else(|| rand(4) as i32).rem_euclid(4);
                    let [w,h] = landmark.size;
                    let half = if turns % 2 == 0 { IVec2::new(w,h) } else { IVec2::new(h,w) } / 2;
                    let min = IVec2::new(x,z) - half;
                    let max = IVec2::new(x,z) + half;
                    if min.min_element() < 0 || max.x >= self.size_x() || max.y >= self.size_z() { continue; }
                    if landmark.flat && (min.y..=max.y).step_by(4).any(|b| (min.x..=max.x).step_by(4)
                        .any(|a| self.surface_y(a,b).is_none_or(|v| (v-y).abs() > profile.plains.step_size))) { continue; }
                    let model = match catalog.brush(&landmark.brush) {
                        Ok(m) => m, Err(e) => { log::warn!("读取地图地标 {} 失败：{e}", landmark.brush); continue; }
                    };
                    let mask = match landmark.mask.as_deref().map(|p| catalog.brush(p)).transpose() {
                        Ok(m) => m,
                        Err(e) => { log::warn!("无法读取地标 {} 的底材遮罩，{e}", landmark.brush); continue; }
                    };
                    let origin = IVec3::new(x,y+1,z) + landmark.translation;
                    let ground = self.get(x,y,z);
                    let mut bounds = (IVec2::splat(i32::MAX), IVec2::splat(i32::MIN));
                    for matrix in &model.matrices {
                        for (i, &[r,g,b,a]) in matrix.voxels.iter().enumerate() {
                            if a == 0 { continue; }
                            let rgb = [r,g,b];
                            let i = i as u32;
                            let p = matrix.pos + IVec3::new((i%matrix.size[0]) as i32, (i/matrix.size[0]%matrix.size[1]) as i32, (i/matrix.size[0]/matrix.size[1]) as i32);
                            let (dx,dz) = match turns { 1 => (-p.z,p.x), 2 => (-p.x,-p.z), 3 => (p.z,-p.x), _ => (p.x,p.z) };
                            let q = origin + IVec3::new(dx,p.y,dz);
                            if q.y < 1 || !self.in_bounds(q.x,q.y,q.z) { continue; }
                            let (mat, marker, color) = if let Some(&(mat, marker)) = tags.get(&rgb) {
                                (mat, marker, None)
                            } else if Some(rgb) == mimic {
                                (ground, false, None)
                            } else {
                                let mat = mask.as_ref().and_then(|m| mask_color(m, p))
                                    .and_then(|c| tags.get(&c)).map_or(VoxelMaterial::Dirt, |v| v.0);
                                (mat, false, Some(rgb))
                            };
                            let old = self.get(q.x, q.y, q.z);
                            if old == VoxelMaterial::Bedrock || (old == mat && !marker && color.is_none()) { continue; }
                            if marker {
                                markers.push(Marker { cell: q, color: rgb, angle: -turns * 90 });
                            }
                            let chunk = q / CHUNK_SIZE as i32;
                            let local = q % CHUNK_SIZE as i32;
                            let at = self.chunk_index(chunk.x as usize,chunk.y as usize,chunk.z as usize);
                            self.chunks[at].set_local(local.x as usize,local.y as usize,local.z as usize,mat);
                            if color.is_some() {
                                let index = super::VoxelChunk::idx(local.x as usize, local.y as usize, local.z as usize);
                                self.chunks[at].set_landmark_color(index, color);
                            }
                            let column = IVec2::new(q.x,q.z);
                            bounds = (bounds.0.min(column),bounds.1.max(column));
                        }
                    }
                    if bounds.0.x > bounds.1.x { continue; }
                    let width = self.size_x() as usize;
                    for b in bounds.0.y..=bounds.1.y { for a in bounds.0.x..=bounds.1.x {
                        let top = (1..self.size_y()).rev().find(|&j| self.get(a,j,b).is_solid()).unwrap_or(0);
                        self.surface_cache[a as usize + b as usize * width] = top;
                    } }
                    self.scenery_footprints.push(bounds);
                    if landmark.unique { used.insert(index); }
                    break;
                }
            }
        }
        markers
    }
}

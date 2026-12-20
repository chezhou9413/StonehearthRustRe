use sh_assets::i18n as lang;
use std::{collections::hash_map::Entry, sync::Arc};
use glam::{IVec2, IVec3};
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::geomancy::{Geomancy, TerrainShape};
use sh_assets::vanilla::landmarks::{Landmarks, ScenarioKind};

use crate::geomancy::Marker;
use super::{CHUNK_SIZE, VanillaWorldBlueprint, VoxelMaterial, VoxelWorld};

mod selector;

//保存尚未发现的场景位置，画刷从本次世界的资源目录取用。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(crate) struct Site {
    pub index: usize,
    pub origin: IVec2,
    pub angle: i32,
}

impl Site {
    //场景内坐标从一开始，取中心后转为世界坐标。
    pub(crate) fn center(self, terrain: &VoxelWorld, size: IVec2) -> Option<IVec3> {
        let p = self.origin + (size / 2 - IVec2::ONE).max(IVec2::ZERO);
        Some(IVec3::new(p.x, terrain.surface_y(p.x, p.y)? + 1, p.y))
    }
}

//立即生成的地形写入基础地图，实体只在开新局时创建一次。
#[derive(Default)]
pub(crate) struct Scenery {
    pub markers: Vec<Marker>,
    pub sites: Vec<Site>,
}

//把场景标记表的地层名称映射到模拟可开挖的材质。
pub(crate) fn material(tag: &str, catalog: &Landmarks) -> Option<VoxelMaterial> {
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
        "color_water_lowered" => WaterShallow,
        _ => super::MINERALS[catalog.minerals.iter().position(|m| m.tag == tag)?],
    })
}

impl VoxelWorld {
    //相同的地下画刷只解码一次。发现之前不改地形，也不生成可拾取物。
    pub(crate) fn place_scenery(&mut self, offset: IVec2, bp: &VanillaWorldBlueprint, catalog: &Landmarks) -> Scenery {
        let sites = selector::select(IVec2::new(self.size_x(), self.size_z()), offset, bp, catalog);
        let mut out = Scenery::default();
        for site in sites {
            let spec = &catalog.entries[site.index];
            let ScenarioKind::Brush { brush, mask, translation, .. } = &spec.kind else {
                out.sites.push(site);
                continue;
            };
            let effect = || Geomancy::Landmark {
                brush: brush.clone(), mask: mask.clone(), translation: *translation, scale: 1.0, rotation: 0,
            };
            if catalog.categories[spec.category].revealed {
                if let Entry::Vacant(slot) = self.reveal_shapes.entry(site.index) {
                    match TerrainShape::compile(&effect(), catalog) {
                        Ok(shape) => { slot.insert(Arc::new(shape)); }
                        Err(e) => { log::error!("{}", lang::trf("sim.voxel_world.underground_landmarks_loading_failed", &[format_args!("{brush}"), format_args!("{e}")])); continue; }
                    }
                }
                out.sites.push(site);
            } else {
                let Some(origin) = site.center(self, spec.size) else { continue };
                match TerrainShape::compile(&effect(), catalog) {
                    Ok(shape) => self.paint_scenery(&shape, origin, site.angle, &mut out.markers, catalog),
                    Err(e) => log::error!("{}", lang::trf("sim.voxel_world.surface_landmarks_loading_failed", &[format_args!("{brush}"), format_args!("{e}")])),
                }
            }
        }
        out
    }

    //基础地形直接写入区块，统一重算受影响的地表高度，不产生存档差分。
    fn paint_scenery(&mut self, shape: &TerrainShape, origin: IVec3, angle: i32,
        markers: &mut Vec<Marker>, catalog: &Landmarks) {
        let ground = self.get(origin.x, origin.y - 1, origin.z);
        let world = |p| origin + TerrainShape::turn(p, angle);
        let mut min = IVec2::MAX;
        let mut max = IVec2::MIN;
        for layer in &shape.layers {
            let mat = if layer.tag == "color_mimic_tag" { ground }
                else if let Some(mat) = material(&layer.tag, catalog) { mat }
                else { log::warn!("{}", lang::trf("sim.voxel_world.could_identify_landmark_layer", &[format_args!("{}", layer.tag)])); continue; };
            for &p in &layer.cells {
                let q = world(p);
                if q.y < 1 || !self.in_bounds(q.x, q.y, q.z) || self.get(q.x, q.y, q.z) == VoxelMaterial::Bedrock { continue; }
                let [x, y, z] = q.to_array().map(|v| v as usize);
                let index = self.chunk_index(x / CHUNK_SIZE, y / CHUNK_SIZE, z / CHUNK_SIZE);
                let chunk = &mut self.chunks[index];
                let (x, y, z) = (x % CHUNK_SIZE, y % CHUNK_SIZE, z % CHUNK_SIZE);
                chunk.set_local(x, y, z, mat);
                if layer.color.is_some() { chunk.set_landmark_color(super::VoxelChunk::idx(x, y, z), layer.color); }
                let column = IVec2::new(q.x, q.z);
                min = min.min(column);
                max = max.max(column);
            }
        }
        if min.cmpgt(max).any() { return; }
        markers.extend(shape.markers.iter().filter_map(|&(p, color)| {
            let cell = world(p);
            (cell.y > 0 && self.in_bounds(cell.x, cell.y, cell.z)).then_some(Marker { cell, color, angle })
        }));
        let width = self.size_x() as usize;
        for z in min.y..=max.y {
            for x in min.x..=max.x {
                let top = (1..self.size_y()).rev().find(|&y| self.get(x, y, z).is_solid()).unwrap_or(0);
                self.surface_cache[x as usize + z as usize * width] = [top as u16; 2];
            }
        }
        self.scenery_footprints.push((min, max));
    }
}

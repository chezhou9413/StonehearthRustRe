use sh_assets::i18n::{self as lang, ExpectText as _};
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::geomancy::{Geomancy, TerrainShape};

use crate::voxel_world::{NAV_BUILT_SOLID, NAV_ENTITY_BLOCKED, VoxelMaterial as Material, scenery::material};
use crate::{GameWorld, SimEvent};

mod markers;
mod ore;
pub(crate) use markers::Marker;

impl crate::Citizen {
    //角色按当前外观取施法时长。没有单独施法轨道的种族沿用人形动作时钟。
    pub fn geomancer_cast_seconds(&self, catalog: &sh_assets::defs::ResourceCatalog) -> f32 {
        let clips = &catalog.vanilla.as_ref().expect_text("sim.geomancy.geologist_needs_do_something").geomancer_cast;
        if self.race == crate::CitizenRace::Rabbit { return clips.rabbit.end; }
        if crate::HumanAppearanceSpec::decode(self.appearance_id).is_female { clips.female.end } else { clips.male.end }
    }
}

//持续工作的补片和水石保留实体，一次性召唤物成功才消耗。
pub(crate) enum InstallationEffect {
    Installed,
    Consumed,
    Rejected,
}

//地形补片每隔一段游戏时间沿方形螺旋填一格。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct TerrainPatch {
    origin: IVec3,
    material: u8,
    index: u32,
    limit: u32,
    elapsed: f32,
    interval: f32,
}

//第零格为放置点，每一圈依次走北、东、南、西四条边。
fn spiral(index: u32) -> IVec3 {
    if index == 0 { return IVec3::ZERO; }
    let r = (((index as f32).sqrt() - 1.0) * 0.5).floor() as i32 + 1;
    let a = (index as i32 - 4 * r * (r - 1)) % (r * 8);
    let t = a % (2 * r) - r;
    match a / (2 * r) {
        0 => IVec3::new(t, 0, -r),
        1 => IVec3::new(r, 0, t),
        2 => IVec3::new(-t, 0, r),
        _ => IVec3::new(-r, 0, -t),
    }
}

impl crate::building::PlacedFurniture {
    //只有带召唤石放置标签的物品由地术师施法，普通干湿石由工人安装。
    pub fn requires_geomancer(&self, catalog: &sh_assets::defs::ResourceCatalog) -> bool {
        catalog.find(&self.uri).is_some_and(|id| catalog.get(id).meta.summon_stone)
    }

    //持续生成地形时，召唤石留在原地，不能移动或回收。
    pub fn is_patch_stone(&self, catalog: &sh_assets::defs::ResourceCatalog) -> bool {
        self.built && catalog.find(&self.uri)
            .is_some_and(|id| matches!(catalog.get(id).meta.geomancy, Some(Geomancy::Patch { .. })))
    }
}

impl GameWorld {
    //已建结构、不可替换的实体及基岩不参与地标地形替换。
    fn cast_cell(&mut self, p: IVec3, mat: Material, color: Option<[u8; 3]>) -> bool {
        if p.y < 1 || !self.terrain.in_bounds(p.x, p.y, p.z)
            || self.terrain.nav_flags(p.x, p.y, p.z) & (NAV_BUILT_SOLID | NAV_ENTITY_BLOCKED) != 0
        {
            return false;
        }
        let old = self.terrain.get(p.x, p.y, p.z);
        if old == Material::Bedrock { return false; }
        if old == mat {
            if !self.terrain.set_landmark_color(p, color) { return false; }
            self.record_voxel_diff(p, mat);
            return true;
        }
        if !self.set_terrain_voxel(p, mat) { return false; }
        if color.is_some() && self.terrain.set_landmark_color(p, color) { self.remember_voxel(p, mat); }
        true
    }

    //在地术师真正施法时复查订单，失败时由交付方归还实物。
    pub(crate) fn activate_geomancer_stone(&mut self, owner: u8, uri: &str, cell: IVec3,
        yaw: f32, blueprint: Option<usize>) -> InstallationEffect {
        use InstallationEffect::*;
        let Some(kind) = self.resources.find(uri) else { return Installed; };
        let meta = &self.resources.get(kind).meta;
        if let Some(spec) = meta.golem {
            //正常交付使用蓝图收到的那件成品，开发者直接放置没有来源物品。
            let (quality, maker, component_id) = blueprint.map(|i| {
                let f = &self.furniture[i];
                (f.quality, f.maker, f.component_id)
            }).unwrap_or_default();
            self.awaken_golem(owner, crate::DeployedGolem { kind, quality, maker, component_id }, spec, cell, yaw);
            return Consumed;
        }
        let Some(effect) = &meta.geomancy else { return Installed; };
        if matches!(effect, Geomancy::Water { .. }) { return Installed; }
        let pending = blueprint.map(|i| self.furniture[i].id);
        if pending.is_some() && !self.installation_fits(kind, cell, yaw, None, None, pending) {
            return Rejected;
        }
        let below = self.terrain.get(cell.x, cell.y - 1, cell.z);
        let changed = match effect {
            Geomancy::Water { .. } => unreachable!(),
            Geomancy::Patch { tag, limit, interval_hours } => {
                let mat = match tag {
                    Some(tag) => self.terrain_material(tag),
                    None => below.is_solid().then_some(below),
                };
                let Some(mat) = mat else { return Rejected; };
                let interval = interval_hours * crate::calendar::SIM_SECONDS_PER_HOUR;
                if interval <= 0.0 || *limit == 0 { return Rejected; }
                self.terrain_patches.push(TerrainPatch {
                    origin: cell, material: mat as u8, index: 0, limit: *limit, elapsed: 0.0, interval,
                });
                return Installed;
            }
            Geomancy::Block { .. } | Geomancy::Landmark { .. } => {
                let Some(shape) = meta.terrain_shape.clone() else { return Rejected; };
                let angle = (yaw / std::f32::consts::FRAC_PI_2).round() as i32 * 90;
                self.cast_landmark(owner, &shape, cell, angle, below)
            }
            Geomancy::Vein { tag, count, length, radius, lode } => {
                let Some(mat) = self.terrain_material(tag) else { return Rejected; };
                self.summon_ore(cell, mat, *count, *length, *radius, *lode)
            }
        };
        if changed { Consumed } else { Rejected }
    }

    //地卜师与地图生成共用本局的扩展地层目录。
    pub fn terrain_material(&self, tag: &str) -> Option<Material> {
        material(tag, &self.resources.vanilla.as_ref()?.landmarks)
    }

    //地标的地形、水体与实体使用同一个旋转中心。
    pub(crate) fn cast_landmark(&mut self, owner: u8, shape: &TerrainShape, origin: IVec3, angle: i32, below: Material) -> bool {
        let world_cell = |p| origin + TerrainShape::turn(p, angle);
        let mut changed = false;
        for layer in &shape.layers {
            let tag = &layer.tag;
            let mat = if tag == "color_mimic_tag" { below }
                else if let Some(mat) = self.terrain_material(tag) { mat }
                else { log::warn!("{}", lang::trf("sim.geomancy.i_t_identify_landmark_material", &[format_args!("{tag}")])); continue; };
            for &p in &layer.cells {
                changed |= self.cast_cell(world_cell(p), mat, layer.color);
            }
        }
        let markers = shape.markers.iter().map(|&(p, color)| Marker { cell: world_cell(p), color, angle });
        changed |= self.place_landmark_entities(Some(owner), markers);
        changed
    }

    //补片逐格遵守摆放权限。地表分区不能遮挡地底或楼上的另一层。
    fn patch_zone_blocked(&self, p: IVec3) -> bool {
        let rules = self.resources.construction_rules().placement;
        !rules.stockpile_allows_items && self.stockpile_zone_at(p).is_some()
            || !rules.field_allows_items && self.farm_lookup.contains_key(&p)
            || !rules.pasture_allows_items && self.pasture_zones.iter().any(|zone| zone.contains(p))
            || !rules.trapping_allows_items && self.trapping_zones.iter().any(|zone| zone.contains(p))
    }

    //跳过实心格和占地，不让单个障碍中止后面的补片。
    pub(crate) fn step_terrain_patches(&mut self, dt: f32) {
        if self.terrain_patches.is_empty() { return; }
        let mut patches = std::mem::take(&mut self.terrain_patches);
        patches.retain_mut(|patch| {
            patch.elapsed += dt;
            if patch.elapsed < patch.interval { return true; }
            let Some(index) = self.furniture.iter().position(|f| f.cell == patch.origin && f.is_patch_stone(&self.resources))
                else { return false; };
            while patch.elapsed >= patch.interval && patch.index < patch.limit {
                patch.elapsed -= patch.interval;
                while patch.index < patch.limit {
                    let p = patch.origin + spiral(patch.index);
                    patch.index += 1;
                    //铺设到坡边时，旁边低处的居民也需要头顶净空。
                    let obstructs = |feet: IVec3| feet.x == p.x && feet.z == p.z
                        && (0..self.terrain.stand_clearance(feet)).contains(&(p.y - feet.y));
                    if self.terrain.is_blocked(p.x, p.y, p.z)
                        || self.citizens.iter().any(|c| obstructs(c.cell_pos())
                            || c.build_stand().is_some_and(|(_, stand)| obstructs(stand)))
                        || self.patch_zone_blocked(p)
                        || self.unfinished_buildings().any(|site|
                            p.cmpge(site.origin).all() && p.cmplt(site.origin + site.size).all())
                        || self.furniture.iter().enumerate().any(|(i, f)| i != index && f.covers_cell(&self.resources, p)) {
                        continue;
                    }
                    if self.cast_cell(p, Material::from_u8(patch.material), None) {
                        self.events.push(SimEvent::TerrainPatchSpawn { pos: p.as_vec3() + Vec3::splat(0.5) });
                        break;
                    }
                }
            }
            if patch.index < patch.limit { return true; }
            self.remove_furniture_raw(index);
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
            self.ledger.mark_dirty();
            false
        });
        self.terrain_patches = patches;
    }
}

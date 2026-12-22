use sh_assets::i18n as lang;
use std::sync::Arc;

use glam::{IVec3, Vec3};
use sh_assets::building_template::{CompiledBlueprint, TowerLayout};
use sh_assets::defs::{CropCatalog, ResourceCatalog};

use crate::scheduler::{drop_cells, place_owned_resource};
use crate::storage::ItemQuality;
use crate::{BlueprintMode, GameWorld, JobId, WorkOrderFlags};

impl GameWorld {
    //固定地图和出发位置，保留正常的领料、施工、装配和撤架流程。
    pub fn new_construction_test(resources: Arc<ResourceCatalog>, crops: Arc<CropCatalog>,
        templates: &[CompiledBlueprint], layout: Option<TowerLayout>,
        progress: impl Fn(f32, &'static str)) -> Result<(Self, u32), String> {
        progress(0.10, lang::tr("sim.stress_world.construction_test_site_under_way"));
        let tower = layout.map(|plan| plan.compile(&resources)).transpose()?;
        let (crew, chunks_y, seed) = if let Some(bp) = &tower {
            //留出地基和屋顶施工净空。
            (50, (bp.size.y as usize + 16).div_ceil(crate::voxel_world::CHUNK_SIZE), 0xB017_0050)
        } else {
            (20, 2, 0xB017_0020)
        };
        let (mut world, x, y, z) = Self::new_superflat_stress_base(8, chunks_y, lang::tr("sim.stress_world.construction_test_sites"), seed, resources, crops);
        world.tower_test = tower.is_some();
        let camp = IVec3::new(x, y, z);
        world.populate_camp_props(0, camp, camp + IVec3::Z * 5, 0);

        progress(0.30, lang::tr("sim.stress_world.we_re_middle_builder"));
        //工地砌筑和配件安装分别读取核心包的分工，门窗与家具需要安装权限。
        let rules = world.resources.labor_rules();
        let mut orders = WorkOrderFlags { build: false, haul: false, mine: false, job: false };
        orders.enable(rules.build.order);
        orders.enable(rules.placement.order);
        for i in 0..crew {
            world.spawn_single_citizen(0, lang::trf("sim.stress_world.construction_workers", &[format_args!("{:02}", i + 1)]), lang::tr("sim.stress_world.worker").to_owned())
                .ok_or(lang::tr("sim.stress_world.s_ground_around_camp_workers"))?;
            if world.tower_test && i == 0 {
                //炮台在提交图纸时就要占用工程师名额。
                world.complete_promotion(i, JobId::Engineer, None);
                world.dev_level_job(i, true);
            }
            let c = &mut world.citizens[i];
            if world.tower_test {
                c.food_energy = c.max_food_energy(world.resources.meal_rules());
                c.sleepiness = 0.0;
            }
            c.pos = (camp + IVec3::new(i as i32 % 10 - 5, 0, i as i32 / 10 - 3 - crew as i32 / 10)).as_vec3()
                + Vec3::new(0.5, 0.0, 0.5);
            c.work_orders = orders;
        }

        progress(0.52, lang::tr("sim.stress_world.validation_buildings_doors_windows_furniture"));
        let plans = if let Some(bp) = &tower {
            vec![bp]
        } else {
            let mut inns: Vec<_> = templates.iter().filter(|bp| !bp.meta.is_custom && bp.fixtures.len() >= 12
                && bp.fixtures.iter().any(|f| f.uri.contains("bed"))).collect();
            inns.sort_by_key(|bp| (bp.id != "black_forest_inn", std::cmp::Reverse(bp.fixtures.len()), &bp.id));
            inns
        };
        let mut chosen = Err(lang::tr("sim.stress_world.construction_tests_lacked_building_templates").to_owned());
        for bp in plans {
            let origin = IVec3::new(x - bp.size.x / 2, y - i32::from(bp.sunk_floor), z - bp.size.z - 9);
            match world.submit_blueprint(0, None, bp, origin, BlueprintMode::Start { auto_queue: false }) {
                Ok(id) => { chosen = Ok(id); break; }
                Err(reason) => {
                    let error = lang::trf("sim.stress_world.t_get_started", &[format_args!("{}", bp.display_name), format_args!("{reason}")]);
                    log::warn!("{error}");
                    chosen = Err(error);
                }
            }
        }
        let site_id = chosen?;
        progress(0.76, lang::tr("sim.stress_world.preparation_building_materials_room_furniture"));
        world.stock_construction_test(camp)?;
        world.time_scale = 2.0;
        progress(1.0, lang::tr("sim.stress_world.construction_test_site_place"));
        Ok((world, site_id))
    }

    //按蓝图逐件备货。多人分开持有余料时，每种用到的建材再给每人留一件。
    fn stock_construction_test(&mut self, camp: IVec3) -> Result<(), String> {
        let site = &self.buildings[0];
        let crew = self.citizens.len();
        let mut stock = Vec::new();
        let costs = self.resources.building_costs(&site.remaining_voxels(&self.resources));
        for (mat, count) in self.resources.building_materials().zip(costs) {
            if count == 0 { continue; }
            let id = self.resources.building_resource(mat).id;
            stock.extend(std::iter::repeat_n((id, ItemQuality::Normal), count as usize + crew));
        }
        for f in &site.fixtures {
            let id = self.resources.find(&f.uri).ok_or_else(|| lang::trf("sim.stress_world.accessories_found", &[format_args!("{}", f.uri)]))?;
            stock.push((id, f.requested_quality().unwrap_or(ItemQuality::Normal)));
        }
        if !self.tower_test && let Some(berry) = self.resources.find("berry") {
            stock.extend(std::iter::repeat_n((berry, ItemQuality::Normal), crew * 2));
        }
        let cells = if self.tower_test {
            //同类材料交替摆在东西两侧，入口和脚手架外圈留作通道。
            let center = site.origin + IVec3::new(site.size.x / 2, 0, site.size.z / 2);
            let offset = site.size.x / 2 + 5;
            (0..stock.len()).map(|i| {
                let n = (i / 2) as i32;
                let side = if i % 2 == 0 { -1 } else { 1 };
                center + IVec3::new(side * (offset + n / 32), 0, n % 32 - 16)
            }).take_while(|p| self.terrain.in_bounds(p.x, p.y, p.z)).collect()
        } else {
            drop_cells(self, camp + IVec3::X * 9, stock.len(), Some(0))
        };
        if cells.len() != stock.len() { return Err(lang::tr("sim.stress_world.test_site_did_have_enough").to_owned()); }
        for ((kind, quality), cell) in stock.into_iter().zip(cells) {
            let i = place_owned_resource(self, kind, cell, None, Some(0));
            self.dropped_items[i].quality = quality;
        }
        Ok(())
    }
}

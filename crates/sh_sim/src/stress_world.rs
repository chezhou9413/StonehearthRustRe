use sh_assets::i18n::{self as lang, ExpectText as _};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use glam::{IVec2, IVec3, Vec3};
use sh_assets::building_template::CompiledBlueprint;
use sh_assets::defs::{CropCatalog, CropId, ResourceCatalog};
use sh_assets::palette::{BiomeKind, Season};

mod construction;

use crate::calendar::GameCalendar;
use crate::campaigns::CampaignState;
use crate::combat::{EquippedGear, citizen_max_hp};
use crate::crafting::WorkshopQueue;
use crate::ecology::{TownProgression, WeatherKind};
use crate::embark::{CitizenGender, GameModeKind, KingdomKind, TraitId};
use crate::entity::{AnimState, Citizen, CitizenRace, CitizenTask, OutfitStyle};
use crate::jobs::{JobId, WorkOrderFlags};
use crate::multiplayer::{ConnectedPlayer, MultiplayerSettings};
use crate::nav::{FailureCooldowns, SpatialGrid, TopologyRegions};
use crate::resources::HarvestKind;
use crate::storage::TownInventoryLedger;
use crate::voxel_world::VoxelWorld;
use crate::world::GameWorld;

// 压力测试场景类型
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StressScenario {
    #[default]
    Colony500,
    Battle500v500,
}

// 超平坦压力测试的初始规划规模统计
#[derive(Debug, Clone, Copy, Default)]
pub struct StressColonyInit {
    pub scenario: StressScenario,
    pub map_size_xz: i32,
    pub citizens_spawned: usize,
    pub hostiles_spawned: usize,
    pub knights_spawned: usize,
    pub footmen_spawned: usize,
    pub archers_spawned: usize,
    pub clerics_spawned: usize,
    pub buildings_placed: usize,
    pub building_voxels_total: usize,
    pub farm_zones_created: usize,
    pub farm_plots_total: usize,
    pub harvest_nodes_total: usize,
    pub harvest_marked_initial: usize,
}

impl GameWorld {
    // 构造超平坦压测共用基础世界，统一初始化地形、营地中心与零干扰和平规则
    pub(crate) fn new_superflat_stress_base(
        chunks_xz: usize,
        chunks_y: usize,
        town_name: &str,
        seed: u32,
        resources: Arc<ResourceCatalog>,
        crops: Arc<CropCatalog>,
    ) -> (Self, i32, i32, i32) {
        let terrain = VoxelWorld::generate_superflat(chunks_xz, chunks_y, chunks_xz);
        let cx = terrain.size_x() / 2;
        let cz = terrain.size_z() / 2;
        let camp_y = terrain.surface_y(cx, cz).unwrap_or(6) + 1;
        let camp_center = Vec3::new(cx as f32 + 0.5, camp_y as f32, cz as f32 + 0.5);

        let host_player = ConnectedPlayer::host_default(
            town_name.to_string(),
            KingdomKind::Ascendancy,
            camp_center.to_array(),
            9999,
        );
        let world = Self {
            recipe_book: crate::crafting::RecipeBook::compile(&resources),
            job_levels: crate::job_benefits::JobLevels::compile(&resources, &crops),
            resources: resources.clone(),
            crops,
            kingdom: KingdomKind::Ascendancy,
            biome: BiomeKind::TEMPERATE,
            game_mode: GameModeKind::Peaceful,
            town_name: town_name.to_string(),
            world_seed: seed,
            gold: 9999,
            terrain,
            props: Vec::new(),
            harvest_nodes: Vec::new(),
            harvest_index: Default::default(),
            dropped_items: Default::default(),
            stockpile_zones: Vec::new(),
            stockpile_slots: Vec::new(),
            farm_zones: Vec::new(),
            farm_plots: Vec::new(),
            crop_growth: Default::default(),
            farm_requests: vec![false],
            growing_saplings: Vec::new(),
            buildings: Default::default(),
            furniture: Vec::new(),
            mechanical: Default::default(),
            citizens: Default::default(),
            events: Vec::new(),
            mod_counters: HashMap::new(),
            mod_state: Default::default(),
            pending_mod_events: Vec::new(),
            calendar: GameCalendar::new(Season::Spring),
            viewer: 0,
            crafted_items: HashMap::new(),
            maker_names: Vec::new(),
            workshops: vec![WorkshopQueue::default(); JobId::count(&resources)],
            mining_zones: Vec::new(),
            standalone_ladders: Vec::new(),
            trapping_zones: Vec::new(),
            towns: vec![crate::town::TownState::new(0)],
            remote_crews: Default::default(),
            journal_deck: Default::default(),
            mp_settings: MultiplayerSettings::default(),
            single_player_limit: None,
            players: vec![host_player],
            walkers: Default::default(),
            fireballs: Vec::new(),
            drake_ready: Default::default(),
            chat_log: Vec::new(),
            signal_pings: Vec::new(),
            pending_trades: Vec::new(),
            voxel_diffs: Default::default(),
            pending_net_voxel_diffs: Default::default(),
            net_broadcast_active: false,
            hostiles: Default::default(),
            enemy_camps: Vec::new(),
            campaigns: CampaignState::default(),
            projectiles: Vec::new(),
            flight_removals: Default::default(),
            melee_strikes: Vec::new(),
            enemy_memory: Default::default(),
            weather: WeatherKind::Sunny,
            terrain_visibility: Vec::new(),
            weather_forecast: [WeatherKind::Sunny; 3],
            weather_events: Default::default(),
            tutorial: crate::tutorial::IntroTutorial::Inactive,
            wild_critters: Vec::new(),
            wildlife: Default::default(),
            travelers: Vec::new(),
            pasture_zones: Vec::new(),
            livestock: Vec::new(),
            herd_rows: Default::default(),
            traders: Vec::new(),
            town_progression: TownProgression::default(),
            bulletins: Vec::new(),
            survival_sample_timer: 0.0,
            raid_timer: 0.0,
            wave_counter: 0,
            water_queue: VecDeque::new(),
            water_queued: HashSet::new(),
            water_mass: HashMap::new(),
            water_work: Default::default(),
            water_tick_accum: 0.0,
            water_ticks: 0,
            wetting: Default::default(),
            terrain_patches: Vec::new(),
            installation_site_revision: None,
            season: Season::Spring,
            tower_test: false,
            paused: false,
            time_scale: 1.0,
            sim_time: 0.0,
            tick_count: 0,
            tick_accum: 0.0,
            dispatch_deadline: None,
            landing_norm: [0.5, 0.5],
            map_options: Default::default(),
            is_camp_placed: true,
            pending_embark: None,
            camp_center,
            ledger: TownInventoryLedger::default(),
            equipment_dirty: true,
            gear_requests: Default::default(),
            topology: TopologyRegions::default(),
            spatial: SpatialGrid::default(),
            cooldowns: FailureCooldowns::default(),
            failed_scratch: Vec::new(),
            rev_world_state: 1,
            stockpile_lookup: Default::default(),
            farm_lookup: Default::default(),
            dispatch_cursor: 0,
            job_requests: vec![Default::default()],
            labor_requests: vec![Default::default()],
            next_entity_id: 1,
            next_order_id: 1,
            rng_state: seed,
        };
        (world, cx, camp_y, cz)
    }

    //构建 704×704 巨大超平坦殖民地，自动规划 500 小人、12 座建筑、16 块大农田与外环丰茂采摘林矿
    pub fn new_stress_colony(
        resources: Arc<ResourceCatalog>,
        crops: Arc<CropCatalog>,
        templates: &[CompiledBlueprint],
        on_progress: impl Fn(f32, &'static str),
    ) -> (Self, StressColonyInit) {
        on_progress(0.08, lang::tr("sim.stress_world.s_laying_x"));
        let (mut world, cx, camp_y, cz) =
            Self::new_superflat_stress_base(44, 2, lang::tr("sim.stress_world.super_colonies"), 0x57A5_5001, resources, crops);

        //在广场周围布置营地、仓库和起始材料。
        on_progress(0.24, lang::tr("sim.stress_world.planning_under_way_central_square"));
        world.populate_camp_props(0, IVec3::new(cx, camp_y, cz), IVec3::new(cx, camp_y, cz + 5), 0);
        let stockpiles = [
            (IVec2::new(cx - 26, cz - 14), IVec2::new(cx - 8, cz - 4)),
            (IVec2::new(cx + 8, cz - 14), IVec2::new(cx + 26, cz - 4)),
            (IVec2::new(cx - 26, cz + 4), IVec2::new(cx - 8, cz + 14)),
            (IVec2::new(cx + 8, cz + 4), IVec2::new(cx + 26, cz + 14)),
            (IVec2::new(cx - 12, cz - 28), IVec2::new(cx + 12, cz - 18)),
            (IVec2::new(cx - 12, cz + 18), IVec2::new(cx + 12, cz + 28)),
        ];
        for (a, b) in stockpiles {
            world.create_stockpile_rect(a, b);
        }
        for (key, amount) in [("wood", 48usize), ("stone", 36), ("berry", 28)] {
            if let Some(res_id) = world.resources.find(key) {
                world.spawn_resource_drops(IVec2::new(cx, cz + 6), res_id, amount);
            }
        }

        //东西两侧的农田轮流种植不同作物。
        on_progress(0.42, lang::tr("sim.stress_world.sixteen_large_agricultural_fields_being"));
        let crop_count = world.crops.len().max(1);
        let mut farm_idx = 0usize;
        for &side in &[-1i32, 1i32] {
            for col in 0..2i32 {
                for row in 0..4i32 {
                    let fx = if side < 0 {
                        cx - 50 - col * 19
                    } else {
                        cx + 37 + col * 19
                    };
                    let fz = cz - 34 + row * 18;
                    if let Some(zone_id) =
                        world.create_farm_rect(IVec2::new(fx, fz), IVec2::new(fx + 10, fz + 10))
                    {
                        world.set_farm_crop(zone_id, Some(CropId((farm_idx % crop_count) as u16)));
                        farm_idx += 1;
                    }
                }
            }
        }

        //沿南北大道放置建筑并启动施工。
        on_progress(0.60, lang::tr("sim.stress_world.we_re_middle_north_south"));
        let mut buildings_placed = 0usize;
        if !templates.is_empty() {
            let slots = [
                IVec2::new(cx - 64, cz - 92),
                IVec2::new(cx - 18, cz - 92),
                IVec2::new(cx + 30, cz - 92),
                IVec2::new(cx - 64, cz - 56),
                IVec2::new(cx - 18, cz - 56),
                IVec2::new(cx + 30, cz - 56),
                IVec2::new(cx - 64, cz + 38),
                IVec2::new(cx - 18, cz + 38),
                IVec2::new(cx + 30, cz + 38),
                IVec2::new(cx - 64, cz + 74),
                IVec2::new(cx - 18, cz + 74),
                IVec2::new(cx + 30, cz + 74),
            ];
            for (i, origin_xz) in slots.into_iter().enumerate() {
                let bp = &templates[i % templates.len()];
                if let Some(sid) = world.place_building_blueprint(bp, origin_xz) {
                    if let Some(site) = world.buildings.iter_mut().find(|b| b.id == sid) {
                        site.free_build = true;
                    }
                    if let Err(err) = world.start_building_construction(0, sid, false) {
                        log::warn!("{}", lang::trf("sim.stress_world.preset_blueprints_t_get_started", &[format_args!("{sid}"), format_args!("{err}")]));
                    }
                    buildings_placed += 1;
                }
            }
        }

        //在外围放置资源并下达采集和砍伐指令。
        on_progress(0.76, lang::tr("sim.stress_world.they_re_creating_wood_berries"));
        world.populate_stress_harvest_ring(cx, cz);
        let harvest_marked_initial = world.mark_harvest_rect(
            0,
            IVec2::new(cx - 188, cz - 188),
            IVec2::new(cx + 188, cz + 188),
            camp_y,
        );

        //按采集、农耕和施工分组安排居民。
        on_progress(0.90, lang::tr("sim.stress_world.process_regrouping_people_allocating_jobs"));
        world.spawn_stress_citizens(cx, cz, 500);

        let building_voxels_total = world.buildings.iter().map(|b| b.voxels.len()).sum();
        let summary = StressColonyInit {
            scenario: StressScenario::Colony500,
            map_size_xz: world.terrain.size_x(),
            citizens_spawned: world.citizens.len(),
            buildings_placed,
            building_voxels_total,
            farm_zones_created: world.farm_zones.len(),
            farm_plots_total: world.farm_plots.len(),
            harvest_nodes_total: world.harvest_nodes.len(),
            harvest_marked_initial,
            ..StressColonyInit::default()
        };

        on_progress(1.0, lang::tr("sim.stress_world.people_so_flat_measure_colony"));
        (world, summary)
    }

    // 在核心城镇外围环带整齐散布橡树林、浆果园、丝绸草与岩石堆，确保不侵入农田与建筑
    fn populate_stress_harvest_ring(&mut self, cx: i32, cz: i32) {
        let mut occupied: HashSet<(i32, i32)> = HashSet::new();
        let specs: &[(usize, f32, f32, i32, u8)] = &[
            (320, 102.0, 178.0, 5, 0), // 浆果灌木园（近外环，采集高效）
            (220, 104.0, 182.0, 5, 1), // 丝绸草丛
            (320, 118.0, 215.0, 8, 2), // 大橡树林带
            (180, 122.0, 218.0, 7, 3), // 岩石矿带
        ];

        for &(target, r_min, r_max, cell_step, kind_tag) in specs {
            let mut placed = 0usize;
            for _ in 0..(target * 14) {
                if placed >= target {
                    break;
                }
                let angle = self.next_rand_f32() * std::f32::consts::TAU;
                let radius = r_min + self.next_rand_f32() * (r_max - r_min);
                let x = (cx as f32 + angle.cos() * radius).round() as i32;
                let z = (cz as f32 + angle.sin() * radius).round() as i32;
                if x < 16 || z < 16 || x >= self.terrain.size_x() - 16 || z >= self.terrain.size_z() - 16 {
                    continue;
                }
                // 避开南北建筑大道与东西农田翼
                if (x - cx).abs() < 96 && (z - cz).abs() < 104 {
                    continue;
                }
                let grid_key = (x / cell_step, z / cell_step);
                if occupied.contains(&grid_key)
                    || self.surface_stockpile_at(x, z)
                    || self.terrain.surface_y(x, z).is_some_and(|y| self.farm_lookup.contains_key(&IVec3::new(x, y + 1, z)))
                {
                    continue;
                }
                let Some(y) = self.terrain.surface_y(x, z) else { continue; };
                if !self.terrain.is_walkable(x, y + 1, z) {
                    continue;
                }
                let (kind, scale) = match kind_tag {
                    0 => (HarvestKind::BerryBush, 0.16),
                    1 => (HarvestKind::Silkweed, 0.11),
                    2 => (
                        HarvestKind::OakTree((self.next_rand_u32() % 3) as u8),
                        0.80 + self.next_rand_f32() * 0.20,
                    ),
                    _ => {
                        let variant = (self.next_rand_u32() % 6) as usize;
                        let data = self.resources.vanilla.as_ref().expect_text("sim.stress_world.collecting_scene_requires_mass_rock");
                        let terrain = &data.vegetation[self.biome.slot as usize];
                        let species = terrain.sites[usize::from(terrain.rock_sites[variant])].species;
                        let rock = &data.landmarks.flora[usize::from(species)];
                        (HarvestKind::flora(species, rock, 0.0), rock.scale)
                    }
                };
                let yaw = match kind {
                    HarvestKind::Boulder { .. } => 0.0,
                    _ => ((self.next_rand_u32() % 4) as f32) * std::f32::consts::FRAC_PI_2,
                };
                if self.try_spawn_harvest_node(kind, IVec3::new(x, y + 1, z), yaw, scale) {
                    occupied.insert(grid_key);
                    placed += 1;
                }
            }
        }
    }

    // 按采集/农耕/建造三大工种分区集结 500 名居民，确保测试首秒即实现三线满载并行
    fn spawn_stress_citizens(&mut self, cx: i32, cz: i32, total: usize) {
        const NAMES: [&str; 16] = [
            "sim.stress_world.aaron", "sim.stress_world.bran", "sim.stress_world.cedric", "sim.stress_world.doreen", "sim.stress_world.eric", "sim.stress_world.finn", "sim.stress_world.gareth", "sim.stress_world.harold",
            "sim.stress_world.ivan", "sim.stress_world.jonah", "sim.stress_world.kyle", "sim.stress_world.leon", "sim.stress_world.marcus", "sim.stress_world.noah", "sim.stress_world.oliver", "sim.stress_world.roland",
        ];

        for i in 0..total {
            let group = i % 3;
            let (role, x, z) = match group {
                // 农耕组（167 人）：就近分布在东西两翼农田走廊旁
                0 => {
                    let side = if (i / 3) % 2 == 0 { -1 } else { 1 };
                    let lx = cx + side * (32 + ((self.next_rand_u32() % 56) as i32));
                    let lz = cz - 38 + ((self.next_rand_u32() % 76) as i32);
                    ("sim.stress_world.farmer", lx, lz)
                }
                // 采摘伐木组（167 人）：就近分布在城镇外环面向浆果园与橡树林
                1 => {
                    let angle = self.next_rand_f32() * std::f32::consts::TAU;
                    let radius = 84.0 + self.next_rand_f32() * 26.0;
                    let lx = (cx as f32 + angle.cos() * radius).round() as i32;
                    let lz = (cz as f32 + angle.sin() * radius).round() as i32;
                    let r = match (i / 3) % 3 {
                        0 => "sim.stress_world.collector",
                        1 => "sim.stress_world.logger",
                        _ => "sim.stress_world.quarrying",
                    };
                    (r, lx, lz)
                }
                // 建造与搬运组（166 人）：就近分布在南北建筑大道与中央仓储广场
                _ => {
                    let north = (i / 3) % 2 == 0;
                    let lx = cx - 58 + ((self.next_rand_u32() % 116) as i32);
                    let lz = if north {
                        cz - 62 + ((self.next_rand_u32() % 42) as i32)
                    } else {
                        cz + 20 + ((self.next_rand_u32() % 42) as i32)
                    };
                    let r = if (i / 3) % 4 == 0 { "sim.stress_world.movers" } else { "sim.stress_world.construction_workers_2" };
                    (r, lx, lz)
                }
            };

            let x = x.clamp(16, self.terrain.size_x() - 16);
            let z = z.clamp(16, self.terrain.size_z() - 16);
            let y = self.terrain.surface_y(x, z).unwrap_or(6);
            let id = self.alloc_entity_id();
            let gender = if (i & 1) == 0 {
                CitizenGender::Male
            } else {
                CitizenGender::Female
            };
            let appearance_id = match gender {
                CitizenGender::Male => i % 8,
                CitizenGender::Female => 8 + (i % 8),
            };
            let mind = 2 + (self.next_rand_u32() % 5) as u8;
            let body = 3 + (self.next_rand_u32() % 4) as u8;
            let spirit = 2 + (self.next_rand_u32() % 5) as u8;
            let tr = TraitId::ALL[(self.next_rand_u32() as usize) % TraitId::ALL.len()];
            let move_speed = self.resources.careers.hearthling_move_speed;
            let work_speed = 1.0;
            let anim_time = self.next_rand_f32() * 4.0;
            // 错峰极短启动等待，0.6 秒内 500 人平滑展开三线任务而不造成首帧峰值
            let idle_timer = self.next_rand_f32() * 0.6;
            let yaw = self.next_rand_f32() * std::f32::consts::TAU;
            let race = match i % 10 {
                6 | 7 => CitizenRace::Rabbit,
                8 => CitizenRace::Orc,
                9 => CitizenRace::Goblin,
                _ => CitizenRace::Human,
            };
            let job = if role == "sim.stress_world.farmer" {
                JobId::Farmer
            } else if role == "sim.stress_world.construction_workers_2" && (i / 3) % 8 == 0 {
                JobId::Carpenter
            } else if role == "sim.stress_world.quarrying" && (i / 3) % 6 == 0 {
                JobId::Mason
            } else {
                JobId::Worker
            };
            let outfit_style = if job == JobId::Worker {
                match i % 6 {
                    1 => OutfitStyle::Fine,
                    2 => OutfitStyle::RayyaDesert,
                    3 => OutfitStyle::Northern,
                    4 => OutfitStyle::Winter,
                    5 => OutfitStyle::RayyaGold,
                    _ => OutfitStyle::JobDefault,
                }
            } else {
                OutfitStyle::JobDefault
            };
            let mut hist = vec![0u8; self.workshops.len()];
            hist[JobId::Worker.index()] = 1;
            hist[job.index()] = 1;

            let attributes = self.roll_attributes();
            let max_hp = citizen_max_hp(body, &hist, attributes, self.benefits_at(0, job, hist[job.index()]).battle.stamina);
            let mut citizen = Citizen {
                id,
                owner: 0,
                name: format!("{} {:03}", lang::tr(NAMES[i % NAMES.len()]), i + 1),
                role: lang::tr(role).to_string(),
                race,
                outfit_style,
                job,
                job_level: 1,
                job_xp: 0.0,
                attributes,
                protection_ticks: vec![0; hist.len()],
                job_levels_history: hist,
                job_xp_history: Default::default(),
                allowed_jobs: None,
                work_orders: WorkOrderFlags::default(),
                working_for: None,
                saved_work_orders: Default::default(),
                avoid_taming: false,
                avoid_training: false,
                promotion_order: None,
                gender,
                mind,
                body,
                spirit,
                trait_effects: crate::entity::TraitEffects::collect(&self.resources, &[tr], &[]),
                traits: vec![tr],
                work_speed,
                appearance_id,
                golem: None,
                home_cell: IVec3::new(x, y + 1, z),
                pos: Vec3::new(x as f32 + 0.5, (y + 1) as f32, z as f32 + 0.5),
                yaw,
                anim_state: AnimState::Idle,
                anim_time,
                prev_anim_state: AnimState::Idle,
                prev_anim_time: anim_time,
                anim_blend: 1.0,
                path: Default::default(),
                move_speed,
                idle_timer,
                path_fail_streak: 0,
                idle_rounds: 0,
                carrying: None,
                carrying_quality: Default::default(),
                carrying_maker: None,
                carrying_component: None,
                carrying_food: Default::default(),
                carrying_voxels: 0,
                fertilizer_bags: Vec::new(),
                carrying_reserve: None,
                backpack: Vec::new(),
                craft_pack: Vec::new(),
                haul_stops: Vec::new(),
                held_tool: None,
                task: CitizenTask::Idle,
                party: None,
                hp: max_hp,
                max_hp,
                guts_ticks: 0,
                guts: self.resources.max_guts(),
                rescue_reserved_by: None,
                rescue_requested: false,
                recuperating_on_ground: false,
                gear: EquippedGear::default(),
                attack_cd: 0.0,
                cleric: Default::default(),
                food_energy: self.resources.meal_rules().maximum,
                sleepiness: 0.0,
                happiness: 70.0,
                morale_target: 70.0,
                journal: Default::default(),
                environment: Default::default(),
                teleport_day: None,
                thoughts: Vec::new(),
                bubble: None,
                extra_traits: Vec::new(),
                social_satisfaction: f32::from(self.resources.social_rules().human.maximum) * 0.65,
                prayer_need: 0,
                social_timer: 0.0,
                prayer_timer: 1.0,
                preferences: crate::survival::ItemPreferences::default(),
                last_appeal_pos: [0.0; 3],
                last_appeal_score: 0.0,
                conversation: None,
                buffs: Default::default(),
                melee: Default::default(),
                attack_recovery: 0.0,
                courage_pulse: None,
                tonic_cd_hours: 0.0,
            };
            crate::world_gameplay::traits::refresh_vocation(&mut citizen, self.resources.vanilla.as_ref().map(|v| &v.traits_thoughts));
            self.citizens.push(citizen);
        }
    }
}

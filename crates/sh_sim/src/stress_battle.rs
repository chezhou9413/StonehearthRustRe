use sh_assets::i18n::{self as lang, ExpectText as _};
use std::collections::VecDeque;
use std::sync::Arc;

use glam::{IVec3, Vec3};
use sh_assets::defs::{CropCatalog, ResourceCatalog};
use sh_assets::vanilla::jobs::{ArrowMode, ArrowRules};

use crate::campaigns::TownBannerBuff;
use crate::combat::{
    EquippedGear, GearSlot, GearSlotItem, HostileUnit, MonsterKind, citizen_max_hp,
};
use crate::embark::{CitizenGender, TraitId};
use crate::entity::{AnimState, Citizen, CitizenRace, CitizenTask, HeldTool, OutfitStyle};
use crate::jobs::{JobId, WorkOrderFlags};
use crate::storage::ItemQuality;
use crate::stress_world::{StressColonyInit, StressScenario};
use crate::world::GameWorld;

const WING_COUNT: usize = 4;
const KNIGHTS_PER_WING: usize = 28;
const FOOTMEN_PER_WING: usize = 37;
const CLERICS_PER_WING: usize = 25;
const ARCHERS_PER_WING: usize = 35;

// 单个战斗职业各装备槽位候选表，按装等降序存放，避免为 500 人重复扫描资源目录
struct JobGearPool {
    slots: [Vec<(u8, GearSlotItem)>; GearSlot::COUNT],
}

impl JobGearPool {
    //按职业和槽位筛选装备，只有物品定义允许时才在压测里分配不同品质。
    fn collect(world: &GameWorld, job: JobId) -> Self {
        let mut slots: [Vec<(u8, GearSlotItem)>; GearSlot::COUNT] = Default::default();
        for candidate in world.gear_choices(0, job) {
            let def = world.resources.get(candidate.kind);
            let quality = if def.meta.variable_quality { ItemQuality::Fine } else { ItemQuality::Normal };
            slots[candidate.slot as usize].push((candidate.minimum, GearSlotItem::from_resource(def, quality, None)));
        }

        for list in &mut slots {
            list.sort_by(|(_, a), (_, b)| b.ilevel.total_cmp(&a.ilevel).then_with(|| a.key.cmp(&b.key)));
        }
        Self { slots }
    }

    //轮换火焰、减速和普通三组，按当前资源包中箭袋的默认能力挑选并穿戴。
    fn equip_soldier(&self, job: JobId, level: u8, idx: usize, arrows: &ArrowRules) -> EquippedGear {
        let mut gear = EquippedGear::default();
        let available = |slot: GearSlot| self.slots[slot as usize].iter()
            .filter(move |(minimum, _)| *minimum <= level).map(|(_, item)| item);
        let select = |slot| {
            let mut eligible = available(slot).take(4);
            let count = eligible.clone().count();
            (count > 0).then(|| eligible.nth(idx % count).unwrap().clone())
        };
        for slot in [
            GearSlot::MainHand,
            GearSlot::Torso,
            GearSlot::Helmet,
            GearSlot::LeftArm,
        ] {
            if slot == GearSlot::LeftArm && gear.offhand_locked() { continue; }
            if let Some(mut item) = select(slot) {
                if item.quality != ItemQuality::Normal {
                    item.quality = match idx % 4 {
                        0 => ItemQuality::Masterwork,
                        1 => ItemQuality::Excellent,
                        _ => ItemQuality::Fine,
                    };
                }
                gear.equip_slot(slot, item);
            }
        }
        if job == JobId::Archer {
            let mode = [ArrowMode::Fire, ArrowMode::Slow, ArrowMode::Plain][idx % 3];
            if let Some(item) = available(GearSlot::Accessory).find(|it| arrows.menus.get(&it.resource).is_some_and(|m| m.default == mode)) {
                gear.equip_slot(GearSlot::Accessory, item.clone());
            }
        } else if let Some(item) = select(GearSlot::Accessory) {
            gear.equip_slot(GearSlot::Accessory, item);
        }
        gear
    }
}

impl GameWorld {
    // 构建 384×384 超平坦大战压测战场：500 全战斗职业守军对抗 500 多兵种敌军
    pub fn new_stress_battle(
        resources: Arc<ResourceCatalog>,
        crops: Arc<CropCatalog>,
        on_progress: impl Fn(f32, &'static str),
    ) -> (Self, StressColonyInit) {
        on_progress(0.12, lang::tr("sim.stress_battle.s_laying_x"));
        let (mut world, cx, camp_y, cz) =
            Self::new_superflat_stress_base(24, 2, lang::tr("sim.stress_battle.v500_spoken"), 0x57A5_B500, resources, crops);
        world.towns[0].town_step = None;
        world.towns[0].banner_buff = TownBannerBuff::Strength;

        // 后方战地营火与战旗，保持中央会战区完全开阔
        world.populate_camp_props(
            0,
            IVec3::new(cx - 44, camp_y, cz),
            IVec3::new(cx - 44, camp_y, cz + 5),
            0,
        );

        on_progress(0.38, lang::tr("sim.stress_battle.full_time_soldiers_armed_cavaliers"));
        let (knights, footmen, archers, clerics) = world.spawn_stress_battle_army(cx, cz);
        //全员入队后按正式地图的下令流程分配四翼的攻移落点。
        for wing in 0..WING_COUNT {
            let wing_z = cz as f32 - 27.0 + wing as f32 * 18.0;
            world.issue_order(0, wing as u8, None, 2, [cx as f32 + 8.0, camp_y as f32, wing_z], None);
        }

        on_progress(0.68, lang::tr("sim.stress_battle.convergence_enemy_allies_occults_deserts"));
        world.spawn_stress_battle_hostiles(cx, cz);

        on_progress(0.90, lang::tr("sim.stress_battle.they_re_refreshing_field_calibrating"));
        world.equipment_dirty = false;
        world.topology.ensure_fresh(&mut world.terrain);

        let summary = StressColonyInit {
            scenario: StressScenario::Battle500v500,
            map_size_xz: world.terrain.size_x(),
            citizens_spawned: world.citizens.len(),
            hostiles_spawned: world.hostiles.len(),
            knights_spawned: knights,
            footmen_spawned: footmen,
            archers_spawned: archers,
            clerics_spawned: clerics,
            ..StressColonyInit::default()
        };

        on_progress(1.0, lang::tr("sim.stress_battle.v500_all_combat_professional_war"));
        (world, summary)
    }

    // 在西侧分四翼部署 500 名涵盖骑士、步兵、弓箭手与牧师的满编战斗军团
    fn spawn_stress_battle_army(&mut self, cx: i32, cz: i32) -> (usize, usize, usize, usize) {
        const NAMES: [&str; 16] = [
            "sim.stress_battle.aaron", "sim.stress_battle.bran", "sim.stress_battle.cedric", "sim.stress_battle.doreen", "sim.stress_battle.eric", "sim.stress_battle.finn", "sim.stress_battle.gareth", "sim.stress_battle.harold",
            "sim.stress_battle.ivan", "sim.stress_battle.jonah", "sim.stress_battle.kyle", "sim.stress_battle.leon", "sim.stress_battle.marcus", "sim.stress_battle.noah", "sim.stress_battle.oliver", "sim.stress_battle.roland",
        ];
        let knight_pool = JobGearPool::collect(self, JobId::Knight);
        let footman_pool = JobGearPool::collect(self, JobId::Footman);
        let cleric_pool = JobGearPool::collect(self, JobId::Cleric);
        let archer_pool = JobGearPool::collect(self, JobId::Archer);

        let line_specs: [(JobId, usize, i32, i32, &JobGearPool); 4] = [
            (JobId::Knight, KNIGHTS_PER_WING, cx - 12, 4, &knight_pool),
            (JobId::Footman, FOOTMEN_PER_WING, cx - 18, 6, &footman_pool),
            (JobId::Cleric, CLERICS_PER_WING, cx - 23, 5, &cleric_pool),
            (JobId::Archer, ARCHERS_PER_WING, cx - 31, 8, &archer_pool),
        ];

        let mut serial = 0usize;
        let (mut knights, mut footmen, mut archers, mut clerics) = (0, 0, 0, 0);

        for wing in 0..WING_COUNT {
            let z_base = cz - 36 + (wing as i32) * 18;
            for (job, count, x_start, cols, pool) in line_specs {
                let rows = (count as f32 / cols as f32).ceil().max(1.0);
                for local_idx in 0..count {
                    let col = (local_idx as i32) % cols;
                    let row = (local_idx as i32) / cols;
                    let x = x_start + col;
                    let z_off = ((row as f32 + 0.5) / rows * 17.0).floor() as i32;
                    let z = (z_base + z_off).clamp(16, self.terrain.size_z() - 16);
                    let y = self.terrain.surface_y(x, z).unwrap_or(6);

                    let id = self.alloc_entity_id();
                    let gender = if (serial & 1) == 0 {
                        CitizenGender::Male
                    } else {
                        CitizenGender::Female
                    };
                    // 压缩基础外形变体数以提升 500 人合批渲染效率
                    let appearance_id = match gender {
                        CitizenGender::Male => serial % 4,
                        CitizenGender::Female => 8 + (serial % 4),
                    };
                    let race = match job {
                        JobId::Archer if local_idx % 5 == 0 => CitizenRace::Rabbit,
                        JobId::Footman if local_idx % 8 == 0 => CitizenRace::Orc,
                        _ => CitizenRace::Human,
                    };
                    let level = 3 + ((serial + local_idx) % 4) as u8;
                    let mind = 3 + (self.next_rand_u32() % 4) as u8;
                    let body = 4 + (self.next_rand_u32() % 3) as u8;
                    let spirit = 3 + (self.next_rand_u32() % 4) as u8;
                    let tr = TraitId::ALL[(self.next_rand_u32() as usize) % TraitId::ALL.len()];
                    let move_speed = self.resources.careers.hearthling_move_speed;
                    let archery = &self.resources.vanilla.as_ref().expect_text("sim.stress_battle.need_job_chart_pressure_gauge").constants.archery;
                    let double_id = archery.double.id;
                    let gear = pool.equip_soldier(job, level, serial, &archery.arrows);
                    let outfit_style = match job {
                        JobId::Knight if serial % 2 == 0 => OutfitStyle::ArmorSteel,
                        JobId::Knight => OutfitStyle::ArmorIron,
                        JobId::Footman if race == CitizenRace::Orc => OutfitStyle::ArmorIron,
                        JobId::Footman if serial % 3 == 0 => OutfitStyle::ArmorIron,
                        JobId::Footman if serial % 3 == 1 => OutfitStyle::ArmorLeather,
                        _ => OutfitStyle::JobDefault,
                    };
                    let mut hist = vec![0u8; self.workshops.len()];
                    hist[JobId::Worker.index()] = 1;
                    hist[JobId::Footman.index()] = if matches!(job, JobId::Knight | JobId::Archer) {
                        3
                    } else {
                        level
                    };
                    hist[job.index()] = level;
                    let attributes = self.roll_attributes();
                    let max_hp = citizen_max_hp(body, &hist, attributes, self.benefits_at(0, job, hist[job.index()]).battle.stamina);
                    let held_tool = match job {
                        JobId::Footman | JobId::Knight => Some(HeldTool::Blade),
                        JobId::Archer => Some(HeldTool::Bow),
                        JobId::Cleric => Some(HeldTool::Mace),
                        _ => None,
                    };
                    let anim_state = match job {
                        JobId::Archer => AnimState::ArcherIdle,
                        JobId::Knight => AnimState::CombatShieldIdle,
                        _ => AnimState::CombatIdle,
                    };
                    let anim_time = self.next_rand_f32() * 3.0;

                    let mut citizen = Citizen {
                        id,
                        owner: 0,
                        name: format!("{} {:03}", lang::tr(NAMES[serial % NAMES.len()]), serial + 1),
                        role: job.label().to_string(),
                        race,
                        outfit_style,
                        job,
                        job_level: level,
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
                        work_speed: 1.0,
                        appearance_id,
                        golem: None,
                        home_cell: IVec3::new(x, y + 1, z),
                        pos: Vec3::new(x as f32 + 0.5, (y + 1) as f32, z as f32 + 0.5),
                        yaw: std::f32::consts::FRAC_PI_2,
                        anim_state,
                        anim_time,
                        prev_anim_state: anim_state,
                        prev_anim_time: anim_time,
                        anim_blend: 1.0,
                        path: VecDeque::new(),
                        move_speed,
                        idle_timer: 0.0,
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
                        held_tool,
                        task: CitizenTask::Idle,
                        party: Some(wing as u8),
                        hp: max_hp,
                        max_hp,
                        guts_ticks: 0,
                        guts: self.resources.max_guts(),
                        rescue_reserved_by: None,
                        rescue_requested: false,
                        recuperating_on_ground: false,
                        gear,
                        attack_cd: (serial % 12) as f32 * 0.08,
                        cleric: crate::world_gameplay::cleric::ClericState {
                            cooldown: (serial % 16) as f32 * 0.15, ..Default::default()
                        },
                        food_energy: self.resources.meal_rules().maximum,
                        sleepiness: 0.0,
                        happiness: 85.0,
                        morale_target: 85.0,
                        journal: Default::default(),
                        environment: Default::default(),
                        teleport_day: None,
                        thoughts: Vec::new(),
                        bubble: None,
                        extra_traits: Vec::new(),
                        social_satisfaction: f32::from(self.resources.social_rules().human.maximum) * 0.8,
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
                    //压测开场错开双发的可用时点，单发照常准备。
                    if job == JobId::Archer && serial % 10 != 0 {
                        citizen.melee.cooldowns.push((double_id, (serial % 10) as f32 * 0.35));
                    }
                    crate::world_gameplay::traits::refresh_vocation(&mut citizen, self.resources.vanilla.as_ref().map(|v| &v.traits_thoughts));
                    self.citizens.push(citizen);

                    match job {
                        JobId::Knight => knights += 1,
                        JobId::Footman => footmen += 1,
                        JobId::Archer => archers += 1,
                        JobId::Cleric => clerics += 1,
                        _ => {}
                    }
                    serial += 1;
                }
            }
        }
        (knights, footmen, archers, clerics)
    }

    // 在东侧分四翼部署 500 名多阵营混编敌军，按前排重甲/中军巨怪首领/战地牧师/后排远程列阵
    fn spawn_stress_battle_hostiles(&mut self, cx: i32, cz: i32) {
        const FRONT_SPEC: &[(MonsterKind, usize)] = &[
            (MonsterKind::OrcKnight, 12),
            (MonsterKind::OrcFootman, 15),
            (MonsterKind::OrcBrute, 10),
            (MonsterKind::GoblinRaider, 7),
            (MonsterKind::Skeleton, 6),
        ];
        const MID_SPEC: &[(MonsterKind, usize)] = &[
            (MonsterKind::StoneGolem, 5),
            (MonsterKind::CorruptWolf, 5),
            (MonsterKind::SkeletonGiant, 4),
            (MonsterKind::OgreDestroyer, 4),
            (MonsterKind::Ent, 3),
            (MonsterKind::GoblinWarMammoth, 2),
            (MonsterKind::OgoSkullbonker, 1),
            (MonsterKind::OrcWarchief, 1),
        ];
        const HEALER_SPEC: &[(MonsterKind, usize)] = &[(MonsterKind::OrcCleric, 15)];
        const RANGED_SPEC: &[(MonsterKind, usize)] = &[
            (MonsterKind::KoboldArcher, 14),
            (MonsterKind::EntlingMage, 9),
            (MonsterKind::Necromancer, 7),
            (MonsterKind::CorruptHearthling, 5),
        ];

        let rank_specs: [(&[(MonsterKind, usize)], i32, i32); 4] = [
            (FRONT_SPEC, cx + 9, 8),
            (MID_SPEC, cx + 17, 6),
            (HEALER_SPEC, cx + 23, 4),
            (RANGED_SPEC, cx + 27, 8),
        ];

        self.wave_counter += 1;
        let wave_id = self.wave_counter;
        let mut serial = 0usize;
        //压力地图关闭自然袭击，手工部署的两军仍使用普通难度的战斗属性。
        let worth = self.players.first().map_or(0, |p| p.net_worth);

        for wing in 0..WING_COUNT {
            let z_base = cz - 36 + (wing as i32) * 18;
            for (entries, x_start, cols) in rank_specs {
                let mut rank_list = Vec::with_capacity(50);
                for &(kind, cnt) in entries {
                    for _ in 0..cnt {
                        rank_list.push(kind);
                    }
                }
                let rows = (rank_list.len() as f32 / cols as f32).ceil().max(1.0);
                for (local_idx, kind) in rank_list.into_iter().enumerate() {
                    let col = (local_idx as i32) % cols;
                    let row = (local_idx as i32) / cols;
                    let x = x_start + col;
                    let z_off = ((row as f32 + 0.5) / rows * 17.0).floor() as i32;
                    let z = (z_base + z_off).clamp(16, self.terrain.size_z() - 16);
                    let y = self.terrain.surface_y(x, z).unwrap_or(6) + 1;
                    let pos = [x as f32 + 0.5, y as f32, z as f32 + 0.5];
                    let id = self.alloc_entity_id();
                    let (max_hp, armor, stats) = self.monster_tuned_stats(kind, None, id, worth);
                    let anim_time = self.next_rand_f32() * 3.0;

                    self.hostiles.push(HostileUnit {
                        id,
                        kind,
                        pos,
                        yaw: -std::f32::consts::FRAC_PI_2,
                        hp: max_hp,
                        max_hp, stats,
                        attack_cd: 0.15 + (serial % 10) as f32 * 0.07,
                        target_citizen: None, siege_aim: None,
                        raiding: true,
                        spawn_pos: pos,
                        wave_id,
                        target_town: Some(0),
                        camp_id: None,
                        healing_target: None,
                        custom_name: None,
                        anim_time,
                        moving: false,
                        attack_anim_timer: 0.0,
                        melee_pose: None, melee_sound: None, panic: None, gear_pulse: Default::default(), template: None, guard: None,
                        armor,
                        buffs: Default::default(),
                        carried_loot: None, defeated_by: None,
                        swing_count: 0,
                        patrol_timer: 0.0,
                        retreat_goal: None, repath_timer: (serial % 10) as f32 * 0.04,
                        path: VecDeque::new(),
                    });
                    serial += 1;
                }
            }
        }
    }
}

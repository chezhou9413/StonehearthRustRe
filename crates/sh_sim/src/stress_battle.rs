use sh_assets::i18n::{self as lang, ExpectText as _};
use std::sync::Arc;

use glam::{IVec3, Vec3};
use sh_assets::defs::{CropCatalog, ResourceCatalog};
use sh_assets::vanilla::jobs::{ArrowMode, ArrowRules};

use crate::campaigns::TownBannerBuff;
use crate::combat::{
    EquippedGear, GearSlot, GearSlotItem, HostileUnit, MonsterKind,
};
use crate::embark::{CitizenGender, TraitId};
use crate::entity::{AnimState, CitizenRace, HeldTool, OutfitStyle};
use crate::jobs::JobId;
use crate::storage::ItemQuality;
use crate::stress_world::{StressColonyInit, StressScenario};
use crate::world::GameWorld;

const WING_COUNT: usize = 4;
const KNIGHTS_PER_WING: usize = 28;
const FOOTMEN_PER_WING: usize = 37;
const CLERICS_PER_WING: usize = 25;
const ARCHERS_PER_WING: usize = 35;

//两军在同一片平地上列阵，每个翼占十八格，最后一格留空。
fn battle_line(start: IVec3, count: usize, columns: usize) -> impl Iterator<Item = IVec3> {
    let rows = count.div_ceil(columns);
    (0..count).map(move |i| {
        let row = i / columns;
        let z = (2 * row + 1) * 17 / (2 * rows);
        start + IVec3::new((i % columns) as i32, 0, z as i32)
    })
}

//每个职业只扫描一次装备目录，按装等从高到低排列各槽位候选。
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

    //西侧按骑士、步兵、牧师和弓箭手次序列阵。
    fn spawn_stress_battle_army(&mut self, cx: i32, cz: i32) -> (usize, usize, usize, usize) {
        let knight_pool = JobGearPool::collect(self, JobId::Knight);
        let footman_pool = JobGearPool::collect(self, JobId::Footman);
        let cleric_pool = JobGearPool::collect(self, JobId::Cleric);
        let archer_pool = JobGearPool::collect(self, JobId::Archer);

        let line_specs: [(JobId, usize, i32, usize, &JobGearPool); 4] = [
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
                let start = IVec3::new(x_start, self.camp_center.y as i32, z_base);
                for (local_idx, cell) in battle_line(start, count, cols).enumerate() {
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
                    let mut hist = self.initial_job_levels(job, level);
                    hist[JobId::Footman.index()] = if matches!(job, JobId::Knight | JobId::Archer) {
                        3
                    } else {
                        level
                    };
                    let attributes = self.roll_attributes();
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

                    let mut citizen = self.new_citizen(crate::entity::CitizenStart {
                        id, owner: 0, name: crate::stress_world::stress_name(serial),
                        role: job.label().to_string(), race, outfit_style,
                        gender, appearance_id,
                        job, job_level: level, history: hist,
                        attributes, stats: [mind, body, spirit],
                        traits: vec![tr], extra_traits: Vec::new(),
                        gear, golem: None,
                        home_cell: cell,
                        pos: cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5),
                        yaw: std::f32::consts::FRAC_PI_2, animation: (anim_state, anim_time),
                        idle_timer: 0.0, happiness: 85.0,
                        preferences: crate::survival::ItemPreferences::default(),
                    });
                    citizen.food_energy = self.resources.meal_rules().maximum;
                    citizen.sleepiness = 0.0;
                    citizen.social_satisfaction = f32::from(self.resources.social_rules().human.maximum) * 0.8;
                    citizen.held_tool = held_tool;
                    citizen.party = Some(wing as u8);
                    citizen.attack_cd = (serial % 12) as f32 * 0.08;
                    citizen.cleric = crate::world_gameplay::cleric::ClericState {
                            cooldown: (serial % 16) as f32 * 0.15, ..Default::default()
                        };
                    //压测开场错开双发的可用时点，单发照常准备。
                    if job == JobId::Archer && serial % 10 != 0 {
                        citizen.melee.cooldowns.push((double_id, (serial % 10) as f32 * 0.35));
                    }
                    crate::world_gameplay::traits::refresh_vocation(&mut citizen, self.resources.thoughts());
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

    //东侧按重甲、巨怪、治疗和远程次序列阵。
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

        let rank_specs: [(&[(MonsterKind, usize)], i32, usize); 4] = [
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
                let start = IVec3::new(x_start, self.camp_center.y as i32, z_base);
                let count = entries.iter().map(|(_, n)| *n).sum();
                let ranks = entries.iter().flat_map(|&(kind, n)| std::iter::repeat_n(kind, n));
                for (kind, cell) in ranks.zip(battle_line(start, count, cols)) {
                    let pos = (cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5)).to_array();
                    let unit = self.make_hostile(kind, pos, worth, None);
                    let offset = (serial % 10) as f32;
                    let anim_time = self.next_rand_f32() * 3.0;
                    self.hostiles.push(HostileUnit {
                        yaw: -std::f32::consts::FRAC_PI_2, attack_cd: 0.15 + offset * 0.07,
                        raiding: true, wave_id, target_town: Some(0), anim_time, repath_timer: offset * 0.04,
                        ..unit
                    });
                    serial += 1;
                }
            }
        }
    }
}

use glam::{IVec3, Vec3};

use super::{AnimState, AttributeRolls, Citizen, CitizenGender, CitizenRace, CitizenTask, EquippedGear,
    JobId, OutfitStyle, PlayerId, TraitEffects, TraitId};
use crate::{DeployedGolem, GameWorld, survival::ItemPreferences};

//各入口只决定居民的身份、资历、出生位置和初始动作。
pub(crate) struct CitizenStart {
    pub id: u32,
    pub owner: PlayerId,
    pub name: String,
    pub role: String,
    pub race: CitizenRace,
    pub outfit_style: OutfitStyle,
    pub gender: CitizenGender,
    pub appearance_id: usize,
    pub job: JobId,
    pub job_level: u8,
    pub history: Vec<u8>,
    pub attributes: AttributeRolls,
    pub stats: [u8; 3],
    pub traits: Vec<TraitId>,
    pub extra_traits: Vec<String>,
    pub gear: EquippedGear,
    pub golem: Option<DeployedGolem>,
    pub home_cell: IVec3,
    pub pos: Vec3,
    pub yaw: f32,
    pub animation: (AnimState, f32),
    pub idle_timer: f32,
    pub happiness: f32,
    pub preferences: ItemPreferences,
}

impl GameWorld {
    //所有新居民从工人起步，已有职业时同时登记该职业等级。
    pub(crate) fn initial_job_levels(&self, job: JobId, level: u8) -> Vec<u8> {
        let mut history = vec![0; self.workshops.len()];
        history[JobId::Worker.index()] = 1;
        history[job.index()] = level;
        history
    }

    //个人偏好按世界种子和居民编号生成，不改变世界的随机序列。
    pub(crate) fn initial_preferences(&self, id: u32) -> ItemPreferences {
        ItemPreferences::generate(&self.resources, self.world_seed ^ id.wrapping_mul(2654435761))
    }

    //随身物资、任务与护理预约从空状态开始，生命值在职业和特质确定后一次计算。
    pub(crate) fn new_citizen(&self, start: CitizenStart) -> Citizen {
        let CitizenStart {
            id, owner, name, role, race, outfit_style, gender, appearance_id, job, job_level, history,
            attributes, stats: [mind, body, spirit], traits, extra_traits, gear, golem, home_cell, pos, yaw,
            animation: (anim_state, anim_time), idle_timer, happiness, preferences,
        } = start;
        let careers = &self.resources.careers;
        let mut citizen = Citizen {
            id, owner, name, role, race, outfit_style, gender, appearance_id, job, job_level, attributes,
            job_xp: 0.0,
            protection_ticks: vec![0; history.len()],
            job_levels_history: history,
            job_xp_history: Default::default(),
            allowed_jobs: None,
            work_orders: Default::default(),
            working_for: None,
            saved_work_orders: Vec::new(),
            avoid_taming: false,
            avoid_training: false,
            promotion_order: None,
            mind, body, spirit,
            trait_effects: TraitEffects::collect(&self.resources, &traits, &extra_traits),
            traits, extra_traits, gear, golem,
            work_speed: if golem.is_some() { careers.golem_work_speed } else { 1.0 },
            move_speed: if golem.is_some() { careers.golem_move_speed } else { careers.hearthling_move_speed },
            home_cell, pos, yaw, anim_state, anim_time, idle_timer,
            prev_anim_state: anim_state,
            prev_anim_time: anim_time,
            anim_blend: 1.0,
            path: Default::default(),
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
            hp: 0.0,
            max_hp: 0.0,
            guts: self.resources.max_guts(),
            guts_ticks: 0,
            rescue_reserved_by: None,
            rescue_requested: false,
            recuperating_on_ground: false,
            attack_cd: 0.0,
            cleric: Default::default(),
            food_energy: self.resources.meal_rules().initial,
            sleepiness: self.resources.sleep_rules().initial_sleepiness(id),
            happiness,
            morale_target: happiness,
            journal: Default::default(),
            environment: Default::default(),
            teleport_day: None,
            thoughts: Vec::new(),
            bubble: None,
            social_satisfaction: self.resources.social_rules().human.initial(id),
            prayer_need: 0,
            social_timer: 0.0,
            prayer_timer: 1.0,
            preferences,
            last_appeal_pos: [0.0; 3],
            last_appeal_score: 0.0,
            conversation: None,
            buffs: Default::default(),
            melee: Default::default(),
            attack_recovery: 0.0,
            courage_pulse: None,
            tonic_cd_hours: 0.0,
        };
        citizen.restore_health(self);
        citizen
    }
}

use sh_assets::i18n as lang;
use crate::pathfinder::find_path_to_any;
use crate::scheduler::adjacent_preferred_cells;
use crate::survival_tasks::take_physical_portion;
use crate::work_supplies::Source;
use crate::{CitizenTask, CritterKind, GameWorld, WildCritter};
use glam::{IVec3, Vec3};
use sh_assets::defs::{ResourceCatalog, ResourceId};
use sh_assets::vanilla::MaterialMask;

mod food;
use food::pet_profile;
mod identity;
pub(crate) use identity::PetIdentity;
mod social;
mod interaction;
pub(crate) use interaction::ChatStage;

//宠物和在册牲畜分开记录社交余量与下次检查时间，单位为游戏小时。
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct AnimalSocial {
    pub value: f32,
    timer: f32,
}

impl AnimalSocial {
    //首次激活只排定下一次消耗，避免领养或孵化时立即扣减。
    pub(crate) fn new(value: f32) -> Self {
        Self { value, timer: 0.0 }
    }

    //仅在社交值变化或耗尽后的重试时间到达时通知动物寻找居民。
    pub(crate) fn advance(&mut self, rules: &sh_assets::vanilla::social::SocialRules,
                          seed: u32, id: u32, hours: f32) -> bool {
        if self.timer > hours {
            self.timer -= hours;
            return false;
        }
        let due = self.timer > 0.0;
        if due { self.value = (self.value - rules.animal_loss).max(0.0); }
        let interval = if self.value == 0.0 { rules.retry_hours }
            else { crate::world_gameplay::social::social_period(seed, id, rules.loss_seconds) };
        self.timer += interval - hours;
        due
    }
}

//宠物所在格与居民站位一致，跨台阶时按脚底高度四舍五入。
fn pet_cell(pos: [f32; 3]) -> IVec3 {
    crate::world_gameplay::standing_cell(Vec3::from_array(pos))
}

//居民上床或入座时位于家具碰撞格内，跟随和拜访改用记录的落脚点。
fn citizen_stand_cell(c: &crate::Citizen) -> IVec3 {
    match c.task {
        CitizenTask::Sleep { approach: Some(cell), .. }
        | CitizenTask::Eat { seat_approach: Some(cell), .. } => cell,
        _ => c.cell_pos(),
    }
}

//保存宠物当前的目的地，抵达后复核货源和床位。
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
enum PetAction {
    Follow,
    SeekingOwner,
    Safety { cell: IVec3 },
    Visit { friend: u32, talk: bool },
    Chat { friend: u32, stage: ChatStage, left: f32 },
    Eating(f32),
    Meal { source: Source, kind: ResourceId, cell: IVec3 },
    ToBed { cell: IVec3 },
    Sleeping(f32),
}

//宠物独立消耗饱食度和睡眠时间，不占用居民床位。
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct PetState {
    pub(crate) companion: bool,
    energy: f32,
    awake_hours: f32,
    next_search: f32,
    social: AnimalSocial,
    next_visit: f32,
    action: PetAction,
}

impl PetState {
    //落地后从新位置找食物或跟随主人，不再走向悬空的旧目标。
    pub(crate) fn landed(&mut self) {
        self.next_search = 0.0;
        self.next_visit = 0.0;
        if !matches!(self.action, PetAction::Eating(_) | PetAction::Sleeping(_) | PetAction::SeekingOwner) {
            self.action = PetAction::Follow;
        }
    }

    //新认主的宠物处于清醒、饱腹状态，特质伴宠在放生时需要同时解除特质。
    pub(crate) fn new(resources: &ResourceCatalog, id: u32, companion: bool) -> Self {
        Self {
            companion, energy: resources.animal_work.pet_energy_limit, awake_hours: 0.0, next_search: 0.0,
            social: AnimalSocial::new(resources.social_rules().animal.initial(id)), next_visit: 0.25, action: PetAction::Follow,
        }
    }

    //只有随「动物之友」特质入城的宠物与该特质绑定。
    pub fn is_companion(&self) -> bool {
        self.companion
    }

    //按当前行为选用该物种骨架提供的动作。
    pub fn animation(self) -> Option<&'static str> {
        match self.action {
            PetAction::Chat { stage, .. } => stage.animation(),
            PetAction::Sleeping(_) => Some("sleep"),
            PetAction::Eating(_) => Some("eat"),
            _ => None,
        }
    }

    //选中宠物时显示当前活动。
    pub fn status(self, profile: &sh_assets::vanilla::animal_products::PetDiet) -> &'static str {
        match self.action {
            PetAction::Safety { .. } => lang::tr("sim.pets.town_alert_we_re_avoiding"),
            PetAction::Visit { .. } => lang::tr("sim.pets.go_find_friends"),
            PetAction::Chat { stage: ChatStage::Company, .. } => lang::tr("sim.pets.stay_hearthlings"),
            PetAction::Chat { stage: ChatStage::Greet, .. } => lang::tr("sim.pets.say_hello_hearthlings"),
            PetAction::Chat { stage: ChatStage::Move, .. } => lang::tr("sim.pets.towards_population"),
            PetAction::Chat { stage: ChatStage::Surprise, .. } => lang::tr("sim.pets.i_m_surprised"),
            PetAction::Chat { .. } => lang::tr("sim.pets.play_hearthlings"),
            PetAction::SeekingOwner => lang::tr("sim.pets.follow_master"),
            PetAction::Eating(_) => lang::tr("sim.pets.eating"),
            PetAction::Meal { .. } => lang::tr("sim.pets.go_eat"),
            PetAction::ToBed { .. } => lang::tr("sim.pets.go_master_s_bed"),
            PetAction::Sleeping(_) => lang::tr("sim.pets.sleeping"),
            PetAction::Follow if self.energy <= profile.hungry => lang::tr("sim.pets.hunger_searching_food"),
            PetAction::Follow => lang::tr("sim.pets.free_movement"),
        }
    }
}

impl WildCritter {
    //只有已经认主的宠物需要查看属性，剧情来客按自己的任务活动。
    pub fn pet_profile<'a>(&self, resources: &'a ResourceCatalog) -> Option<&'a sh_assets::vanilla::animal_products::PetDiet> {
        self.pet_of.map(|_| pet_profile(self.kind, resources))
    }

    //进食时暂时隐藏饥饿提示，继续找食物时恢复。
    pub fn pet_hungry(&self, resources: &ResourceCatalog) -> bool {
        self.pet.is_some_and(|pet| !matches!(pet.action, PetAction::Eating(_))
            && self.pet_profile(resources).is_some_and(|profile| pet.energy <= profile.hungry))
    }

    //营养不良与饥饿分开计算，只有营养不良会影响移动速度。
    pub fn pet_malnourished(&self, resources: &ResourceCatalog) -> bool {
        self.pet.is_some_and(|pet| self.pet_profile(resources).is_some_and(|profile| pet.energy <= profile.malnourished))
    }

    //从实体读取速度值，采用牧场动物相同的单位和饥饿减速。
    pub(crate) fn pet_move_speed(&self, resources: &ResourceCatalog) -> f32 {
        let profile = pet_profile(self.kind, resources);
        let factor = if self.pet.is_some_and(|p| p.energy <= profile.malnourished) { resources.herding.starving_speed } else { 1.0 };
        profile.speed * crate::animal_work::SPEED_UNIT * factor
    }
}

impl GameWorld {
    //创造物品栏预览动物时按真实活体比例缩放，避免静态模型放大十倍。
    pub fn pet_render_scale(&self, kind: ResourceId) -> f32 {
        if self.resources.get(kind).meta.pet.is_none() { return 0.1; }
        CritterKind::ShopPet(kind, 0).render_scale(&self.resources, 0.0)
    }

    //商队和特质使用同一套宠物外观，实体创建后将选中的外观随物种保存。
    pub(crate) fn pet_appearance(&mut self, kind: ResourceId) -> CritterKind {
        let models = self.resources.get(kind).meta.pet.as_ref().unwrap().models.len();
        let appearance = if models == 1 { 0 } else { (self.next_rand_u32() as usize % models) as u8 };
        CritterKind::ShopPet(kind, appearance)
    }

    //宠物在商队交货处现身。城中没有可认主的居民时保留自由活动的动物。
    pub(crate) fn deliver_shop_pet(&mut self, owner: u8, kind: ResourceId, cell: IVec3) {
        let animal = self.pet_appearance(kind);
        let citizen = self.random_pet_owner(owner);
        let id = self.alloc_entity_id();
        self.place_pet(id, animal, cell, citizen, false);
    }

    //从本城居民中等概率选取主人，排除构装体。
    fn random_pet_owner(&mut self, owner: u8) -> Option<u32> {
        let candidates = self.citizens.iter()
            .filter(|c| c.owner == owner && c.race != crate::CitizenRace::Construct)
            .map(|c| c.id).collect::<Vec<_>>();
        if candidates.is_empty() { return None; }
        Some(candidates[self.next_rand_u32() as usize % candidates.len()])
    }

    //巡查和宠物店交付共用认主逻辑，沿用被捕动物或交易分配的编号。
    pub(crate) fn adopt_pet(&mut self, id: u32, kind: CritterKind, cell: IVec3, owner: u32) {
        self.place_pet(id, kind, cell, Some(owner), false);
    }

    //把宠物放到交接地点，只有认主的动物参与宠物日程。
    pub(crate) fn place_pet(&mut self, id: u32, kind: CritterKind, cell: IVec3, owner: Option<u32>, companion: bool) {
        let pos = (cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5)).to_array();
        let identity = owner.map(|who| self.name_pet(kind, who));
        self.wild_critters.push(WildCritter {
            pasture_visit: None,
            id, kind, pos, identity, growth_left: 0.0, wool_left: 0.0, yaw: 0.0, wander_target: pos,
            pet_combat: None, pet_of: owner, summoned_by: None, pet: owner.map(|_| PetState::new(&self.resources, id, companion)), handler: None, lure: None, poultry: None, hunt: None, summon: None, escaping: false,
            idle_timer: 0.0, anim_time: 0.0, moving: false, path: Default::default(),
        });
    }

    //饥饿时中断跟随，主人休息或宠物困倦时到专属床边睡一个游戏小时。
    pub(crate) fn step_pet_needs(&mut self, hours: f32) {
        let sleep = &self.resources.sleep_rules().thresholds;
        let sleep_hours = sleep.pet_sleep_duration / 3600.0;
        let tired = sleep.min_sleepiness_to_sleep;
        let rules = self.resources.animal_work;
        let social = *self.resources.social_rules();
        let search_hours = rules.pet_search_minutes / 60.0;
        for wi in 0..self.wild_critters.len() {
            let w = &self.wild_critters[wi];
            let (Some(who), Some(mut pet)) = (w.pet_of, w.pet) else { continue };
            let ci = self.citizens.index_of(who);
            //外派期间主人仍属于原城镇。只有主人确已离开名册时才解除关系。
            let owner = ci.map(|i| self.citizens[i].owner)
                .or_else(|| self.away_citizens().find(|c| c.id == who).map(|c| c.owner));
            let Some(owner) = owner else {
                self.stop_pet_duties(wi);
                continue;
            };
            let sleeping = ci.is_some_and(|i| {
                let c = &self.citizens[i];
                matches!(c.task, CitizenTask::Sleep { for_injury: false, .. }) && c.anim_state == crate::AnimState::Sleep
            });
            let at = pet_cell(w.pos);
            let profile = pet_profile(w.kind, &self.resources);
            let (hungry, diet) = (profile.hungry, MaterialMask(profile.mask));
            pet.energy = (pet.energy - hours * profile.hourly_loss).max(-rules.pet_energy_limit);
            pet.next_search -= hours;
            pet.awake_hours += hours;
            if pet.social.advance(&social, self.world_seed, w.id, hours) && pet.social.value < social.pet_talk
                && matches!(pet.action, PetAction::Follow) {
                pet.next_visit = 0.0;
            }
            pet.next_visit -= hours;
            if self.pet_alert(wi, owner, who, at, &mut pet) {
                self.wild_critters[wi].pet = Some(pet);
                continue;
            }
            let w = &self.wild_critters[wi];
            match pet.action {
                PetAction::Eating(left) => {
                    pet.action = if left > hours { PetAction::Eating(left - hours) } else { PetAction::Follow };
                }
                PetAction::Sleeping(left) => {
                    pet.awake_hours = 0.0;
                    pet.action = if left > hours { PetAction::Sleeping(left - hours) } else { PetAction::Follow };
                }
                PetAction::Meal { source, kind, cell } if w.path.is_empty() => {
                    if source.contact(self, owner, at).is_some()
                        && take_physical_portion(self, owner, None, source, kind, cell).is_some()
                    {
                        let spec = self.resources.get(kind).meta.food.as_ref().unwrap();
                        pet.energy = (pet.energy + spec.pet_satisfaction).min(rules.pet_energy_limit);
                        pet.action = PetAction::Eating(rules.pet_meal_seconds / crate::calendar::SIM_SECONDS_PER_HOUR);
                        self.wild_critters[wi].anim_time = 0.0;
                    } else {
                        pet.action = PetAction::Follow;
                    }
                    pet.next_search = if matches!(pet.action, PetAction::Eating(_)) { search_hours } else { 0.0 };
                }
                PetAction::ToBed { cell } if w.path.is_empty() => {
                    pet.action = if cell == at {
                        self.wild_critters[wi].anim_time = 0.0;
                        PetAction::Sleeping(sleep_hours)
                    } else {
                        PetAction::Follow
                    };
                }
                PetAction::Follow | PetAction::SeekingOwner if pet.energy <= hungry && pet.next_search <= 0.0 => {
                    pet.next_search = search_hours;
                    if let Some((action, path)) = self.pet_meal(owner, at, diet) {
                        self.wild_critters[wi].path = path.into();
                        pet.action = action;
                    }
                }
                PetAction::Follow | PetAction::SeekingOwner if pet.awake_hours >= tired
                    || (pet.awake_hours >= tired * 0.5 && sleeping) =>
                {
                    //每张宠物床只留给一只宠物，走在路上的也占用目的地。
                    let beds: Vec<_> = self.furniture.iter().filter(|f| f.owner == owner && f.built && !f.should_restock
                        && f.shape(&self.resources).is_some_and(|s| s.is_pet_bed) && !self.fixture_relocating(f.id)
                        && !self.wild_critters.iter().any(|other| other.pet.is_some_and(|p| match p.action {
                            PetAction::ToBed { cell } => cell == f.cell,
                            PetAction::Sleeping(_) => pet_cell(other.pos) == f.cell,
                            _ => false,
                        }))).map(|f| f.cell).collect();
                    let sleep_bed = ci.and_then(|i| match self.citizens[i].task {
                        CitizenTask::Sleep { bed_id, .. } => bed_id,
                        _ => None,
                    });
                    let bed = sleep_bed
                        .and_then(|id| self.furniture.iter().find(|f| f.id == id && f.built && f.owner == owner && f.is_bed))
                        .or_else(|| self.furniture.iter().find(|f| f.built && f.owner == owner && f.is_bed
                            && (f.owner_citizen == Some(who) || f.occupant_citizen == Some(who))));
                    let path = find_path_to_any(&self.terrain, at, &beds)
                        .or_else(|| find_path_to_any(&self.terrain, at, &self.installation_stands(bed?)));
                    if let Some(path) = path {
                        let cell = path.last().copied().unwrap_or(at);
                        self.wild_critters[wi].path = path.into();
                        pet.action = PetAction::ToBed { cell };
                    } else {
                        self.wild_critters[wi].path.clear();
                        self.wild_critters[wi].anim_time = 0.0;
                        pet.action = PetAction::Sleeping(sleep_hours);
                    }
                }
                PetAction::Follow | PetAction::SeekingOwner | PetAction::Visit { .. } | PetAction::Chat { .. } => {
                    self.step_pet_social(wi, ci, owner, who, &mut pet, hours);
                }
                _ => {}
            }
            self.wild_critters[wi].pet = Some(pet);
        }
    }
}

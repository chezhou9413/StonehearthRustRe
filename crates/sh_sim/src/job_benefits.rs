use sh_assets::i18n as lang;
use std::sync::Arc;

use sh_assets::defs::{CropCatalog, ResourceCatalog};
use sh_assets::vanilla::jobs::{BattleBenefits, JobEquipment, JobBenefits, TaskGroupMask};

use crate::{Citizen, GameWorld, JobId};

//各王国的职业能力和前置路线都只在加载定义时解析一次。
pub(crate) struct JobLevels {
    pub protection_period: u32,
    work: [Vec<JobWork>; 3],
    retained: [Vec<Training>; 3],
    parents: [Vec<Option<(JobId, u8)>>; 3],
}

//只记录有永久训练的职业，从首个生效等级开始按级索引。
struct Training {
    job: JobId,
    first: u8,
    levels: Vec<BattleBenefits>,
}

//派工、接诊和工作经验直接按职业、等级与作物编号查表。
pub(crate) struct JobWork {
    benefits: Arc<[JobBenefits]>,
    pub role_auras: Vec<Vec<(u8, sh_assets::vanilla::jobs::JobAura)>>,
    pub is_combat: bool,
    pub can_kite: bool,
    pub training: Option<(sh_assets::abilities::Training, JobId)>,
    pub hunter: bool,
    pub panic: Option<sh_assets::vanilla::jobs::JobPanic>,
    pub default_stance: sh_assets::vanilla::jobs::CombatStance,
    pub groups: TaskGroupMask,
    pub melee: sh_assets::vanilla::jobs::JobMelee,
    pub default_equipment: [Vec<JobEquipment>; crate::GearSlot::COUNT],
    default_slots: u16,
    pub gear: Vec<crate::equipment::Upgrade>,
    pub level_cap: Option<u8>,
    pub craft_xp: Vec<Option<u32>>,
    pub harvest_xp: Vec<u32>,
    pub protection_xp: u32,
}

impl JobWork {
    //同一职业跨王国调动时以接收方的最高等级为上限。
    fn benefits_at(&self, level: u8) -> JobBenefits {
        self.benefits.get(level as usize).or_else(|| self.benefits.last()).copied().unwrap_or(JobBenefits::NONE)
    }
}

impl JobLevels {
    //复用资源目录中的逐级数据，未开放职业没有额外效果。
    pub(crate) fn compile(resources: &ResourceCatalog, crops: &CropCatalog) -> Self {
        let jobs = resources.vanilla.as_ref().map(|v| &v.jobs);
        //把游戏秒折算为固定步数，暂停与加速都沿用模拟时钟。
        let protection_period = resources.vanilla.as_ref().map_or(0, |v| {
            let ticks = u64::from(v.constants.experience.town_protection_seconds) * crate::calendar::TICKS_PER_HOUR;
            ticks.div_ceil(3600) as u32
        });
        let mut retained: [Vec<Training>; 3] = Default::default();
        let work = std::array::from_fn(|kingdom| JobId::all(resources).map(|job| {
            let def = jobs.and_then(|catalog| catalog.get(kingdom as u8, job.catalog_alias(catalog)));
            let level_cap = def.filter(|d| job != JobId::Worker && !d.no_levels).map(|d| d.max_level);
            let groups = def.map(|d| d.task_groups).unwrap_or_default();
            let is_combat = def.is_some_and(|d| d.is_combat);
            let can_kite = if job == JobId::Archer {
                resources.vanilla.as_ref().is_some_and(|v| v.constants.archery.can_kite)
            } else {
                def.is_some_and(|d| d.roles.iter().any(|role| role == "ranged_combat"))
            };
            let hunter = def.is_some_and(|d| d.roles.iter().any(|role| role == "hunter"));
            let default_stance = def.map(|d| d.default_stance).unwrap_or_default();
            let mut craft_xp = Vec::new();
            if let Some(d) = def.filter(|d| d.is_crafter && !d.no_levels) {
                craft_xp = (0..=d.max_level).map(|level| d.xp_rewards.get(&format!("craft_level_{level}")).copied()).collect();
            }
            let mut harvest_xp = Vec::new();
            if groups.has(TaskGroupMask::FARMING | TaskGroupMask::FARMING_HARVEST) && let Some(d) = def {
                let rewards = &d.xp_rewards;
                let base = rewards.get("base_exp_per_harvest").copied().unwrap_or_default();
                //采收事件传入实际植株的完整标识，未单独定价的作物按基础经验结算。
                harvest_xp = crops.items.iter().map(|crop| rewards.get(&crop.uri).copied().unwrap_or(base)).collect();
            }
            let benefits = def.map(|d| d.benefits.clone()).unwrap_or_default();
            if let Some(d) = def && let Some(first) = d.perks.iter().find(|p| p.retained.is_some()).map(|p| p.level) {
                let levels = (first..=d.max_level).map(|level| {
                    let mut bonus = BattleBenefits::NONE;
                    for p in &d.perks {
                        if p.level <= level && p.replaced_at.is_none_or(|end| end > level)
                            && let Some(stats) = &p.retained { bonus.add_training(stats); }
                    }
                    bonus
                }).collect();
                retained[kingdom].push(Training { job, first, levels });
            }
            let protection_xp = def.and_then(|d| d.xp_rewards.get("town_protection")).copied().unwrap_or_default();
            let gear = def.map(|d| crate::equipment::Upgrade::compile(resources, d)).unwrap_or_default();
            let mut default_equipment: [Vec<JobEquipment>; crate::GearSlot::COUNT] = Default::default();
            let mut default_slots = 0;
            if let Some(d) = def {
                for item in &d.military_gear {
                    if let Some(slot) = crate::GearSlot::recognize(&item.slot) {
                        default_slots |= slot.bit();
                        default_equipment[slot as usize].push(item.clone());
                    }
                }
            }
            let melee = def.map(|d| d.melee.clone()).unwrap_or_default();
            let role_auras = def.into_iter().flat_map(|d| &d.equipment_roles).map(|role| role.auras.clone()).collect();
            let training = def.and_then(|d| resources.abilities.training.get(&d.job_alias))
                .map(|rule| (rule.clone(), JobId::by_alias(resources, &rule.support.0).unwrap()));
            JobWork { benefits, role_auras, is_combat, can_kite, training, hunter, panic: def.and_then(|d| d.panic), default_stance, groups, melee, default_equipment, gear,
                default_slots, level_cap, craft_xp, harvest_xp, protection_xp }
        }).collect());
        let parents = std::array::from_fn(|kingdom| compile_parents(resources, kingdom as u8));
        Self { work, parents, protection_period, retained }
    }
}

//核对每条可选分支是否能回到工人，禁止错误的别名、循环或不可达到的等级开放转职。
fn compile_parents(resources: &ResourceCatalog, kingdom: u8) -> Vec<Option<(JobId, u8)>> {
    let Some(jobs) = resources.vanilla.as_ref().map(|v| &v.jobs) else { return vec![None; JobId::count(resources)] };
    let edges: Vec<_> = JobId::all(resources).map(|job| {
        if job == JobId::Worker { return None; }
        let def = jobs.get(kingdom, job.catalog_alias(jobs)).filter(|d| d.display_order > 0)?;
        let parent = def.parent_job.as_deref().and_then(|key| JobId::by_alias(resources, key));
        let Some(parent) = parent else {
            log::error!("{}", lang::trf("sim.job_benefits.kingdom_job_pre_occupation_invalid", &[format_args!("{kingdom}"),
                            format_args!("{}", def.job_alias),
                            format_args!("{:?}", def.parent_job)]));
            return None;
        };
        if parent == JobId::Worker { return Some((parent, 0)); }
        let level = def.parent_level_requirement.max(1);
        if !jobs.get(kingdom, parent.catalog_alias(jobs)).is_some_and(|p| {
            p.display_order > 0 && level <= if p.no_levels { 1 } else { p.max_level }
        }) {
            log::error!("{}", lang::trf("sim.job_benefits.kingdom_job_requested_unattainable", &[format_args!("{kingdom}"),
                            format_args!("{}", def.job_alias),
                            format_args!("{}", parent.key()),
                            format_args!("{level}")]));
            return None;
        }
        Some((parent, level))
    }).collect();
    //缓存每条父链的可达性，深层职业树只需沿每条边走一次。
    let mut reachable = vec![None; edges.len()];
    reachable[JobId::Worker.index()] = Some(true);
    let mut path = Vec::new();
    for job in JobId::all(resources) {
        let mut i = job.index();
        while reachable[i].is_none() {
            reachable[i] = Some(false);
            path.push(i);
            let Some((parent, _)) = edges[i] else { break };
            i = parent.index();
        }
        let valid = reachable[i] == Some(true);
        for index in path.drain(..) {
            if !valid && edges[index].is_some() {
                log::error!("{}", lang::trf("sim.job_benefits.kingdom_organisation_pre_routing_non", &[format_args!("{kingdom}"), format_args!("{index}")]));
            }
            reachable[index] = Some(valid);
        }
    }
    edges.into_iter().zip(reachable).map(|(edge, ok)| edge.filter(|_| ok == Some(true))).collect()
}

impl GameWorld {
    //若居民不能担任前置职业，直接从工人起步，仍需满足目标职业自身的限制。
    pub fn promotion_parent(&self, c: &Citizen, target: JobId) -> Option<(JobId, u8)> {
        let edge = self.job_levels.parents[self.player_kingdom(c.owner) as usize][target.index()]?;
        Some(if c.allows_job(edge.0, &self.resources) { edge } else { (JobId::Worker, 0) })
    }

    //正式派工和压力场景从同一张职业表选取装备。
    pub(crate) fn gear_choices(&self, owner: u8, job: JobId) -> &[crate::equipment::Upgrade] {
        &self.job_levels.work[self.player_kingdom(owner) as usize][job.index()].gear
    }

    //居民所属王国决定职业分工，借调只改变服务对象。
    #[inline]
    pub(crate) fn job_work(&self, c: &Citizen) -> &JobWork {
        &self.job_levels.work[self.player_kingdom(c.owner) as usize][c.job.index()]
    }

    //批量选择模型时只查一次王国职业表，实物和附属配件由居民当前穿戴决定。
    pub fn default_gear_slots(&self, c: &Citizen) -> u16 {
        if c.golem.is_some() { 0 } else { self.job_work(c).default_slots }
    }

    //升级装备替换同槽自带物，双手武器和连帽服同时隐藏被占用的配件。
    pub fn issued_gear(&self, c: &Citizen, slot: crate::GearSlot) -> Option<&JobEquipment> {
        if c.golem.is_some() || c.gear.slot(slot).is_some()
            || slot == crate::GearSlot::LeftArm && c.gear.offhand_locked()
            || slot == crate::GearSlot::Helmet && c.gear.helmet_locked() { return None; }
        //护甲附带的头盔替代职业初始头饰，单独领取的头盔仍优先。
        if slot == crate::GearSlot::Helmet
            && let Some(hat) = c.attachments(self, crate::GearSlot::Torso).and_then(|a| a.helmet.as_deref()) {
            return Some(hat);
        }
        let choices = &self.job_work(c).default_equipment[slot as usize];
        if choices.len() <= 1 { return choices.first(); }
        //同槽多选时由地图种子和居民编号确定，存读档和联机无需另存随机状态。
        let draw = (self.world_seed ^ c.id).wrapping_mul(2654435761);
        let index = (u64::from(draw) * choices.len() as u64) >> 32;
        Some(&choices[index as usize])
    }

    //基础职业按等级占一半分数，进阶职业再加一半。无等级的工人不计等级分。
    pub(crate) fn normalized_job_level(&self, c: &Citizen) -> f32 {
        let kingdom = self.player_kingdom(c.owner) as usize;
        let job = c.job.index();
        let advanced = self.job_levels.parents[kingdom][job].is_some_and(|(parent, _)| parent != JobId::Worker);
        let level = self.job_levels.work[kingdom][job].level_cap.filter(|&n| n > 0).map_or(0.0, |cap| {
            f32::from(c.job_level.min(cap)) / f32::from(cap)
        });
        (level + f32::from(u8::from(advanced))) * 0.5
    }

    //现职已含当前训练，其他职业用历史最高等级，回任时不重复叠加。
    #[inline]
    pub(crate) fn career_benefits(&self, owner: u8, job: JobId, level: u8, history: &[u8]) -> JobBenefits {
        let kingdom = self.player_kingdom(owner) as usize;
        let mut perks = self.job_levels.work[kingdom][job.index()].benefits_at(level);
        for t in &self.job_levels.retained[kingdom] {
            if t.job != job && let Some(index) = history[t.job.index()].checked_sub(t.first)
                && let Some(stats) = t.levels.get(index as usize).or_else(|| t.levels.last()) {
                perks.battle.add_training(stats);
            }
        }
        perks
    }

    //转职、升级、载入存档和客机同步后按当前等级查询，派生效果无需写入存档。
    #[inline]
    pub(crate) fn job_benefits(&self, c: &Citizen) -> JobBenefits {
        if c.golem.is_some() { return JobBenefits::NONE; }
        let mut perks = self.career_benefits(c.owner, c.job, c.job_level, &c.job_levels_history);
        if let Some((growth, n)) = c.growth(&self.resources) {
            perks.battle.damage += growth.damage * n;
        }
        if c.buffs.fervor > 0 && let Some((t, _)) = &self.job_work(c).training {
            let n = f32::from(c.buffs.fervor);
            perks.battle.muscle += n * t.fervor.muscle;
            perks.battle.speed += n * t.fervor.speed;
            perks.battle.courage += n * t.fervor.courage;
            perks.battle.willpower += n * t.fervor.willpower;
            perks.battle.menace += n * t.fervor.menace;
            perks.battle.target_armor -= n * t.fervor.pierce;
        }
        perks
    }

    //角色专长只替换同一条属性光环，治疗量、治疗光环和接诊能力仍按原职业计算。
    pub(crate) fn cleric_perks(&self, c: &Citizen) -> sh_assets::vanilla::jobs::ClericBenefits {
        let mut perks = self.job_benefits(c).cleric;
        if let Some(tiers) = self.job_work(c).role_auras.get(c.gear.preference as usize)
            && let Some((_, aura)) = tiers.iter().rev().find(|(level, _)| *level <= c.job_level) {
            perks.strength = Some(*aura);
        }
        perks
    }

    //内容包切换后同时替换物品、作物目录和职业表，防止两代定义混用。
    pub fn replace_resources(&mut self, resources: Arc<ResourceCatalog>, crops: Arc<CropCatalog>,
                             recipe_book: crate::crafting::RecipeBook) {
        self.workshops.resize_with(JobId::count(&resources), Default::default);
        self.job_levels = JobLevels::compile(&resources, &crops);
        self.equipment_dirty = true;
        self.mod_catalog = Default::default();
        self.resources = resources;
        self.ledger.mark_dirty();
        self.water_work = Default::default();
        self.spatial.rest_revision = None;
        self.crops = crops;
        self.recipe_book = recipe_book;
        self.crop_growth.invalidate_rates();
        //在按新职业耐力刷新城镇生命上限前，先更新训练提供的体魄。
        for i in 0..self.citizens.len() {
            self.citizens[i].refresh_trait_effects(&self.resources);
            self.citizens[i].buffs.job_body = self.training_body(&self.citizens[i]);
        }
        for i in 0..self.players.len() {
            let owner = self.players[i].player_id;
            self.sync_town_shrine(owner);
            self.refresh_recipe_preferences(owner);
        }
    }
}

use sh_assets::i18n::ExpectText as _;
use crate::{Citizen, GameWorld, GearSlot, HostileUnit, JobId, MonsterKind};
use crate::embark::GameModeKind;
use sh_assets::vanilla::{MonsterTuningDef, VanillaData, jobs::{FlightSpec, RangedWeapon}};

//一轮选敌共用主手和职业加成，只有近战距离随目标半径变化。
pub(crate) struct AttackReach {
    base: f32,
    pub launch: Option<FlightSpec>,
}

impl AttackReach {
    //近战可触及目标外沿，远程按发射点到目标中心的射程计算。
    pub fn against(&self, radius: f32) -> f32 {
        if self.launch.is_some() { self.base } else { self.base + radius }
    }
}

//创建遭遇时固定数值，改换目标、城镇净值变化和读档都不重算。
#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct EnemyStats {
    pub power: f32,
    pub pierce: f32,
    pub courage: f32,
    pub menace: f32,
    pub reward: f32,
}

impl EnemyStats {
    //难度加成先作用于武器和固有防护，再叠加肌力与穿戴装备。
    fn evaluate(kind: MonsterKind, id: u32, def: &MonsterTuningDef, worth: u32, mode: GameModeKind,
        data: &VanillaData) -> (f32, f32, Self) {
        let factors = def.difficulty[match mode {
            GameModeKind::Peaceful => 0, GameModeKind::Normal => 1, GameModeKind::Hard => 2,
        }];
        let rules = &data.constants.battle;
        let weapon = def.moves.ranged(id).map(|w| w.damage).or_else(|| def.moves.melee(id).map(|w| w.damage));
        let power = match weapon {
            Some(base) => base * factors.weapon + def.muscle.evaluate(worth) * rules.muscle_factor + rules.muscle_base,
            None => kind.attack_damage(),
        };
        let stats = Self {
            power, pierce: 1.0 - def.target_armor, courage: def.courage.evaluate(worth),
            menace: def.military.as_ref().map_or(def.menace, |(m, _)| m.evaluate(worth)),
            reward: def.exp_reward.evaluate(worth).floor(),
        };
        (def.max_health.evaluate(worth) * factors.health, def.defense(id, factors.armor, worth), stats)
    }
}

//出场模板确定后只查一次主手，之后仅在到期或恢复时查表。
#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub(crate) enum GearPulse {
    #[default]
    Equip,
    Inactive,
    Waiting { next: u64, expires: u64 },
}

impl HostileUnit {
    //按游戏分钟计算恢复间隔，满血不暂停时钟，死亡后不再触发。
    pub(crate) fn advance_gear_pulse(&mut self, resources: &sh_assets::defs::ResourceCatalog, now: u64) {
        match self.gear_pulse {
            GearPulse::Inactive => return,
            GearPulse::Waiting { next, expires } if now < next && now < expires => return,
            _ => {}
        }
        let data = resources.vanilla.as_ref().unwrap();
        let Some(rule) = self.tuning(data).and_then(|def| def.moves.recovery(self.id)) else {
            self.gear_pulse = GearPulse::Inactive;
            return;
        };
        let ticks = |minutes: f32| (minutes * crate::calendar::TICKS_PER_HOUR as f32 / 60.0).round().max(1.0) as u64;
        let interval = ticks(rule.minutes);
        let apply = if let GearPulse::Waiting { next, expires } = self.gear_pulse {
            if now >= expires {
                self.gear_pulse = GearPulse::Inactive;
                rule.on_expiry
            } else {
                self.gear_pulse = GearPulse::Waiting { next: next + interval, expires };
                true
            }
        } else {
            let expires = rule.duration_minutes.map_or(u64::MAX, |minutes| now + ticks(minutes));
            self.gear_pulse = GearPulse::Waiting { next: now + interval, expires };
            rule.immediate
        };
        if apply {
            let amount = if rule.percentage { self.max_hp * rule.amount } else { rule.amount };
            self.hp += self.received_healing(resources, amount);
        }
    }

    //索敌、追击和起手判断使用同一件装备的射程或近战距离。
    pub(crate) fn range(&self, data: &VanillaData) -> f32 {
        if let Some(def) = self.tuning(data) {
            if let Some(ranged) = def.moves.ranged(self.id) { return ranged.range; }
            if let Some(melee) = def.moves.melee(self.id) { return melee.range; }
        }
        self.kind.special_range()
    }

}

//战斗、狩猎和人物面板共用当前穿戴与职业等级。
impl GameWorld {
    //以最终模板和编号一次确定初始战斗属性、装备和奖励。
    pub(crate) fn make_hostile(&mut self, kind: MonsterKind, pos: [f32; 3], score: u32, template: Option<String>) -> HostileUnit {
        let id = self.alloc_entity_id();
        self.hostile_with_id(id, kind, pos, score, template)
    }

    //部分出击任务在分配兵种时就占用了编号，沿用该编号生成实体。
    pub(crate) fn hostile_with_id(&self, id: u32, kind: MonsterKind, pos: [f32; 3], score: u32, template: Option<String>) -> HostileUnit {
        let data = self.resources.vanilla.as_ref().expect_text("sim.combat.enemy_needs_monster_template_go");
        let (hp, armor, stats) = match kind {
            MonsterKind::TitanGary => (500.0, 0.0, EnemyStats::default()),
            MonsterKind::BuildingTentacle => (data.tentacles.siege.health, 0.0, EnemyStats::default()),
            MonsterKind::SnaringTentacle => (data.tentacles.trap.health, 0.0, EnemyStats::default()),
            _ => {
                let key = template.as_deref().or_else(|| kind.tuning_key()).expect_text("sim.combat.average_enemy_lacks_battle_template");
                EnemyStats::evaluate(kind, id, &data.monsters_gm.monsters[key], score, self.game_mode, data)
            }
        };
        HostileUnit {
            id, kind, pos, yaw: 0.0, hp, max_hp: hp, attack_cd: 0.5,
            target_citizen: None, siege_aim: None, raiding: false, spawn_pos: pos,
            wave_id: 0, target_town: None, camp_id: None, healing_target: None,
            custom_name: None, anim_time: 0.0, moving: false, attack_anim_timer: 0.0,
            melee_pose: None, melee_sound: None, panic: None, gear_pulse: Default::default(),
            template, guard: None, armor, stats, buffs: Default::default(),
            dev_custom: Default::default(), ailments: Default::default(),
            carried_loot: None, defeated_by: None, swing_count: 0, patrol_timer: 0.0,
            retreat_goal: None, repath_timer: 0.0, path: Default::default(),
        }
    }

    //面板显示实战使用的武器和肌力合计值。
    pub fn hostile_power(&self, m: &HostileUnit) -> f32 {
        m.attack_power()
    }

    //战士选敌、居民避险和战斗配乐都使用遭遇实际指定的敌人。
    pub fn hostile_menace(&self, m: &HostileUnit) -> f32 {
        m.dev_custom.menace.unwrap_or_else(|| self.hostile_perception(m).0)
    }

    //在同一次模板查询中取得威慑、感知范围和实体半径。
    pub(crate) fn hostile_perception(&self, m: &HostileUnit) -> (f32, f32, f32) {
        let data = self.resources.vanilla.as_ref().expect_text("sim.combat.enemy_deterrence_requires_monster_templates");
        let sight = data.constants.battle.monster_sight;
        match m.kind {
            crate::MonsterKind::TitanGary => (140.0, sight, 0.5),
            crate::MonsterKind::BuildingTentacle => (data.tentacles.siege.menace, sight, 0.5),
            crate::MonsterKind::SnaringTentacle => (data.tentacles.trap.menace, sight, 0.5),
            _ => {
                let def = m.tuning(data).expect_text("sim.combat.enemy_lacks_deterrent_template");
                let menace = if def.military.is_some() { m.stats.menace } else { def.menace };
                (menace * self.mod_state.battle.vigor(m.id, &self.resources, false), def.moves.sight.unwrap_or(sight), def.moves.radius)
            }
        }
    }

    //职业与受击状态只调整武器的基础伤害，肌力加成随后计入。
    pub fn attack_power(&self, c: &Citizen) -> f32 {
        let base = c.gear.slot(GearSlot::MainHand).map_or_else(
            || self.issued_gear(c, GearSlot::MainHand).map_or(0.0, |item| item.stats.damage),
            |item| item.atk,
        );
        let rules = &self.resources.vanilla.as_ref().expect_text("sim.combat.combat_parameters_loaded_yet").constants.battle;
        let bonus = 1.0 + self.job_benefits(c).battle.damage + c.buffs.temper_damage();
        let power = if let Some(scale) = self.main_flight(c).and_then(|v| v.rules.damage_per_body) {
            base * (bonus + scale * f32::from(c.condition_body(&self.resources)))
        } else {
            base * bonus + c.muscle(self) * rules.muscle_factor + rules.muscle_base
        };
        let power = if c.buffs.fervor > 0 && let Some((rule, _)) = &self.job_work(c).training {
            power + f32::from(c.buffs.fervor) * rule.fervor.damage
        } else { power };
        let attack = c.conditions(&self.resources).fold(power, |p, (def, _, n)| p * def.damage.powi(n as i32));
        attack * c.pavise(self).map_or(1.0, |p| p.damage) * self.campaigns.attack_mult() * c.buffs.exposure.map_or(1.0, |e| e.modifiers.attack)
    }

    //领到的装备替换同槽默认装备，双手装备占用的副手不提供护甲。
    pub fn defense(&self, c: &Citizen) -> f32 {
        let armor: f32 = GearSlot::ALL.into_iter().map(|slot| {
            if slot == GearSlot::LeftArm && c.gear.offhand_locked() { return 0.0; }
            c.gear.slot(slot).map_or_else(|| self.issued_gear(c, slot).map_or(0.0, |item| item.stats.armor), |item| item.def)
        }).sum();
        let armor = if let Some((rule, job)) = &self.job_work(c).training
            && self.citizens.iter().any(|p| p.owner == c.owner && p.highest_level_for(*job) >= rule.support.1) {
            armor + f32::from(rule.support.2)
        } else { armor };
        (armor * (1.0 + self.job_benefits(c).battle.armor)).round().max(0.0)
    }

    //主手实物优先于职业配发，专属射击动作优先于普通弹道。
    fn main_attack(&self, c: &Citizen) -> (f32, Option<&RangedWeapon>, Option<FlightSpec>) {
        let (range, item, projectile) = if let Some(item) = c.gear.slot(GearSlot::MainHand) {
            let launch = if item.is_ranged {
                self.resources.get(item.resource).meta.equipment.as_ref().and_then(|e| e.projectile)
            } else { None };
            (item.range, Some(item.resource), launch)
        } else if let Some(item) = self.issued_gear(c, GearSlot::MainHand) {
            (item.stats.range, item.resource, item.projectile)
        } else {
            return (0.0, None, None);
        };
        let weapon = item.and_then(|id| self.resources.vanilla.as_ref()?.constants.archery.weapons.get(&id));
        (range, weapon, projectile)
    }

    //带专属动作的射击与普通远射都可配置体魄和穿甲规则。
    fn main_flight(&self, c: &Citizen) -> Option<FlightSpec> {
        let (_, weapon, projectile) = self.main_attack(c);
        weapon.map(|w| w.flight).or(projectile)
    }

    //动画、音轨与穿甲结算使用相同的武器定义。
    pub fn ranged_weapon(&self, c: &Citizen) -> Option<&RangedWeapon> {
        if self.resources.vanilla.as_ref()?.constants.archery.weapons.is_empty() { return None; }
        self.main_attack(c).1
    }

    //选位和实际出手使用相同的发射点、受击高度和弹速。
    pub(crate) fn attack_reach(&self, c: &Citizen) -> AttackReach {
        let rules = &self.resources.vanilla.as_ref().expect_text("sim.combat.combat_parameters_loaded_yet").constants;
        let (range, weapon, projectile) = self.main_attack(c);
        let launch = weapon.map(|w| w.flight).or(projectile)
            .or_else(|| (c.job == JobId::Archer).then_some(rules.archery.bow));
        let bonus = if launch.is_some() {
            self.job_benefits(c).battle.range + c.pavise(self).map_or(0.0, |p| p.range) + c.weather_effects().map(|e| e.range).sum::<f32>()
        } else { rules.battle.human_reach };
        let growth = if launch.is_some() { c.growth(&self.resources).map_or(0., |(g, n)| g.range * n) } else { 0. };
        let base = c.stat(&self.resources, sh_assets::native::Point::AttackRange, (range + bonus).max(0.0) * (1. + growth), launch.is_some());
        AttackReach { base, launch }
    }

    //面板没有指定目标，按默认的半格半径展示近战距离。
    pub fn attack_range(&self, c: &Citizen) -> f32 {
        self.attack_reach(c).against(0.5)
    }

    //出手动作、命中帧和冷却使用同一速度倍率。
    pub fn mod_attack_speed(&self, c: &Citizen) -> f32 {
        c.stat(&self.resources, sh_assets::native::Point::AttackSpeed, 1.0, self.attack_reach(c).launch.is_some()).clamp(0.05, 100.0)
    }

    //面板和投射物命中时查询当前职业提供的护甲忽略比例。
    pub fn armor_pierce(&self, c: &Citizen) -> f32 {
        let job = (-self.job_benefits(c).battle.target_armor).clamp(0.0, 1.0);
        let (_, weapon, projectile) = self.main_attack(c);
        let value = weapon.map(|w| w.flight).or(projectile).and_then(|f| f.rules.pierce_override)
            .unwrap_or_else(|| weapon.map_or(job, |w| 1.0 - (1.0 - job) * (1.0 - w.pierce)));
        c.stat(&self.resources, sh_assets::native::Point::ArmorPierce, (value + self.dev_pierce_bonus).clamp(0.0, 1.0), self.attack_reach(c).launch.is_some()).min(1.0)
    }
}

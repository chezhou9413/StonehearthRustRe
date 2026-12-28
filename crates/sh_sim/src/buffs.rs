use sh_assets::i18n::{self as lang, ExpectText as _};
mod arrows;
mod rebuke;

use serde::{Deserialize, Serialize};
use sh_assets::defs::ResourceCatalog;
pub use sh_assets::vanilla::town_bonuses::CheerDay;

//职业光环、药剂、技能与环境产生的增益和减益。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BuffKind {
    //草药师全城补剂的时长和倍率由物品关联的增益定义决定。
    StrengthTonic,
    StaminaTonic,
    CourageTonic,
    EnergyTonic,
    Potion(sh_assets::defs::ResourceId),
    //两级力量光环各有独立的效果和剩余时间。
    ClericMinorMuscleAura,
    ClericMajorMuscleAura,
    //骑士勇气光环按受益者的增益定义加成。
    KnightCourageAura,
    // 骑士嘲讽（迫使怪物锁定该骑士）
    KnightTaunted,
    //职业技能和机械陷阱的减速分别计时。
    FireArrowDot,
    CrippledSlow,
    TrapSlow(sh_assets::defs::ResourceId),
    // 牧羊人/猎人野外增益与天气寒冻
    ShepherdSolitary,
    WeatherChill,
    Lucky,
    Lightning,
    TitanWave,
    Sandstorm,
    //旗帜鼓舞可叠层，平民警戒的基础勇气独立保留。
    TownAlertCourage,
    //记录本次实际增加的属性，转城和再出发时据此还原基础值。
    DeityBlessing([u8; 3]),
    WolfBlessing([u8; 3]),
    AmberstoneVisit,
    //欢庆炉火每日清晨从十种祝福中选择一项。
    Cheer(CheerDay),
    Furious,
    Winded,
    Stenched,
    Groggy,
    UndeadInfection,
    AlertReady,
    //同一治疗效果在短暂的生效期间只恢复一次生命。
    ClericHealing(u64),
    //来客效果与该居民抽中的外观编号，保存期间不更换颜色。
    Guest(u16, u8),
    Weakening(u64),
    Rebuke(sh_assets::defs::ResourceId),
    MinorStench,
    Hamstrung,
    Bleeding,
    Demoralized,
}

impl BuffKind {
    //人物状态栏与城镇面板共用短名称。
    pub fn label(self) -> &'static str {
        match self {
            Self::StrengthTonic => lang::tr("sim.buffs.power_medicine"),
            Self::StaminaTonic => lang::tr("sim.buffs.resistants"),
            Self::CourageTonic => lang::tr("sim.buffs.courage_medicine"),
            Self::EnergyTonic => lang::tr("sim.buffs.vibrant"),
            Self::Potion(_) => lang::tr("sim.buffs.potion"),
            Self::ClericMinorMuscleAura => lang::tr("sim.buffs.primary_power_halo_pastors"),
            Self::ClericMajorMuscleAura => lang::tr("sim.buffs.priest_s_power_radiant"),
            Self::ClericHealing(_) => lang::tr("sim.buffs.treatment_halo"),
            Self::Guest(..) => lang::tr("sim.buffs.guests_pranks"),
            Self::Weakening(_) => lang::tr("sim.buffs.weak_halo"),
            Self::Rebuke(_) => lang::tr("sim.buffs.reprisal"),
            Self::Hamstrung => lang::tr("sim.buffs.hamstrung"),
            Self::Bleeding => lang::tr("sim.buffs.bleeding"),
            Self::Demoralized => lang::tr("sim.buffs.demoralized"),
            Self::KnightCourageAura => lang::tr("sim.buffs.knight_courage"),
            Self::KnightTaunted => lang::tr("sim.buffs.knights"),
            Self::FireArrowDot => lang::tr("sim.buffs.fire_arrows_burning"),
            Self::CrippledSlow => lang::tr("sim.buffs.slow_arrows"),
            Self::TrapSlow(_) => lang::tr("sim.buffs.trap_slows_down"),
            Self::ShepherdSolitary => lang::tr("sim.buffs.alone_nature"),
            Self::WeatherChill => lang::tr("sim.buffs.s_cold_wind"),
            Self::Lucky => lang::tr("sim.buffs.lucky_day"),
            Self::Lightning => lang::tr("sim.buffs.s_lightning_strike"),
            Self::TitanWave => lang::tr("sim.buffs.hit_wave_corruption"),
            Self::Sandstorm => lang::tr("sim.buffs.hit_sandstorm"),
            Self::TownAlertCourage => lang::tr("sim.buffs.city_alert_encouraging"),
            Self::AlertReady => lang::tr("sim.buffs.town_defense_alert_courage_rises"),
            Self::DeityBlessing(_) => lang::tr("sim.buffs.god_bless"),
            Self::WolfBlessing(_) => lang::tr("sim.buffs.blessed_wolf"),
            Self::AmberstoneVisit => lang::tr("sim.buffs.amber_stone_visiting_school"),
            Self::Cheer(CheerDay::Peasant) => lang::tr("sim.buffs.workday"),
            Self::Cheer(CheerDay::Racing) => lang::tr("sim.buffs.race_day"),
            Self::Cheer(CheerDay::Health) => lang::tr("sim.buffs.day_rehabilitation"),
            Self::Cheer(CheerDay::Hero) => lang::tr("sim.buffs.hero_day"),
            Self::Cheer(CheerDay::Wisdom) => lang::tr("sim.buffs.smart_day"),
            Self::Cheer(CheerDay::Muse) => lang::tr("sim.buffs.imam_day"),
            Self::Cheer(CheerDay::Jungle) => lang::tr("sim.buffs.day_full"),
            Self::Cheer(CheerDay::Fast) => lang::tr("sim.buffs.ramadan_day"),
            Self::Cheer(CheerDay::Vigil) => lang::tr("sim.buffs.night_watch"),
            Self::Cheer(CheerDay::Poultry) => lang::tr("sim.buffs.boyoshi"),
            Self::Furious => lang::tr("sim.buffs.burning_anger"),
            Self::Winded => lang::tr("sim.buffs.panting"),
            Self::Stenched => lang::tr("sim.buffs.smells_different"),
            Self::MinorStench => lang::tr("sim.buffs.s_slight_smell"),
            Self::Groggy => lang::tr("sim.buffs.sleeping_eyes"),
            Self::UndeadInfection => lang::tr("sim.buffs.spirit_death_we_t_rely"),
        }
    }
}

//临时增益保留来源和实际生效的属性加值，施加者离职后按原时长消退。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ActiveBuff {
    pub kind: BuffKind,
    pub remaining_secs: f32,
    pub source_id: u32,
    pub stacks: u32,
    pub(crate) attribute_bonus: f32,
}

impl ActiveBuff {
    //头像和档案共用实际生效的数值与层数。
    pub fn status_label(&self, resources: &sh_assets::defs::ResourceCatalog) -> String {
        match self.kind {
            BuffKind::Potion(item) => format!("{} × {}", resources.get(item).display_name, self.stacks),
            BuffKind::Guest(id, _) => lang::resolve_text(&resources.encounters.guest_effects[id as usize].label),
            BuffKind::Rebuke(item) => {
                let effect = resources.get(item).meta.equipment.as_ref().unwrap().rebuke.as_ref().unwrap();
                lang::trf("sim.buffs.reprisal_courage_treatment", &[format_args!("{}", effect.rank),
                            format_args!("{:.0}", effect.courage * 100.0),
                            format_args!("{:.0}", effect.healing * 100.0)])
            }
            BuffKind::Hamstrung | BuffKind::Demoralized =>
                format!("{} −{:.0}%", self.kind.label(), self.attribute_bonus * 100.0),
            BuffKind::Weakening(id) => {
                let speed = resources.vanilla.as_ref().unwrap().jobs.weaknesses[&id].speed * self.stacks as f32;
                lang::trf("sim.buffs.weakness_we_ve_got_spare", &[format_args!("{}", self.stacks),
                            format_args!("{:.0}", self.attribute_bonus.powi(self.stacks as i32) * 100.0),
                            format_args!("{speed:+}")])
            }
            BuffKind::FireArrowDot => {
                let a = &resources.vanilla.as_ref().expect_text("sim.buffs.burning_requires_arrow_bag_definition").constants.archery.arrows;
                lang::trf("sim.buffs.every_minute_loss_little_life", &[format_args!("{}", self.kind.label()),
                            format_args!("{}", a.pulse_minutes),
                            format_args!("{}", a.pulse_damage)])
            }
            BuffKind::TrapSlow(_) if self.attribute_bonus != 0.0 =>
                lang::trf("sim.buffs.quicken_original_wounded", &[format_args!("{}", self.kind.label()),
                            format_args!("{:.0}", self.slow_factor(resources) * 100.0),
                            format_args!("{:+.0}", self.attribute_bonus * 100.0)]),
            BuffKind::CrippledSlow | BuffKind::TrapSlow(_) =>
                lang::trf("sim.buffs.quicken_original", &[format_args!("{}", self.kind.label()),
                            format_args!("{:.0}", self.slow_factor(resources) * 100.0)]),
            BuffKind::AmberstoneVisit => {
                let visit = &resources.vanilla.as_ref().expect_text("sim.buffs.visiting_schools_need_clan_definition").amberstone.visit;
                lang::trf("sim.buffs.inspired_courage_compassion", &[format_args!("{}", self.kind.label()),
                            format_args!("{:+}", visit.inspiration),
                            format_args!("{:+}", visit.diligence),
                            format_args!("{:+}", visit.compassion)])
            }
            BuffKind::TownAlertCourage => lang::trf("sim.buffs.levels_courage", &[format_args!("{}", self.kind.label()),
                format_args!("{}", self.stacks),
                format_args!("{:.2}", self.attribute_bonus)]),
            BuffKind::AlertReady => lang::trf("sim.buffs.town_defense_alert_courage", &[format_args!("{:+}", self.attribute_bonus)]),
            BuffKind::KnightCourageAura => lang::trf("sim.buffs.courage", &[format_args!("{}", self.kind.label()), format_args!("{:+}", self.attribute_bonus)]),
            BuffKind::Furious | BuffKind::Winded =>
                lang::trf("sim.buffs.weapons_injuries", &[format_args!("{}", self.kind.label()), format_args!("{:+.0}", self.attribute_bonus * 100.0)]),
            BuffKind::ClericMinorMuscleAura | BuffKind::ClericMajorMuscleAura =>
                lang::trf("sim.buffs.fiber", &[format_args!("{}", self.kind.label()), format_args!("{:+}", self.attribute_bonus)]),
            _ => self.kind.label().to_owned(),
        }
    }

    //箭袋与机关可以同时减速，每个图标显示自身的倍率。
    fn slow_factor(&self, resources: &ResourceCatalog) -> f32 {
        match self.kind {
            BuffKind::CrippledSlow => resources.vanilla.as_ref().expect_text("sim.buffs.slow_down_requires_arrow_bag").constants.archery.arrows.speed_multiplier,
            BuffKind::TrapSlow(item) => resources.get(item).meta.siege_gizmo.as_ref().and_then(|spec| spec.trap.as_ref())
                .expect_text("sim.buffs.state_trap_requires_definition_speed").speed,
            _ => unreachable!("{}", lang::tr("sim.buffs.only_slow_arrows_machine_use")),
        }
    }

    //常驻状态没有倒计时，头像和档案都显示游戏内分钟。
    pub fn remaining_minutes(&self) -> Option<f32> {
        (self.remaining_secs != f32::MAX).then(|| self.remaining_secs * 60.0 / crate::calendar::SIM_SECONDS_PER_HOUR)
    }

    //长时状态按固定步长倒计时，避免反复累减小数导致恢复晚一步。
    pub(crate) fn elapse(&mut self, dt: f32, resources: &ResourceCatalog) {
        if matches!(self.kind, BuffKind::Cheer(_) | BuffKind::UndeadInfection | BuffKind::AmberstoneVisit) {
            let step = crate::calendar::FIXED_TICK_DT;
            self.remaining_secs = ((self.remaining_secs - dt) / step).round() * step;
        } else {
            self.remaining_secs -= dt;
        }
        if let BuffKind::Weakening(id) = self.kind && self.remaining_secs <= 0.0 {
            let rule = &resources.vanilla.as_ref().unwrap().jobs.weaknesses[&id];
            while self.remaining_secs <= 0.0 && self.stacks > u32::from(rule.decay) {
                self.stacks -= u32::from(rule.decay);
                self.remaining_secs += rule.duration * crate::calendar::SIM_SECONDS_PER_HOUR;
            }
        }
        //只有自然到期才进入疲惫，保留本步越过到期时刻的时间。
        if self.kind == BuffKind::Furious && self.remaining_secs <= 0.0 {
            let rules = resources.vanilla.as_ref().expect_text("sim.buffs.temper_needs_defined_state_attack").constants.battle.hothead;
            self.kind = BuffKind::Winded;
            self.remaining_secs += rules.winded_hours * crate::calendar::SIM_SECONDS_PER_HOUR;
            self.attribute_bonus = rules.winded_damage;
        }
    }
}

//增益集合保存各状态持续时间和沙尘天气的生效间隔。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BuffSet {
    pub(crate) exposure: Option<crate::weather_events::exposure::Active>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) secondary_weather: Vec<crate::weather_events::exposure::Secondary>,
    pub(crate) cold_wound: Option<(sh_assets::vanilla::weather::exposure::ColdWound, u8)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) conditions: Vec<crate::medicine::Condition>,
    pub(crate) ward_until: u64,
    #[serde(default)]
    pub(crate) medical_rest_until: u64,
    #[serde(default)]
    pub(crate) magic_treated_until: u64,
    #[serde(default)]
    pub(crate) magic_ready: u64,
    #[serde(default)]
    pub(crate) health_reduction: f32,
    pub(crate) job_body: u8,
    pub(crate) healing_time: f32,
    pub(crate) combat_time: f32,
    pub fervor: u8,
    pub active: Vec<ActiveBuff>,
    sand_pulse: f32,
    next_burn_ms: u32,
    burn_started_at: f32,
    //只在当前模拟步内记录已处理的接触时点，步末归零。
    #[serde(skip)]
    arrow_step_ms: u32,
}

impl BuffSet {
    //高级光环覆盖低级，同级重复命中只叠层并刷新计时。
    pub(crate) fn weaken(&mut self, source: u32, aura: sh_assets::vanilla::jobs::JobAura, jobs: &sh_assets::vanilla::jobs::JobCatalog) {
        let def = &jobs.weaknesses[&aura.effect_id];
        let mut stacks = 1;
        if let Some(old) = self.active.iter().find(|b| matches!(b.kind, BuffKind::Weakening(_)))
            && let BuffKind::Weakening(id) = old.kind {
            if jobs.weaknesses[&id].rank > def.rank { return; }
            if id == aura.effect_id { stacks = (old.stacks + 1).min(u32::from(def.max_stacks)); }
        }
        self.active.retain(|b| !matches!(b.kind, BuffKind::Weakening(_)));
        self.active.push(ActiveBuff { kind: BuffKind::Weakening(aura.effect_id), source_id: source, stacks,
            remaining_secs: aura.duration * crate::calendar::SIM_SECONDS_PER_HOUR, attribute_bonus: aura.amount });
    }

    //每层攻击力按倍率连乘，与已有的护甲、天气分别计算。
    pub(crate) fn weakened_power(&self) -> f32 {
        self.active.iter().find(|b| matches!(b.kind, BuffKind::Weakening(_)))
            .map_or(1.0, |b| b.attribute_bonus.powi(b.stacks as i32))
    }

    //移动属性逐层相加后再交给陷阱、箭矢等速度倍率。
    pub(crate) fn weakened_speed(&self, base: f32, jobs: &sh_assets::vanilla::jobs::JobCatalog) -> f32 {
        self.active.iter().find_map(|b| match b.kind {
            BuffKind::Weakening(id) => Some((base + jobs.weaknesses[&id].speed * b.stacks as f32).max(0.0)),
            _ => None,
        }).unwrap_or(base)
    }

    //属性、派工和外观按同一状态的到期时间恢复。
    pub fn guest_effects<'a>(&'a self, resources: &'a ResourceCatalog)
        -> impl Iterator<Item = (u16, u8, &'a sh_assets::encounters::GuestEffectKind)> + 'a {
        self.active.iter().filter_map(|b| match b.kind {
            BuffKind::Guest(id, variant) => Some((id, variant, &resources.encounters.guest_effects[id as usize].effect)),
            _ => None,
        })
    }

    //舞步间的散步只使用附近格，遇到战斗和急救照常让路。
    pub(crate) fn dance_radius(&self, resources: &ResourceCatalog) -> Option<i32> {
        self.guest_effects(resources).find_map(|(_, _, e)| match e {
            sh_assets::encounters::GuestEffectKind::Dance { radius } => Some(i32::from(*radius)),
            _ => None,
        })
    }

    //首次接触立即结算，反复接触只续期，不重置三分钟间隔。
    pub(crate) fn sand_pulse_due(&mut self, dt: f32) -> bool {
        if !self.has(BuffKind::Sandstorm) { return false; }
        let due = self.sand_pulse <= 0.0;
        if due { self.sand_pulse += crate::calendar::SIM_SECONDS_PER_HOUR / 20.0; }
        self.sand_pulse -= dt;
        due
    }

    //治疗光环的短时生效记录按隐藏，不占状态栏。
    pub fn visible(&self) -> impl Iterator<Item = &ActiveBuff> {
        self.active.iter().filter(|b| !matches!(b.kind, BuffKind::ClericHealing(_)))
    }

    //按实际获得的异味计算同情心，升级或转职不会改变已有状态的强度。
    pub(crate) fn stench(&self) -> Option<bool> {
        self.active.iter().find_map(|b| match b.kind {
            BuffKind::Stenched => Some(false),
            BuffKind::MinorStench => Some(true),
            _ => None,
        })
    }

    //屠宰累加同档异味的时长，轻微异味会排斥普通异味。
    pub(crate) fn apply_stench(&mut self, improved: bool, resources: &ResourceCatalog, who: u32) {
        if improved {
            self.active.retain(|b| b.kind != BuffKind::Stenched);
        } else if self.has(BuffKind::MinorStench) { return; }
        let kind = if improved { BuffKind::MinorStench } else { BuffKind::Stenched };
        let hours = resources.herding.shepherd(improved).stench_hours;
        self.apply(kind, hours * crate::calendar::SIM_SECONDS_PER_HOUR, who);
    }

    //同一效果续期，来自不同增益定义的属性分别结算。
    pub fn apply(&mut self, kind: BuffKind, duration_secs: f32, source_id: u32) {
        if let Some(ex) = self.active.iter_mut().find(|b| b.kind == kind) {
            if matches!(kind, BuffKind::Stenched | BuffKind::MinorStench) {
                ex.remaining_secs += duration_secs;
            } else {
                ex.remaining_secs = ex.remaining_secs.max(duration_secs);
            }
            ex.source_id = source_id;
        } else {
            if kind == BuffKind::Sandstorm { self.sand_pulse = 0.0; }
            self.active.push(ActiveBuff {
                kind,
                remaining_secs: duration_secs,
                source_id,
                stacks: 1,
                attribute_bonus: 0.0,
            });
        }
    }

    //同种效果只保留一份实际生效的属性修正。
    pub(crate) fn apply_attribute(&mut self, kind: BuffKind, seconds: f32, source: u32, amount: f32) {
        self.apply(kind, seconds, source);
        if let Some(active) = self.active.iter_mut().find(|b| b.kind == kind) {
            active.attribute_bonus = amount;
        }
    }

    //箭袋状态在各次飞行接触之间单独推进，其他状态每步统一计时。
    pub fn tick(&mut self, dt: f32, resources: &ResourceCatalog) {
        self.active.retain_mut(|b| {
            if matches!(b.kind, BuffKind::FireArrowDot | BuffKind::CrippledSlow) { return true; }
            b.elapse(dt, resources);
            b.remaining_secs > 0.0
        });
    }

    #[inline]
    pub fn has(&self, kind: BuffKind) -> bool {
        self.active.iter().any(|b| b.kind == kind)
    }

    //连续受击不续期，疲惫结束后才能再次发怒。
    pub(crate) fn enrage(&mut self, source: u32, rules: sh_assets::vanilla::jobs::HotheadRules) {
        if self.active.iter().any(|b| matches!(b.kind, BuffKind::Furious | BuffKind::Winded)) { return; }
        let seconds = rules.furious_hours * crate::calendar::SIM_SECONDS_PER_HOUR;
        self.apply_attribute(BuffKind::Furious, seconds, source, rules.furious_damage);
    }

    //音轨、爆发粒子和循环火光共用模拟时间，客机中途加入时从当前进度播放。
    pub fn furious_elapsed(&self, resources: &ResourceCatalog) -> Option<f32> {
        let active = self.active.iter().find(|b| b.kind == BuffKind::Furious)?;
        let rules = resources.vanilla.as_ref().expect_text("sim.buffs.temper_needs_defined_state_attack").constants.battle.hothead;
        Some((rules.furious_hours * crate::calendar::SIM_SECONDS_PER_HOUR - active.remaining_secs).max(0.0))
    }

    //怒气和疲惫调整武器基础伤害，与职业修正相加。
    pub(crate) fn temper_damage(&self) -> f32 {
        self.active.iter().find(|b| matches!(b.kind, BuffKind::Furious | BuffKind::Winded))
            .map_or(0.0, |b| b.attribute_bonus)
    }

    //束缚期间的易伤随同一状态生效和到期。
    pub(crate) fn trap_damage_multiplier(&self) -> f32 {
        1.0 + self.active.iter().filter(|b| matches!(b.kind, BuffKind::TrapSlow(_)))
            .map(|b| b.attribute_bonus).sum::<f32>()
    }

    //肌力光环先相加，补剂按最终属性乘算。
    pub fn muscle_bonus(&self) -> f32 {
        self.active.iter().filter(|b| matches!(b.kind, BuffKind::ClericMinorMuscleAura | BuffKind::ClericMajorMuscleAura))
            .map(|b| b.attribute_bonus).sum()
    }

    //旗帜每次脉冲叠一层，达到上限后只刷新全部层的剩余时间。
    pub(crate) fn rally(&mut self, rules: sh_assets::vanilla::jobs::AlertRules) {
        let seconds = rules.duration_hours * crate::calendar::SIM_SECONDS_PER_HOUR;
        if let Some(buff) = self.active.iter_mut().find(|b| b.kind == BuffKind::TownAlertCourage) {
            buff.remaining_secs = seconds;
            if buff.stacks < rules.max_stacks {
                buff.stacks += 1;
                buff.attribute_bonus *= rules.multiplier;
            }
        } else {
            self.apply_attribute(BuffKind::TownAlertCourage, seconds, 0, rules.multiplier);
        }
    }

    //骑士光环先增加勇气点数，警戒鼓舞再按层数乘算。
    pub fn courage(&self, mut base: f32) -> f32 {
        let mut multiplier = 1.0;
        for b in &self.active {
            match b.kind {
                BuffKind::KnightCourageAura | BuffKind::AlertReady => base += b.attribute_bonus,
                BuffKind::TownAlertCourage => multiplier = b.attribute_bonus,
                _ => {}
            }
        }
        base * multiplier
    }

    //移动状态的倍率在速度属性之外结算。
    pub fn move_speed_mult(&self, resources: &ResourceCatalog) -> f32 {
        let mut m = 1.0;
        for b in &self.active {
            match b.kind {
                BuffKind::Cheer(CheerDay::Hero) => m *= resources.town_bonuses().hero_speed,
                BuffKind::Cheer(CheerDay::Peasant) => m *= resources.town_bonuses().peasant_speed,
                BuffKind::Cheer(CheerDay::Racing) => m *= resources.town_bonuses().racing_speed,
                BuffKind::CrippledSlow | BuffKind::TrapSlow(_) => m *= b.slow_factor(resources),
                BuffKind::Hamstrung => m *= 1.0 - b.attribute_bonus,
                BuffKind::TitanWave | BuffKind::Sandstorm => m *= 0.60,
                BuffKind::WeatherChill => m *= 0.85,
                BuffKind::Groggy => m *= 0.75,
                _ => {}
            }
        }
        m
    }
}

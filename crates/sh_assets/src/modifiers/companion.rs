use crate::error::{AssetError, Result};
use serde::{Deserialize, Serialize};

//对应内置战斗动作，动作资源由单位骨架提供。
#[derive(Debug, Default, Copy, Clone, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Motion {
    #[default]
    Melee,
    Bite,
    Claws,
    ChromaticBreath,
    FireBreath,
    IceBreath,
    NatureBreath,
}

//状态类型与表现动作独立。
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Element { Poison = 1, Burn, Slow, Vulnerable }

//百分比效果用小数，持续伤害为每秒点数。
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Effect {
    pub kind: Element,
    pub seconds: u16,
    pub base: f32,
    #[serde(default)]
    pub growth: f32,
    pub cap: f32,
}

//按单位或共用模板配置战斗、成长和命中行为。
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Companion {
    pub motion: Motion,
    pub duration: f32,
    pub contact: f32,
    pub cooldown: f32,
    pub aggro: f32,
    pub chase: f32,
    pub reach: f32,
    pub body_radius: f32,
    pub radius: f32,
    pub targets: usize,
    pub pierce: f32,
    pub effect: Option<Effect>,
    pub xp_per_kill: u32,
    pub levels: Vec<u32>,
    pub health_growth: f32,
    pub power_growth: f32,
    pub armor_growth: f32,
}

impl Default for Companion {
    //只标记 attack 的单位有单体近战，不自动产生特殊效果。
    fn default() -> Self {
        Self {
            motion: Motion::Melee, duration: 0.8, contact: 0.24, cooldown: 1.0,
            aggro: 22.0, chase: 40.0, reach: 1.8, body_radius: 0.5, radius: 0.0, targets: 1,
            pierce: 0.0, effect: None, xp_per_kill: 0, levels: Vec::new(),
            health_growth: 0.0, power_growth: 0.0, armor_growth: 0.0,
        }
    }
}

impl Companion {
    //每个经验阈值对应升一级，最高等级为表长加一。
    pub fn max_level(&self) -> u8 { self.levels.len() as u8 + 1 }

    //加载时拒绝无效时间、零经验循环、无限制范围和负向伤害。
    pub(crate) fn validate(&self, uri: &str) -> Result<()> {
        let valid = |v: f32| v.is_finite() && v >= 0.0;
        if !(0.05..=120.0).contains(&self.duration) || !(0.0..=self.duration).contains(&self.contact)
            || !(0.05..=600.0).contains(&self.cooldown) || !(0.1..=256.0).contains(&self.aggro)
            || !(self.aggro..=512.0).contains(&self.chase) || !(0.1..=128.0).contains(&self.reach)
            || !(0.1..=12.0).contains(&self.body_radius) || !(0.0..=128.0).contains(&self.radius) || !(1..=128).contains(&self.targets)
            || !(0.0..=1.0).contains(&self.pierce) || self.levels.len() > 254 || self.levels.contains(&0)
            || ![self.health_growth, self.power_growth, self.armor_growth].into_iter().all(valid)
            || self.effect.is_some_and(|e| e.seconds == 0 || ![e.base, e.growth, e.cap].into_iter().all(valid)
                || e.cap < e.base || matches!(e.kind, Element::Slow) && e.cap > 0.9) {
            return Err(AssetError::Definition(format!("{uri} 的战宠动作、距离、效果或成长参数无效")));
        }
        Ok(())
    }
}

use crate::error::{AssetError, Result};
use serde::{Deserialize, Serialize};

//追踪弹每步指向目标，其他弹型在出手时锁定飞行方向。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Trajectory {
    #[default]
    Tracking,
    Direct,
    Low,
    High,
}

//投射物沿用武器的速度和挂点，数值在加载时完成校验。
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Shot {
    pub mode: Trajectory,
    pub gravity: f32,
    pub angle_deg: f32,
    pub lead: bool,
    pub pierce_targets: u32,
    pub falloff: f32,
    pub stick_seconds: f32,
    pub embed: f32,
    pub tempo: f32,
    pub body_rate: f32,
    pub reload_seconds: f32,
    pub armor_bonus: f32,
    pub armor_per_body: f32,
    pub damage_per_body: Option<f32>,
    pub pierce_override: Option<f32>,
    pub armor_threshold: f32,
}

impl Default for Shot {
    //未声明弹道时保留原有追踪和命中即停的行为。
    fn default() -> Self {
        Self {
            mode: Trajectory::Tracking, gravity: 0.0, angle_deg: 60.0, lead: false,
            pierce_targets: 1, falloff: 1.0, stick_seconds: 0.0, embed: 0.0, tempo: 1.0,
            body_rate: 0.0, reload_seconds: 0.0, armor_bonus: 0.0, armor_threshold: 0.0,
            armor_per_body: 0.0, damage_per_body: None, pierce_override: None,
        }
    }
}

impl Shot {
    //固定装填时间取代普通节奏，最终速度同时用于动作时长和出手帧。
    pub fn action_speed(self, base: f32, body: u8, duration: f32) -> f32 {
        let rate = if self.reload_seconds > 0.0 { duration / self.reload_seconds }
            else { self.tempo + self.body_rate * f32::from(body) };
        (base * rate).clamp(0.05, 100.0)
    }

    //限制单发命中对象数、留在场景中的时长及物理参数。
    pub(crate) fn validate(self, uri: &str) -> Result<()> {
        if !(1..=32).contains(&self.pierce_targets) || !(0.0..=1.0).contains(&self.falloff)
            || !(0.0..=120.0).contains(&self.stick_seconds) || !(0.0..=3.0).contains(&self.embed)
            || !(0.05..=100.0).contains(&self.tempo) || !(0.0..=5.0).contains(&self.body_rate)
            || !(0.0..=300.0).contains(&self.reload_seconds) || !(5.0..=85.0).contains(&self.angle_deg)
            || !(0.0..=1000.0).contains(&self.gravity) || self.mode == Trajectory::High && self.gravity == 0.0
            || !(0.0..=10.0).contains(&self.armor_per_body)
            || self.pierce_override.is_some_and(|v| !(0.0..=1.0).contains(&v))
            || self.damage_per_body.is_some_and(|v| !(0.0..=10.0).contains(&v))
            || !(0.0..=100.0).contains(&self.armor_bonus) || !(0.0..=100000.0).contains(&self.armor_threshold) {
            return Err(AssetError::Definition(format!("{uri} 的 trajectory 弹道或装填参数超出范围")));
        }
        Ok(())
    }
}

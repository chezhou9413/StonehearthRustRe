use crate::i18n as lang;
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::rig::FRAMES_PER_SECOND;
use crate::vfs::ModVfs;
use serde_json::Value;
use super::{ArrowRules, JobClip, RangedWeapon};
use crate::defs::ResourceId;

//主动帧按原动画时间计，双发的两个时点属于同一个动作。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ShotAction {
    pub id: u64,
    pub priority: u32,
    pub level: u8,
    pub effect: String,
    pub release: Vec<f32>,
    pub clip: JobClip,
    pub cooldown: f32,
}

//由武器或箭袋指定的飞行实体，客户端和服务端共用稳定的编号。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ProjectileKind {
    #[default]
    Arrow,
    FireArrow,
    SlowArrow,
    Bolt,
    TurnipBullet,
    CorruptionBeam,
    Weapon(ResourceId),
    Gizmo(ResourceId),
    Enemy(u64),
    Skill(usize),
}

impl ProjectileKind {
    pub const ALL: [Self; 6] = [Self::Arrow, Self::FireArrow, Self::SlowArrow, Self::Bolt,
        Self::TurnipBullet, Self::CorruptionBeam];

    //本体预置弹药由箭袋、主手和机关共用。
    pub(in crate::vanilla) fn builtin(uri: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| uri == kind.entity_uri())
    }

    //箭袋未指定替换实体时沿用主手，武器本身缺省时使用普通箭。
    pub(super) fn read(data: &Value, uri: &str) -> Result<Option<Self>> {
        let Some(value) = data.get("projectile_uri") else { return Ok(None) };
        let kind = value.as_str().and_then(Self::builtin)
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.registered_flight_entity", &[format_args!("{uri}"), format_args!("{value}")])))?;
        Ok(Some(kind))
    }

    //由实体定义选择模型和常驻效果。
    pub fn entity_uri(self) -> &'static str {
        match self {
            Self::Arrow => "stonehearth:weapons:arrow",
            Self::FireArrow => "stonehearth:weapons:fire_arrow",
            Self::SlowArrow => "stonehearth:weapons:arrow:slow_arrow",
            Self::Bolt => "stonehearth:weapons:bolt",
            Self::TurnipBullet => "stonehearth:weapons:turnip_bullet",
            Self::CorruptionBeam => "stonehearth:weapons:corruption_beam:projectile",
            Self::Weapon(_) | Self::Gizmo(_) | Self::Enemy(_) | Self::Skill(_) => unreachable!("{}", lang::tr("assets.vanilla.model_projectors_searched_through_definition")),
        }
    }
}

//模型的起始位置在角色局部坐标中，目标偏移沿世界竖直方向。
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct FlightSpec {
    pub kind: ProjectileKind,
    pub start: [f32; 3],
    pub height: f32,
    pub speed: f32,
    pub rules: crate::modifiers::Shot,
}

//三种职业动作与不同飞行实体在加载时读入，模拟只访问已编译的数值。
#[derive(Debug, Clone, serde::Serialize)]
pub struct Archery {
    pub weapons: std::collections::BTreeMap<ResourceId, RangedWeapon>,
    pub can_kite: bool,
    pub arrows: ArrowRules,
    pub normal: ShotAction,
    pub fast: ShotAction,
    pub double: ShotAction,
    pub bow: FlightSpec,
}

impl FlightSpec {
    //人形动作采用通用出手点，机械装置由各自的动画定义给出位置。
    pub(crate) fn read(doc: &Value, uri: &str) -> Result<Self> {
        let data = &doc["entity_data"]["stonehearth:combat:weapon_data"];
        let kind = ProjectileKind::read(data, uri)?.unwrap_or(ProjectileKind::Arrow);
        Self::with_kind(data, uri, kind)
    }

    //机关可提供独立的弹药实体，弹道参数仍按共用的武器字段校验。
    pub(in crate::vanilla) fn with_kind(data: &Value, uri: &str, kind: ProjectileKind) -> Result<Self> {
        let invalid = || AssetError::Definition(lang::trf("assets.vanilla.speed_flight_starting_coordinates_valid", &[format_args!("{uri}")]));
        let number = |v: &Value| v.as_f64().map(|n| n as f32).filter(|n| n.is_finite()).ok_or_else(invalid);
        let speed = number(&data["projectile_speed"])?;
        if speed <= 0.0 { return Err(invalid()); }
        let start = if let Some(p) = data.get("projectile_start_offset") {
            [number(&p["x"])?, number(&p["y"])?, number(&p["z"])?]
        } else { [-0.2, 1.5, -1.0] };
        let height = if let Some(p) = data.get("projectile_end_offset") {
            if number(&p["x"])? != 0.0 || number(&p["z"])? != 0.0 { return Err(invalid()); }
            number(&p["y"])?
        } else { 1.5 };
        let mut rules: crate::modifiers::Shot = match data.get("trajectory") {
            Some(raw) => serde_json::from_value(raw.clone())
                .map_err(|e| AssetError::Definition(format!("{uri} 的 trajectory 无效，{e}")))?,
            None => Default::default(),
        };
        if let Some(n) = data.get("pierce_targets") {
            rules.pierce_targets = n.as_u64().filter(|n| (1..=32).contains(n)).ok_or_else(|| {
                AssetError::Definition(format!("{uri} 的 pierce_targets 必须在 1 到 32 之间"))
            })? as u32;
        }
        if rules.pierce_targets > 1 && rules.mode == crate::modifiers::Trajectory::Tracking {
            rules.mode = crate::modifiers::Trajectory::Direct;
        }
        if rules.mode == crate::modifiers::Trajectory::Low && rules.gravity == 0.0 {
            rules.gravity = speed * speed / 80.0;
        }
        rules.validate(uri)?;
        Ok(Self { start, height, speed, kind, rules })
    }
}

impl Archery {
    //沿职业等级表中的能力引用读取动画、事件帧和冷却时间。
    pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry, resources: &crate::defs::ResourceCatalog) -> Result<Self> {
        let read = |uri: &str| registry.load_merged_json(vfs, uri);
        let job = read("stonehearth:jobs:archer")?;
        let abilities = read(job["abilities"].as_str()
            .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.archer_s_career_lacked_competence").into()))?)?;
        let action = |id: &str| -> Result<ShotAction> {
            let invalid = || AssetError::Definition(lang::trf("assets.vanilla.archer_capabilities_invalid_rating_action", &[format_args!("{id}")]));
            let perk = job["level_data"].as_object().ok_or_else(invalid)?.values()
                .flat_map(|l| l["perks"].as_array().into_iter().flatten())
                .find(|p| p["id"] == id).ok_or_else(invalid)?;
            let level = perk["level"].as_u64().and_then(|n| u8::try_from(n).ok()).ok_or_else(invalid)?;
            let ability = read(perk["equipment"].as_str().ok_or_else(invalid)?)?;
            let attack = &ability["entity_data"]["stonehearth:combat:ranged_attacks"][0];
            let id = super::action_id(attack["name"].as_str().ok_or_else(invalid)?);
            let priority = attack["priority"].as_u64().and_then(|p| p.try_into().ok()).ok_or_else(invalid)?;
            let effect = attack["effect"].as_str().ok_or_else(invalid)?;
            let effect = format!("stonehearth/data/rigs/entities/humans/effects/{effect}.json");
            let clip = JobClip::from_effect(vfs, registry, "humans/animations/male", &read(&effect)?)?;
            let cooldown = attack["cooldown"].as_f64().map(|ms| (ms / 1000.0) as f32)
                .filter(|n| n.is_finite() && *n >= 0.0).ok_or_else(invalid)?;
            let frames = match attack.get("active_frames") {
                Some(list) => list.as_array().ok_or_else(invalid)?.as_slice(),
                None => std::slice::from_ref(&attack["active_frame"]),
            };
            let mut release = Vec::with_capacity(frames.len());
            for f in frames {
                let at = f.as_u64().ok_or_else(invalid)? as f32 / FRAMES_PER_SECOND;
                if at <= release.last().copied().unwrap_or(0.0) || at > clip.end { return Err(invalid()); }
                release.push(at);
            }
            if release.is_empty() { return Err(invalid()); }
            Ok(ShotAction { id, priority, level, effect, release, clip, cooldown })
        };
        let primary = job["equipment"]["mainhand"].as_str()
            .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.archer_profession_lacks_initial_master").into()))?;
        Ok(Self {
            weapons: RangedWeapon::load(vfs, registry, resources)?,
            can_kite: super::BattleRules::can_kite(&abilities),
            arrows: ArrowRules::load(vfs, registry, resources)?,
            normal: action("archer_default_shot")?,
            fast: action("archer_speed_shot")?,
            double: action("archer_double_shot")?,
            bow: FlightSpec::read(&read(primary)?, primary)?,
        })
    }
}

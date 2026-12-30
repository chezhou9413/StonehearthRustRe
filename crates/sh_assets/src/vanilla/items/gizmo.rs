use crate::i18n as lang;
use crate::defs::{ResourceCatalog, ResourceId};
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::rig::{FRAMES_PER_SECOND, load_animation};
use crate::vanilla::constants::wait_hours;
use crate::vanilla::jobs::{FlightSpec, ProjectileKind};
use crate::vfs::ModVfs;
use serde_json::Value;

//陷阱状态保留来源物品，游戏时间和移动倍率由各自的状态定义决定。
#[derive(Debug, Clone, serde::Serialize)]
pub struct TrapEffect {
    pub hours: [f32; 2],
    pub speed: f32,
    pub taken: f32,
    pub avoid_refresh: bool,
    pub chance: f32,
    pub icon: String,
}

//装载时把机关引用的战斗状态编译成槽位，命中时只查目录。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GizmoStatus {
    status: String,
    #[serde(skip_deserializing)] pub slot: usize,
    pub chance: f32,
    #[serde(default)] pub avoid_refresh: bool,
}

//范围仅传播命中状态，主目标只扣一次血，副目标单独检查墙壁。
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusArea {
    pub radius: f32,
    pub target_limit: Option<usize>,
}

//齐射：一轮动作同时抛出多枚抛物线弹药，落点散布在目标点周围。
//仰角和重力写在武器数据里，箭矢像投石机一样先冲向高空再砸向目标地点。
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct VolleySpec {
    pub count: u32,
    pub spread: f32,
    pub angle_deg: f32,
    pub gravity: f32,
}

//机关持有自己的弹药外观和命中特效，出膛后仍按同一物品编号绘制。
#[derive(Debug, Clone, serde::Serialize)]
pub struct GizmoProjectile {
    pub flight: FlightSpec,
    pub entity: String,
    pub impact: Option<String>,
    //单发最多命中的敌人数，1 为命中即停，3 表示可穿过 3 个敌人。
    pub pierce_targets: u32,
}

impl GizmoProjectile {
    //动作指定的命中特效优先于武器默认值。预置弹药没有独立特效时复用现有模型。
    fn read(vfs: &ModVfs, registry: &ModRegistry, id: ResourceId, item: &str,
        stats: &Value, action: &Value) -> Result<Self> {
        let reference = |value: &Value| value.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.organ_ammunition_effects_strike_invalid", &[format_args!("{item}")])));
        let entity = stats.get("projectile_uri").map(reference).transpose()?
            .unwrap_or_else(|| ProjectileKind::Arrow.entity_uri().to_owned());
        let impact = action.get("hit_effect").or_else(|| stats.get("hit_effect")).map(reference).transpose()?;
        let kind = if let Some(kind) = ProjectileKind::builtin(&entity) && impact.is_none() {
            kind
        } else {
            let visual = registry.load_merged_json(vfs, &entity)?;
            if let Some(effect) = visual.pointer("/components/effect_list/default").and_then(Value::as_str) {
                registry.load_merged_json(vfs, effect)?;
            }
            if let Some(effect) = &impact { registry.load_merged_json(vfs, effect)?; }
            ProjectileKind::Gizmo(id)
        };
        let flight = FlightSpec::with_kind(stats, item, kind)?;
        let pierce_targets = flight.rules.pierce_targets;
        Ok(Self { flight, entity, impact, pierce_targets })
    }
}

//空炮座与装填后的炮台占用同一类名额。
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct SiegeSlot {
    pub is_turret: bool,
    pub disposable_limit: Option<usize>,
}

impl SiegeSlot {
    //空炮座没有武器组件，仍与装填后的炮台共用放置名额。
    pub(super) fn from_placement(data: &Value) -> Option<Self> {
        let is_turret = match data["stonehearth:item_placement_limit"]["tag"].as_str() {
            Some("turret") => true,
            Some("trap") => false,
            _ => return None,
        };
        Some(Self { is_turret, disposable_limit: None })
    }
}

impl super::ItemMeta {
    //安装和建造共用名额信息，空炮座尚未拥有攻击动作。
    pub fn siege_slot(&self) -> Option<SiegeSlot> {
        if self.turret_base { Some(SiegeSlot { is_turret: true, disposable_limit: None }) }
        else { self.siege_gizmo.as_ref().map(|g| g.slot) }
    }
}

//目录中每种机关只解析一次动作和状态。单个实例仅记录本次动作的目标与开始时间。
#[derive(Debug, Clone, serde::Serialize)]
pub struct SiegeGizmoSpec {
    pub max_uses: u32,
    pub max_health: f32,
    pub work_units: u32,
    pub slot: SiegeSlot,
    pub reload_base: Option<ResourceId>,
    pub projectile: Option<GizmoProjectile>,
    pub range: f32,
    pub trap_reach: f32,
    pub damage: f32,
    pub trigger: f32,
    pub duration: f32,
    pub cooldown: f32,
    pub trap: Option<TrapEffect>,
    pub hit_statuses: Vec<GizmoStatus>,
    pub status_area: Option<StatusArea>,
    pub rig: String,
    pub idle: String,
    pub effect: String,
    pub spent: Option<String>,
    pub rotating: Vec<String>,
    pub attachment: Option<String>,
    pub release_offset: Option<[f32; 3]>,
    pub volley: Option<VolleySpec>,
    pub ammo_per_round: u32,
}

impl SiegeGizmoSpec {
    //所有模组完成状态注册后再解析跨包引用。
    pub(crate) fn bind_statuses(resources: &mut ResourceCatalog) -> Result<()> {
        for item in &mut resources.items {
            let Some(spec) = &mut item.meta.siege_gizmo else { continue };
            for effect in &mut spec.hit_statuses {
                effect.slot = *resources.abilities.status_ids.get(&effect.status)
                    .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.quote_unknown_body_state", &[format_args!("{}", item.uri), format_args!("{}", effect.status)])))?;
            }
        }
        Ok(())
    }

    //装填只改变同一底座的武器。占地必须完全一致，以免原地换装使建筑或道路失效。
    pub(crate) fn bind_reloads(resources: &mut ResourceCatalog) -> Result<()> {
        for work in &resources.mod_work {
            let (Some(base), Some(loaded)) = (work.station, work.load_gizmo) else { continue };
            let chassis = resources.get(base);
            let weapon = resources.get(loaded);
            let invalid = || AssetError::Definition(lang::trf("assets.vanilla.cannot_initialise_evolution_s_mail", &[format_args!("{}", chassis.uri), format_args!("{}", weapon.uri)]));
            let a = chassis.meta.furniture.as_ref().ok_or_else(invalid)?;
            let b = weapon.meta.furniture.as_ref().ok_or_else(invalid)?;
            let spec = weapon.meta.siege_gizmo.as_ref().ok_or_else(invalid)?;
            if !spec.slot.is_turret || spec.slot.disposable_limit.is_some() || chassis.meta.siege_gizmo.is_some()
                || chassis.meta.storage.is_some() || weapon.meta.storage.is_some()
                || !a.placeable_on_ground || !b.placeable_on_ground || a.blocks_walk != b.blocks_walk
                || a.regions != b.regions || a.region_origin != b.region_origin || a.footprint != b.footprint
                || spec.reload_base.is_some_and(|other| other != base) {
                return Err(invalid());
            }
            let base_meta = &mut resources.items[usize::from(base.0)].meta;
            base_meta.turret_base = true;
            //绑定表里第一个装填目标当作空炮座预览用的默认炮台（普通弹药→枪塔）。
            if base_meta.turret_base_target.is_none() { base_meta.turret_base_target = Some(loaded); }
            resources.items[usize::from(loaded.0)].meta.siege_gizmo.as_mut().unwrap().reload_base = Some(base);
        }
        Ok(())
    }

    //沿用物品的放置标签，不按文件名猜测种类。
    pub(super) fn read(vfs: &ModVfs, registry: &ModRegistry, doc: &Value, alias: &str,
        id: ResourceId, scale: f32, furniture: Option<&super::FurnitureSpec>) -> Result<Option<Self>> {
        let components = &doc["components"];
        let data = &doc["entity_data"];
        let Some(siege) = components.get("stonehearth:siege_weapon") else { return Ok(None) };
        let Some(mut slot) = SiegeSlot::from_placement(data) else { return Ok(None) };
        let is_turret = slot.is_turret;
        let invalid = |key: &str| AssetError::Definition(lang::trf("assets.vanilla.definition_organ_missing_unrecognized", &[format_args!("{alias}"), format_args!("{key}")]));
        //一次性炮台与陷阱各自使用物品指定的固定名额，不计入职业提供的名额。
        slot.disposable_limit = match siege.get("disposable") {
            None | Some(Value::Bool(false)) => None,
            Some(Value::Bool(true)) => Some(data["stonehearth:item_placement_limit"]["default"].as_u64()
                .and_then(|v| usize::try_from(v).ok()).ok_or_else(|| invalid("item_placement_limit.default"))?),
            Some(_) => return Err(invalid("disposable")),
        };
        let units = |v: &Value, key: &str, initial: u32| -> Result<u32> {
            let Some(value) = v.get(key) else { return Ok(initial) };
            value.as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0).ok_or_else(|| invalid(key))
        };
        let number = |v: &Value, key: &str| v[key].as_f64().map(|x| x as f32)
            .filter(|x| x.is_finite() && *x >= 0.0).ok_or_else(|| invalid(key));
        let max_health = number(&components["stonehearth:attributes"]["max_health"], "value")?;
        let sight = number(&components["sensor_list"]["sensors"]["sight"], "radius")?;
        let item = components["stonehearth:equipment"]["items"][0].as_str().ok_or_else(|| invalid("equipment"))?;
        let gear = registry.load_merged_json(vfs, item)?;
        let info = &gear["entity_data"];
        let stats = &info["stonehearth:combat:weapon_data"];
        let list = if is_turret { "stonehearth:combat:ranged_attacks" } else { "stonehearth:combat:melee_attacks" };
        let action = &info[list][0];
        let name = action["effect"].as_str().ok_or_else(|| invalid(list))?;
        let rig = components["render_info"]["animation_table"].as_str()
            .ok_or_else(|| invalid("animation_table"))?.trim_start_matches('/').to_owned();
        let (folder, _) = rig.rsplit_once('/').ok_or_else(|| invalid("animation_table"))?;
        let idle = components["effect_list"]["default"].as_str().ok_or_else(|| invalid("effect_list"))?
            .trim_start_matches('/').to_owned();
        let effect = format!("{folder}/effects/{name}.json");
        let spent = (!is_turret).then(|| format!("{folder}/effects/used.json"));
        let tracks = registry.load_merged_json(vfs, &effect)?;
        let animation = tracks["tracks"]["animation"]["animation"].as_str().ok_or_else(|| invalid("animation"))?;
        let clip = load_animation(vfs, registry, name, &format!("{folder}/animations/{animation}"))?;
        let duration = clip.duration_sec();
        let trigger = number(action, "active_frame")? / FRAMES_PER_SECOND;
        if duration <= 0.0 || trigger > duration || max_health <= 0.0 { return Err(invalid("active_frame / max_health")); }
        let attachment = tracks["tracks"].as_object().and_then(|tracks| tracks.values()
            .find(|track| track["type"] == "attach_item_effect")).and_then(|track| track["bone"].as_str()).map(str::to_owned);
        //发射帧的局部挂点只采样一次。服务端和客户端使用相同的家具原点与缩放。
        let release_offset = if let Some(bone) = &attachment {
            let pose = clip.sample_bone_mode(bone, trigger, false).ok_or_else(|| invalid(bone))?;
            let origin = furniture.ok_or_else(|| invalid("model_origin"))?.model_origin;
            Some((pose.pos * scale - origin).to_array())
        } else { None };
        let rotating = components["stonehearth:bone_transform"]["bones"].as_array().into_iter()
            .flatten().filter_map(Value::as_str).map(str::to_owned).collect();
        let (range, trap_reach, projectile) = if is_turret {
            let shot = GizmoProjectile::read(vfs, registry, id, item, stats, action)?;
            (sight.min(number(stats, "range")?), 0.0, Some(shot))
        } else {
            //接触距离还要加上实际目标的半径，并受观察范围限制。
            let reach = data["stonehearth:entity_reach"].as_f64().unwrap_or(1.0) as f32;
            (sight, reach + number(stats, "reach")? + 2.0, None)
        };
        let slow = action["inflictable_debuffs"].get("slow")
            .or_else(|| info["stonehearth:buffs"]["inflictable_debuffs"].get("slow"));
        let trap = if let Some(slow) = slow {
            let uri = slow["uri"].as_str().ok_or_else(|| invalid("slow.uri"))?;
            let status = registry.load_merged_json(vfs, uri)?;
            let hours = status["duration"].as_str().and_then(wait_hours).ok_or_else(|| invalid("duration"))?;
            let icon = registry.resolve_uri(status["icon"].as_str().ok_or_else(|| invalid("icon"))?, "")?;
            let modifiers = &status["modifiers"];
            let speed = if modifiers["speed"]["max"].as_f64() == Some(0.0) { 0.0 }
                else { number(&modifiers["speed"], "multiply")? };
            let taken = modifiers.get("multiplicative_dmg_received_modifier")
                .map(|v| number(v, "add")).transpose()?.unwrap_or(0.0);
            let avoid_refresh = siege["target_exclusion_buffs"][uri] == true;
            let chance = number(slow, "chance")?;
            if chance > 1.0 { return Err(invalid("slow.chance")); }
            Some(TrapEffect { hours, speed, taken, avoid_refresh, chance, icon })
        } else { None };
        let hit_statuses: Vec<GizmoStatus> = siege.get("hit_statuses")
            .map(|v| serde_json::from_value(v.clone())).transpose().map_err(|_| invalid("hit_statuses"))?.unwrap_or_default();
        if hit_statuses.iter().any(|s| !(0.0..=1.0).contains(&s.chance)) {
            return Err(invalid("hit_statuses.chance"));
        }
        let status_area: Option<StatusArea> = siege.get("status_area")
            .map(|v| serde_json::from_value(v.clone())).transpose().map_err(|_| invalid("status_area"))?;
        if status_area.is_some_and(|a| !a.radius.is_finite() || a.radius <= 0.0 || a.target_limit == Some(0)
            || trap.is_none() && hit_statuses.is_empty()) { return Err(invalid("status_area")); }
        //齐射只对炮台生效：一轮动作抛出多枚抛物线弹药，落点散布在目标点周围。
        let volley = if is_turret {
            stats.get("volley").map(|v| -> Result<VolleySpec> {
                let count = v["count"].as_u64().filter(|n| (1..=64).contains(n))
                    .ok_or_else(|| invalid("volley.count"))? as u32;
                let spread = number(v, "spread")?;
                let angle_deg = number(v, "angle_deg")?;
                let gravity = number(v, "gravity")?;
                if !(5.0..=85.0).contains(&angle_deg) || gravity <= 0.0 || spread < 0.0 {
                    return Err(invalid("volley.angle_deg"));
                }
                Ok(VolleySpec { count, spread, angle_deg, gravity })
            }).transpose()?
        } else { None };
        Ok(Some(Self {
            max_uses: units(siege, "max_uses", 10)?, max_health,
            ammo_per_round: if stats.get("ammo_per_round").is_some() || volley.is_some() ||
                projectile.as_ref().is_some_and(|p| p.pierce_targets > 1) { units(stats, "ammo_per_round", 1)? } else { 0 },
            work_units: units(&data["stonehearth:siege_object"], "repair_work_units", 1)?,
            slot, reload_base: None, projectile, range, trap_reach,
            damage: number(stats, if is_turret { "base_ranged_damage" } else { "base_damage" })?,
            trigger, duration, cooldown: number(action, "cooldown")? / 1000.0,
            trap, hit_statuses, status_area, rig, idle, effect, spent, rotating, attachment, release_offset, volley,
        }))
    }
}

impl ResourceCatalog {
    //面板展示用的机关数值：炮台/陷阱直接取自身定义，空炮座借用默认装填炮台的数值。
    pub fn siege_spec(&self, id: ResourceId) -> Option<&SiegeGizmoSpec> {
        let meta = &self.get(id).meta;
        if let Some(spec) = meta.siege_gizmo.as_deref() { return Some(spec); }
        if meta.turret_base {
            let target = meta.turret_base_target?;
            return self.get(target).meta.siege_gizmo.as_deref();
        }
        None
    }
}

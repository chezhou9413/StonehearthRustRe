mod components;
mod battle;
mod items;
mod catalog;
mod actors;
mod routes;

use std::{borrow::Cow, cell::OnceCell};
use sh_assets::{defs::{ResourceDef, CropDef}, native::Point, vanilla::weather::exposure::Kind};
use sh_mod_api::{SKILL_STATUS, SKILL_WAIT, STATUS_STACKS, STATUS_WAIT, AUTO_STATUS, AUTO_PRIORITY, AUTO_WAIT, COMP_HAS, COMP_GET, SELECT, SELECT_NTH, FIELD, CAN_WORK, WORK_STATUS, WORK_READY};
use sh_sim::{Citizen, CitizenTask, GameWorld, JobId, crafting::ResolvedRecipe};

//一次调用只借用当前世界，选中对象不穿过 DLL 边界，也不跨帧保留。
#[derive(Clone, Copy)]
enum Selected<'a> {
    Entry(catalog::Entry<'a>),
    Result(&'a str),
    Actor(actors::Actor<'a>),
    Trader(&'a sh_sim::ecology::TraderVisit),
    Quest(&'a sh_sim::quests::ActiveQuest),
    Citizen(&'a Citizen),
    Party(usize),
    Hostile(&'a sh_sim::HostileUnit),
    Skill(&'a sh_assets::abilities::Skill),
    Status(&'a sh_assets::abilities::Status),
    Building(&'a sh_sim::ConstructionSite),
    Object(sh_sim::mod_components::Object),
    Item(&'a ResourceDef),
    Preview(&'a ResourceDef, sh_sim::storage::ItemQuality),
    Crop(&'a CropDef),
    Farm(&'a sh_sim::FarmZone),
    Pasture(&'a sh_sim::PastureZone),
    Species(sh_sim::LivestockKind),
    Job(JobId),
    Work(usize, &'a sh_assets::native::Binding),
    Station(&'a sh_sim::PlacedFurniture),
    Recipe(&'a ResolvedRecipe),
}

//按需缓存当前回调枚举的实体和待提交的组件值。
pub struct Inspector<'a> {
    world: &'a GameWorld,
    owner: u8,
    ns: &'a str,
    selection: Option<Selected<'a>>,
    route: Vec<glam::IVec3>,
    monster_stats: OnceCell<sh_sim::dev_ops::DevMonsterConfig>,
    actors: [OnceCell<Vec<actors::Actor<'a>>>; 4],
    citizens: OnceCell<Vec<&'a Citizen>>,
    hostiles: OnceCell<Vec<&'a sh_sim::HostileUnit>>,
    buildings: OnceCell<Vec<&'a sh_sim::ConstructionSite>>,
    furniture: OnceCell<Vec<&'a sh_sim::PlacedFurniture>>,
    objects: OnceCell<Vec<sh_sim::mod_components::Object>>,
    pub(super) edits: sh_sim::mod_components::Edits,
    stock: OnceCell<Vec<u32>>,
    one_item: std::cell::Cell<Option<(sh_sim::ResourceId, u32)>>,
    stations: Option<(usize, Vec<&'a sh_sim::PlacedFurniture>)>,
    recipes: Option<(JobId, Vec<&'a ResolvedRecipe>)>,
}

impl<'a> Inspector<'a> {
    //只在作者真正枚举目录时建立索引。
    pub fn new(world: &'a GameWorld, owner: u8, ns: &'a str) -> Self {
        Self { world, owner, ns, selection: None, route: Vec::new(), actors: Default::default(), monster_stats: OnceCell::new(), citizens: OnceCell::new(), hostiles: OnceCell::new(),
            buildings: OnceCell::new(), furniture: OnceCell::new(), objects: OnceCell::new(),
            edits: Default::default(), stock: OnceCell::new(), one_item: Default::default(), stations: None, recipes: None }
    }

    //操作失败时清空选择，避免后续命令误用上一个居民。
    pub fn request(&mut self, op: u32, a: &str, b: &str, n: i64) -> Option<i64> {
        match op {
            sh_mod_api::ROUTE_FIND => self.find_route(a, b, n),
            sh_mod_api::ROUTE_POINT => {
                let p = self.route.get(usize::try_from(n).ok()?)?;
                Some(i64::from(match a { "x" => p.x, "y" => p.y, "z" => p.z, _ => return None }))
            }
            sh_mod_api::CELL_INFO => self.cell_info(routes::cell(a)?, b, n),
            sh_mod_api::WATER_VOLUME | sh_mod_api::FIXTURE_CAN_PLACE => {
                let p = routes::cell(a)?;
                if op == sh_mod_api::FIXTURE_CAN_PLACE {
                    let kind = self.world.resources.find(b)?;
                    if !matches!(n, 0 | 90 | 180 | 270) { return None; }
                    return Some(self.world.installation_cell_allowed(kind, p, (n as f32).to_radians(), None, None).into());
                }
                if !(0..=8).contains(&n) || !self.world.terrain.in_bounds(p.x, p.y, p.z) { return None; }
                let radius = n as i32;
                let mut volume = 0;
                for z in p.z-radius..=p.z+radius {
                    for x in p.x-radius..=p.x+radius {
                        volume += i64::from(sh_sim::hydrology::stored_mass(self.world, glam::IVec3::new(x, p.y, z)));
                    }
                }
                Some(volume)
            }
            SELECT | SELECT_NTH => {
                self.monster_stats.take();
                self.selection = self.select(op == SELECT_NTH, a, b, n);
                Some(i64::from(self.selection.is_some()))
            }
            SKILL_STATUS | SKILL_WAIT | STATUS_STACKS | STATUS_WAIT => self.battle_field(op, a, n),
            COMP_HAS | COMP_GET => self.read_component(op, a, b),
            FIELD => self.field(a, b, n),
            AUTO_STATUS | AUTO_PRIORITY | AUTO_WAIT => {
                let slot = self.world.resources.native.work_slot(self.ns, a)?;
                let c = self.world.citizens.by_id(u32::try_from(n).ok()?).filter(|c| c.owner == self.owner)?;
                Some(match op {
                    AUTO_PRIORITY => self.world.mod_auto_priority(c, slot),
                    AUTO_WAIT => self.world.mod_auto_wait(c.id, slot) as i64,
                    _ => self.world.mod_auto_status(c, slot).map_or_else(|e| e as i64, |_| WORK_READY),
                })
            }
            CAN_WORK | WORK_STATUS => {
                let slot = self.world.resources.native.work_slot(self.ns, a)?;
                let target = if b.is_empty() { None } else { Some(b.parse().ok()?) };
                let plan = self.world.plan_mod_work(self.owner, n.try_into().ok()?, slot, &[], target);
                if op == CAN_WORK { Some(i64::from(plan.is_ok())) }
                else { Some(plan.map_or_else(|issue| issue as i64, |_| WORK_READY)) }
            }
            _ => None,
        }
    }

    //稳定标识用于保存，序号只供本次查询遍历。
    fn select(&mut self, nth: bool, kind: &str, key: &str, n: i64) -> Option<Selected<'a>> {
        let w = self.world;
        let r = &w.resources;
        let index = || usize::try_from(n).ok();
        let id = || u32::try_from(n).ok();
        Some(match (kind, nth) {
            ("action_result", false) => Selected::Result(w.mod_state.text
                .get(&format!("@operation:{}:{}", self.owner, self.ns))?),
            ("monster" | "creature" | "fish" | "plant" | "camp_prop" | "landmark", _) =>
                Selected::Entry(self.catalog(kind, key, nth, n)?),
            ("wildlife" | "livestock" | "pet" | "visitor", _) => Selected::Actor(self.actor(kind, nth, n)?),
            ("trader", true) => Selected::Trader(w.traders.iter().filter(|t| t.owner == self.owner).nth(index()?)?),
            ("trader", false) => Selected::Trader(w.traders.iter().find(|t| t.owner == self.owner
                && if key.is_empty() { i64::from(t.id) == n } else { t.merchant.as_deref() == Some(key) })?),
            ("quest", true) => Selected::Quest(w.campaigns.active_quests.iter()
                .filter(|q| q.owner == self.owner).nth(index()?)?),
            ("quest", false) => Selected::Quest(w.campaigns.active_quests.iter().find(|q| q.owner == self.owner
                && if key.is_empty() { i64::from(q.id) == n } else { q.tag == key })?),
            ("party", _) if index()? < sh_sim::PARTY_COUNT => Selected::Party(index()?),
            ("citizen", true) => Selected::Citizen(self.citizens.get_or_init(||
                w.citizens.iter().filter(|c| c.owner == self.owner).collect()).get(index()?)?),
            ("citizen", false) => Selected::Citizen(w.citizens.by_id(id()?).filter(|c| c.owner == self.owner)?),
            ("hostile", true) => Selected::Hostile(*self.hostiles().get(index()?)?),
            ("hostile", false) => Selected::Hostile(w.hostiles.by_id(id()?).filter(|m| w.mod_enemy_visible(self.owner, m))?),
            ("skill", _) => Selected::Skill(r.abilities.skills.get(if nth { index()? } else { self.skill_slot(key)? })?),
            ("status", _) => Selected::Status(r.abilities.statuses.get(if nth { index()? } else { self.status_slot(key, false)? })?),
            ("building", true) => Selected::Building(self.buildings.get_or_init(||
                w.buildings.iter().filter(|b| b.owner == self.owner).collect()).get(index()?)?),
            ("building", false) => Selected::Building(w.building(id()?).filter(|b| b.owner == self.owner)?),
            ("furniture", true) => Selected::Station(self.furniture.get_or_init(||
                w.furniture.iter().filter(|f| f.owner == self.owner && f.built).collect()).get(index()?)?),
            ("furniture", false) => Selected::Station(w.furniture.iter().find(|f| f.owner == self.owner && f.built && i64::from(f.id) == n)?),
            ("object", true) => Selected::Object(*self.objects().get(index()?)?),
            ("object", false) => {
                let id = n.try_into().ok()?;
                Selected::Object(if let Some(objects) = self.objects.get() {
                    objects[objects.binary_search_by_key(&id, |o| o.id).ok()?]
                } else { w.mod_object(self.owner, id)? })
            }
            ("item_preview", false) if (1..=4).contains(&n) =>
                Selected::Preview(r.get(r.find(key)?), sh_sim::storage::ItemQuality::from_u8(n as u8)),
            ("item", true) => Selected::Item(r.items.get(index()?)?),
            ("item", false) => Selected::Item(r.get(r.find(key)?)),
            ("crop", true) => Selected::Crop(w.crops.items.get(index()?)?),
            ("farm", true) => Selected::Farm(w.farm_zones.iter().filter(|f| f.owner == self.owner).nth(index()?)?),
            ("pasture", true) => Selected::Pasture(w.pasture_zones.iter().filter(|p| p.owner == self.owner).nth(index()?)?),
            ("pasture", false) => Selected::Pasture(w.pasture_zones.iter().find(|p| p.owner == self.owner && i64::from(p.id) == n)?),
            ("species", true) if index()? < w.resources.habitats.species.len() =>
                Selected::Species(sh_sim::LivestockKind::from_u8(n as u8)),
            ("species", false) => Selected::Species(sh_sim::LivestockKind::from_u8(
                r.habitats.species.iter().position(|s| s == key)? as u8)),
            ("farm", false) => Selected::Farm(w.farm_zones.iter().find(|f| f.owner == self.owner && i64::from(f.id) == n)?),
            ("crop", false) => Selected::Crop(w.crops.items.iter().find(|c| c.uri == key || c.key == key)?),
            ("station", nth) => {
                let slot = r.native.work_slot(self.ns, key)?;
                let station = if nth {
                    if self.stations.as_ref().is_none_or(|(s, _)| *s != slot) {
                        let mut rows: Vec<_> = w.mod_stations(self.owner, slot).collect();
                        rows.sort_unstable_by_key(|f| f.id);
                        self.stations = Some((slot, rows));
                    }
                    *self.stations.as_ref()?.1.get(index()?)?
                } else {
                    w.mod_stations(self.owner, slot).find(|f| i64::from(f.id) == n)?
                };
                Selected::Station(station)
            }
            ("work", _) => {
                let slot = if nth { index()? } else { r.native.work_slot(self.ns, key)? };
                Selected::Work(slot, &r.native.hooks(Point::Work).get(slot)?.def)
            }
            ("job", true) => Selected::Job(JobId::from_index(r, index()?)?),
            ("job", false) => Selected::Job(JobId::by_alias(r, key)?),
            ("recipe", false) => Selected::Recipe(w.workshop_recipe(self.owner, JobId::from_index(r, index()?)?, key)?),
            ("recipe", true) => {
                let job = JobId::by_alias(r, key)?;
                if self.recipes.as_ref().is_none_or(|(j, _)| *j != job) {
                    self.recipes = Some((job, w.workshop_recipes(self.owner, job).collect()));
                }
                Selected::Recipe(self.recipes.as_ref()?.1.get(index()?)?)
            }
            _ => return None,
        })
    }

    //单项只查一种实物，批量读取时一次汇总，避免每件物品都重扫货位。
    pub fn stock(&self, id: sh_sim::ResourceId) -> u32 {
        if let Some((old, value)) = self.one_item.get() {
            if old == id { return value; }
            return self.stock.get_or_init(|| self.world.physical_stock(self.owner))[id.0 as usize];
        }
        let value = self.world.physical_units(self.owner, id);
        self.one_item.set(Some((id, value)));
        value
    }

    //结算时从可用物资中扣除本回调的预支。
    pub(super) fn item(&self) -> Option<sh_sim::ResourceId> {
        if let Some(Selected::Item(d)) = self.selection { Some(d.id) } else { None }
    }

    //家具选择已经限制为本城已安装的实例。
    pub(super) fn machine_id(&self) -> Option<u32> {
        if let Some(Selected::Station(f)) = self.selection && f.mechanical.is_some() { Some(f.id) } else { None }
    }

    //切换配方前校验设备与选项，调用方无法引用其他设备的配方。
    pub(super) fn machine_recipe(&self, index: u16) -> Option<u32> {
        let Selected::Station(f) = self.selection? else { return None };
        self.world.resources.mechanical.get(&f.mechanical.as_ref()?.kind)?.processes.get(usize::from(index))?;
        Some(f.id)
    }

    //写操作只能使用归属已验证的居民。
    pub(super) fn citizen(&self) -> Option<&'a Citizen> {
        if let Some(Selected::Citizen(c)) = self.selection { Some(c) } else { None }
    }

    //整数走服务返回值，不序列化世界对象。
    fn field(&self, key: &str, arg: &str, n: i64) -> Option<i64> {
        let w = self.world;
        let r = &w.resources;
        Some(match self.selection? {
            Selected::Result(_) => match key {
                "id" | "count" | "ok" | "tick" => *w.mod_counters.get(&format!("@operation:{}:{}:{key}", self.owner, self.ns))?,
                _ => return None,
            },
            Selected::Entry(e) => return self.catalog_field(e, key, n),
            Selected::Actor(e) => return self.actor_field(e, key),
            Selected::Trader(t) => match key {
                "id" => t.id.into(), "stall" => t.stall.unwrap_or(0).into(), "gold" => t.shopkeeper_gold.into(),
                "open" => t.opened.into(), "minutes" => (t.remaining_hours * 60.0).ceil() as i64,
                "offers" => t.items.len() as i64,
                "offer_item" | "offer_stock" | "offer_price" | "offer_quality" => {
                    let offer = t.items.get(usize::try_from(n).ok()?)?;
                    match key {
                        "offer_item" => r.find(&offer.key)?.0.into(),
                        "offer_stock" => offer.stock.into(),
                        "offer_quality" => offer.quality as i64,
                        _ => offer.buy_price(r).into(),
                    }
                }
                _ => return None,
            },
            Selected::Quest(q) => match key {
                "id" => q.id.into(), "can_abandon" => q.can_abandon.into(), "gold" => q.reward.gold.into(),
                "ready" => w.quest_progress(self.owner, q).1.into(),
                "requirements" | "current" | "target" | "met" => {
                    let (rows, _) = w.quest_progress(self.owner, q);
                    if key == "requirements" { return Some(rows.len() as i64); }
                    let row = rows.get(usize::try_from(n).ok()?)?;
                    match key { "current" => row.current.into(), "target" => row.target.into(), _ => row.met.into() }
                }
                "minutes" => match &q.objective {
                    sh_sim::quests::QuestObjective::Deliver { deadline_hours: Some(end), elapsed_hours, .. } =>
                        ((end - elapsed_hours).max(0.0) * 60.0).ceil() as i64,
                    _ => -1,
                },
                _ => return None,
            },
            Selected::Party(party) => match key {
                "index" => party as i64,
                "leader" => w.town(self.owner).parties[party].patrol_leader.unwrap_or(0).into(),
                "patrol_points" => w.patrol_point_count(self.owner, party) as i64,
                "patrol_x" | "patrol_y" | "patrol_z" | "patrol_flag" => {
                    let (p, flag) = w.patrol_point(self.owner, party, n.try_into().ok()?)?;
                    match key {
                        "patrol_x" => p.x.into(), "patrol_y" => p.y.into(), "patrol_z" => p.z.into(),
                        _ => flag.unwrap_or(0).into(),
                    }
                }
                _ => return None,
            },
            Selected::Citizen(c) => match key {
                "party" => c.party.map_or(-1, i64::from),
                "gear_priority" => w.gear_priority(c, r.find(arg)?).into(),
                "equipment_role" => c.gear.preference.into(),
                "equipment_role_count" => w.job_definition(c.owner, c.job).map_or(0, |job| job.equipment_roles.len() as i64),
                "gear_value" => w.gear_score(c, r.find(arg)?)?.round() as i64,
                "gear_upgrade" => w.can_upgrade_gear(c, r.find(arg)?).into(),
                "cold_resist" => w.climate_protection(c).0.into(),
                "heat_resist" => w.climate_protection(c).1.into(),
                "exposure" => c.exposure_rank().into(),
                "exposure_stacks" => c.exposure_stacks().into(),
                "cold_wound" => c.cold_wound_stacks().into(),
                "heatstroke" => (c.exposure_kind() == Some(Kind::Heatstroke)).into(),
                "water_exposure" => (c.exposure_kind() == Some(Kind::Water)).into(),
                "soaked" => c.weather_effects().any(|m| m.kind == Kind::Soaked).into(),
                "hail" => c.weather_effects().any(|m| m.kind == Kind::Hail).into(),
                "whiteout" => c.weather_effects().any(|m| m.kind == Kind::Whiteout).into(),
                "heatstroke_resist" => w.heatstroke_protected(c).into(),
                "need_level" | "need_max" | "need_threshold" | "need_critical" => {
                    if c.race == sh_sim::CitizenRace::Construct { return None; }
                    let (slot, def) = r.needs.iter().enumerate().find(|(_, d)| d.id == arg)?;
                    match key {
                        "need_level" => w.mod_need_level(c.id, slot).into(),
                        "need_max" => def.maximum.into(),
                        "need_threshold" => def.threshold.into(),
                        _ => def.critical.into(),
                    }
                }
                "id" => c.id.into(), "owner" => c.owner.into(), "job" => c.job.index() as i64,
                "level" => c.job_level.into(), "xp" => c.job_xp.floor() as i64,
                "can_leave" => (w.can_leave_town(self.owner, c)
                    && w.players.iter().any(|p| p.player_id == self.owner && p.is_camp_placed)).into(),
                "fish_trap_count" => w.fish_trap_slots(c.owner).0 as i64,
                "fish_trap_limit" => w.fish_trap_slots(c.owner).1 as i64,
                "xp_next" => c.xp_to_next_level(r).into(), "can_level" => w.job_can_level(c).into(),
                "highest_level" => c.highest_level_for(JobId::by_alias(r, arg)?).into(),
                "mind" => c.mind.into(), "body" => c.body.into(), "spirit" => c.spirit.into(),
                "effective_mind" => c.condition_mind(r).into(),
                "effective_body" => c.condition_body(r).into(),
                "effective_spirit" => c.condition_spirit(r).into(),
                "move_speed_x10" => (10.0 * c.effective_move_speed(w)).round() as i64,
                "diligence" => c.diligence(w).round() as i64,
                "diligence_bonus" => w.mod_state.resident_effects(r, c).diligence.round() as i64,
                "hp" => c.hp.round() as i64, "max_hp" => c.max_hp.round() as i64, "energy" => c.food_energy.round() as i64,
                "sleepiness" => c.sleepiness.round() as i64, "happiness" => c.happiness.round() as i64,
                "incapacitated" => c.is_incapacitated().into(),
                "x" => c.pos.x.floor() as i64, "y" => c.pos.y.floor() as i64, "z" => c.pos.z.floor() as i64,
                "yaw_deg" => c.yaw.to_degrees().round() as i64,
                "work_station" => match c.task {
                    CitizenTask::ModWork { activity, .. } => activity.station.unwrap_or(0).into(), _ => 0,
                },
                "attack_power" => w.attack_power(c).round() as i64,
                "defense" => w.defense(c).round() as i64,
                "attack_range" => w.attack_range(c).round() as i64,
                "attack_range_x10" => (w.attack_range(c) * 10.0).round() as i64,
                "attack_speed_pct" => (100.0 * w.attack_speed(c)).round() as i64,
                "attack_cooldown_ms" => (1000.0 * c.attack_cd.max(0.0)).round() as i64,
                "work_bonus_pct" => (100.0 * c.preference_work_bonus(r)).round() as i64,
                "affinity_combat_pct" => (100.0 * c.preference_combat_multiplier(r)).round() as i64,
                "affinities" => c.preferences.active_affinity().count() as i64,
                "affinity_item" | "affinity_kind" | "affinity_minutes" => {
                    let (id, kind, hours) = c.preferences.active_affinity().nth(n.try_into().ok()?)?;
                    match key {
                        "affinity_item" => id.0.into(),
                        "affinity_kind" => kind as i64,
                        _ => (hours * 60.0).ceil() as i64,
                    }
                }
                "gear_object" => c.gear.slots.get(usize::try_from(n).ok()?)?.as_ref()?.component_id?.get().into(),
                "armor_pierce_pct" => (100.0 * w.armor_pierce(c)).round() as i64,
                "volley" => w.ranged_weapon(c).map_or(1, |v| v.release.len() as i64),
                "focus" => w.mod_state.battle.focus(c.id, w.tick_count).unwrap_or(0).into(),
                "enemy" => c.fighting_monster().unwrap_or(0).into(),
                "work_automatic" => matches!(c.task, CitizenTask::ModWork { activity, .. } if activity.automatic).into(),
                "work_delivered" => match c.task { CitizenTask::ModWork { activity, .. } => activity.delivered.into(), _ => 0 },
                "work_required" => match c.task { CitizenTask::ModWork { slot, .. } => r.mod_work[slot].units.into(), _ => 0 },
                "work_remaining" => match c.task { CitizenTask::ModWork { remaining, .. } => remaining.into(), _ => 0 },
                "work_step_index" => match c.task {
                    CitizenTask::ModWork { activity, .. } => activity.step_index as i64, _ => return None,
                },
                "work_ticks" => match c.task {
                    CitizenTask::ModWork { slot, activity, .. } => activity.ticks(r.native.hooks(Point::Work).get(slot)?.def.work.as_ref()?).into(),
                    _ => 0,
                },
                _ => return None,
            },
            Selected::Hostile(m) => match key {
                "boss" => m.kind.is_boss().into(),
                "scale_milli" => (w.hostile_scale(m) * 1000.0).round() as i64,
                "yaw_deg" => m.yaw.to_degrees().round() as i64,
                "moving" => m.moving.into(),
                "exposure" => m.climate_modifiers().map_or(0, |e| e.rank.into()),
                "soaked" => m.climate_modifiers().is_some_and(|e| e.kind == Kind::Soaked).into(),
                "attack" => w.hostile_power(m).round() as i64,
                "attack_speed_pct" => (100.0 * m.dev_custom.attack_speed.unwrap_or(1.0)).round() as i64,
                "cooldown_ms" => (1000.0 * m.attack_cd / m.dev_custom.attack_speed.unwrap_or(1.0)).ceil() as i64,
                "raiding" => m.raiding.into(), "fleeing" => m.panic.is_some().into(),
                "id" => m.id.into(), "hp" => m.hp.ceil() as i64, "max_hp" => m.max_hp.ceil() as i64,
                "armor" => m.armor.round() as i64, "x" => m.pos[0].floor() as i64,
                "y" => m.pos[1].floor() as i64, "z" => m.pos[2].floor() as i64, _ => return None,
            },
            Selected::Skill(d) => match key {
                "cooldown_ticks" => d.cooldown_ticks.get().into(), "recovery_ticks" => d.recovery_ticks.get().into(),
                "min_level" => d.min_level.into(), "range" => d.range.round() as i64, "radius" => d.radius.round() as i64,
                "damage" => d.damage.round() as i64, "heal" => d.heal.round() as i64, "automatic" => d.ai.is_some().into(),
                _ => return None,
            },
            Selected::Status(d) => match key {
                "ticks" => d.ticks.get().into(), "max_stacks" => d.max_stacks.map_or(1, |n| n.get()).into(),
                "dealt_pct" => d.dealt_pct.into(), "taken_pct" => d.taken_pct.into(), "silence" => d.silence.into(),
                _ => return None,
            },
            Selected::Building(b) => match key {
                "id" => b.id.into(), "owner" => b.owner.into(),
                "x" => b.origin.x.into(), "y" => b.origin.y.into(), "z" => b.origin.z.into(),
                "complete" => (b.phase == sh_sim::ConstructionPhase::Completed).into(),
                "voxels" => b.voxels.len() as i64, "placed" => b.placed_voxel_count() as i64,
                "fixtures" => b.fixtures.len() as i64, "installed" => b.placed_fixture_count() as i64,
                _ => return None,
            },
            Selected::Object(o) => match key {
                "id" => o.id.into(), "owner" => self.owner.into(), "holder" => o.holder.into(),
                "quality" => (o.quality as u8).into(), "index" => o.kind.0.into(),
                "x" => o.cell.x.into(), "y" => o.cell.y.into(), "z" => o.cell.z.into(),
                _ => return self.item_field(key, n),
            },
            Selected::Item(d) | Selected::Preview(d, _) => match key {
                "index" => d.id.0.into(), "worth" => d.meta.net_worth_gold.into(),
                "stock" => self.stock(d.id).into(),
                _ => return self.item_field(key, n),
            },
            Selected::Crop(d) => match key {
                "index" => d.id.0.into(), "min_level" => d.level_requirement.into(),
                "stages" => d.stage_qb_paths.len() as i64,
                "mature_variants" => 1 + d.mature_models.len() as i64,
                "pollinatable" => d.pollinatable.into(),
                "giant_level" => d.giant.as_ref()?.level.into(),
                "giant_chance_ppm" => (d.giant.as_ref()?.chance * 1_000_000.0).round() as i64,
                _ => return None,
            },
            Selected::Species(k) => match key {
                "index" => k.index() as i64, "pasture" => k.habitat(w).pasture.into(),
                "spawn" => k.habitat(w).spawn.into(), "breeding" => k.habitat(w).breeding.into(),
                "yield" => k.habitat(w).production.into(),
                "renewal_hours" => k.habitat(w).renewable?.1.into(),
                "renewal_min_minutes" => (k.renewal_hours(w)?[0] * 60.0).round() as i64,
                "renewal_max_minutes" => (k.renewal_hours(w)?[1] * 60.0).round() as i64,
                "collect_node" => k.pasture_definition(r).products.as_ref().is_some_and(|p| p.collect_node).into(),
                "minimum" => k.pasture_definition(r).min_population.into(),
                "maximum" => k.pasture_definition(r).max_population?.into(),
                "min_level" => k.pasture_definition(r).level_requirement.into(),
                "can_introduce" => k.can_introduce(w, self.owner).into(),
                _ => return None,
            },
            Selected::Pasture(p) => match key {
                "id" => p.id.into(), "owner" => p.owner.into(),
                "x" => p.center.x.into(), "y" => p.center.y.into(), "z" => p.center.z.into(),
                "max" => p.max_animals.into(), "feed" => p.feed_portions().into(),
                "count" | "hungry" | "young" | "cared_for" | "improved_care" => w.livestock.iter().filter(|a| a.pasture_id == p.id && match key {
                    "hungry" => a.hungry(r),
                    "young" => a.growth_left > 0.0,
                    "cared_for" => a.care_hours > 0.0,
                    "improved_care" => a.improved_care,
                    _ => true,
                }).count() as i64,
                _ => return None,
            },
            Selected::Farm(f) => match key {
                "id" => f.id.into(), "owner" => f.owner.into(),
                "harvest_enabled" => (!f.harvest_disabled).into(),
                "fertilized" => w.farm_plots.iter().filter(|p| p.zone_id == f.id && p.fertilizer.is_some()).count() as i64,
                "can_toggle_harvest" => f.can_toggle_harvest(w).into(),
                "x" => f.origin_xz.x.into(), "y" => f.y.into(), "z" => f.origin_xz.y.into(),
                "width" => f.size_xz.x.into(), "depth" => f.size_xz.y.into(),
                "flooded" => f.water.flooded.into(),
                "water" => (*f.water.volume.get(usize::try_from(n).ok()?)?).into(),
                "modifier" => f.water.modifiers.get(self.ns).copied().unwrap_or(1000).into(),
                "growth" => (f.water.factor(&r.water, f.crop) * 1000.0).round() as i64,
                _ => return None,
            },
            Selected::Station(f) => match key {
                "planter" => w.crops.planters.as_ref().is_some_and(|d| d.pots.contains_key(&f.uri)).into(),
                "planter_selected" => {
                    let defs = w.crops.planters.as_ref()?;
                    f.planter.as_ref()?.selected.is_some_and(|i| defs.crops[i].key == arg).into()
                }
                "planter_stage" => f.planter.as_ref()?.plant.as_ref().map_or(0, |p| p.stage as i64 + 1),
                "planter_quality" => (f.planter.as_ref()?.plant.as_ref()?.quality * 1000.0).round() as i64,
                "planter_stored" => f.planter.as_ref()?.stored.len() as i64,
                "pollination_score" => f.pollination?.score.into(),
                "pollination_targets" => f.pollination?.available?.into(),
                "pollination_range" => w.crops.pollinators.get(&f.uri)?.range.into(),
                "pollination_active" => (w.crops.pollinators.get(&f.uri)?.active[w.season as usize]
                    && !w.terrain.is_sheltered(f.cell.x, f.cell.y + 3, f.cell.z)).into(),
                "water_mode" => f.water_device.mode.into(),
                "pipe_length" => f.water_device.length.into(),
                "pipe_direction" => f.water_device.direction.into(),
                "water_stored" => f.water_device.stored.into(),
                "pipe_limit" => r.water.pipes.get(&r.find(&f.uri)?)?.max_length.into(),
                "water_capacity" => r.water.pipes.get(&r.find(&f.uri)?)?.capacity.into(),
                "water_moved" => f.water_device.moved.into(),
                "water_device" => match r.water.devices.get(&r.find(&f.uri)?).map(|d| d.1) {
                    None => 0, Some(sh_assets::water::Device::Pump { .. }) => 1,
                    Some(sh_assets::water::Device::Gate { .. }) => 2,
                },
                "mechanical" => f.mechanical.is_some().into(),
                "network_stock" | "network_room" | "shared_stock" => {
                    let kind = r.find(arg)?;
                    if key == "network_room" { w.network_room(f, kind).try_into().ok()? }
                    else { w.network_units(f, kind, key == "shared_stock").try_into().ok()? }
                }
                "machine_recipes" => r.mechanical.get(&f.mechanical.as_ref()?.kind)?.processes.len() as i64,
                "machine_recipe_product" | "machine_recipe_yield" | "machine_recipe_ticks" | "machine_recipe_power" => {
                    let p = r.mechanical.get(&f.mechanical.as_ref()?.kind)?.processes.get(usize::try_from(n).ok()?)?;
                    match key {
                        "machine_recipe_product" => (p.product.0).0.into(),
                        "machine_recipe_yield" => p.product.1.into(),
                        "machine_recipe_ticks" => p.ticks.into(),
                        _ => p.power.into(),
                    }
                }
                "machine_recipe" | "machine_ticks" | "machine_power" | "machine_min_power" | "machine_maintain"
                | "machine_product" | "machine_yield" | "machine_inputs" | "machine_input" | "machine_input_amount" => {
                    let d = f.mechanical.as_ref()?;
                    let p = r.mechanical.get(&d.kind)?.processes.get(usize::from(d.recipe))?;
                    match key {
                        "machine_recipe" => d.recipe.into(),
                        "machine_ticks" => p.ticks.into(),
                        "machine_power" => p.power.into(),
                        "machine_min_power" => p.min_power.into(),
                        "machine_maintain" => p.maintain.unwrap_or(0).into(),
                        "machine_product" => (p.product.0).0.into(),
                        "machine_yield" => p.product.1.into(),
                        "machine_inputs" => p.inputs.len() as i64,
                        "machine_input" => (p.inputs.get(usize::try_from(n).ok()?)?.0).0.into(),
                        _ => p.inputs.get(usize::try_from(n).ok()?)?.1.into(),
                    }
                }
                "machine_enabled" => f.mechanical.as_ref()?.enabled.into(),
                "machine_status" => f.mechanical.as_ref()?.status,
                "machine_progress" => f.mechanical.as_ref()?.progress.into(),
                "machine_completed" => f.mechanical.as_ref()?.completed.try_into().ok()?,
                "power_received" => f.mechanical.as_ref()?.received.into(),
                "wheel_flow" => f.mechanical.as_ref()?.flow.into(),
                "power_rated" => r.mechanical.get(&f.mechanical.as_ref()?.kind)?.output.into(),
                "power_network" => f.mechanical.as_ref()?.network.into(),
                "power_generated" => f.mechanical.as_ref()?.generated.into(),
                "power_supply" => f.mechanical.as_ref()?.supply.try_into().ok()?,
                "power_demand" => f.mechanical.as_ref()?.demand.try_into().ok()?,
                "power_used" => f.mechanical.as_ref()?.used.try_into().ok()?,
                "id" => f.id.into(), "owner" => f.owner.into(),
                "fuel_ready" => f.has_fuel(r).into(),
                "fuel_reserved" => w.fuel_reserved(f).into(),
                "fuel_per_use" | "fuel_slots" | "fuel_capacity" | "fuel_units" | "fuel_available" | "fuel_value" => {
                    let bin = f.storage.as_ref()?.fuel.as_ref()?;
                    let rule = &r.fuels[&bin.station];
                    match key {
                        "fuel_per_use" => rule.per_use.into(),
                        "fuel_slots" => f.storage.as_ref()?.used_slots() as i64,
                        "fuel_capacity" => rule.capacity.into(),
                        "fuel_units" => bin.units(rule).into(),
                        "fuel_value" => rule.units.get(&sh_sim::ResourceId(n.try_into().ok()?)).copied().unwrap_or(0).into(),
                        _ => i64::from(bin.units(rule)) - i64::from(w.fuel_reserved(f)),
                    }
                }
                "ammo" => f.ammo.into(), "max_ammo" => f.max_ammo.into(),
                "object" => f.component_id.map_or(0, |id| id.get()).into(),
                "building" => f.building_id.unwrap_or(0).into(), "reserved_by" => f.reserved_by.unwrap_or(0).into(),
                "quality" => (f.quality as u8).into(), "hp" => f.hp.round() as i64, "max_hp" => f.max_hp.round() as i64,
                "x" => f.cell.x.into(), "y" => f.cell.y.into(), "z" => f.cell.z.into(),
                _ => return self.item_field(key, n),
            },
            Selected::Work(slot, d) => match key {
                "automatic" => r.mod_schedule.rules[slot].is_some().into(),
                "cooldown_ticks" => r.mod_schedule.rules[slot].as_ref()?.cooldown_ticks.into(),
                "max_active" => r.mod_schedule.rules[slot].as_ref()?.max_active.map_or(0, |n| n.get()).into(),
                "maintain" => r.mod_schedule.rules[slot].as_ref()?.maintain.as_ref()?.count.get().into(),
                "steps" => r.mod_work[slot].steps.len() as i64,
                "step_ticks" => r.mod_work[slot].steps.get(usize::try_from(n).ok()?)?.ticks.unwrap_or(d.work.as_ref()?.ticks).get().into(),
                "stations" => w.mod_stations(self.owner, slot).count() as i64,
                "inputs" => r.mod_work[slot].inputs.len() as i64,
                "units" => r.mod_work[slot].units.into(),
                "outputs" => r.mod_work[slot].outputs.len() as i64,
                "output_amount" => r.mod_work[slot].outputs.get(usize::try_from(n).ok()?)?.1.into(),
                "input_amount" => r.mod_work[slot].inputs.get(usize::try_from(n).ok()?)?.1.into(),
                "ticks" => d.work.as_ref()?.ticks.get().into(), "min_level" => d.work.as_ref()?.min_level.into(),
                "param" => *d.params.get(usize::try_from(n).ok()?)? as i64,
                _ => return None,
            },
            Selected::Job(j) => match key {
                "index" => j.index() as i64, "combat" => j.is_combat().into(), "crafter" => j.is_crafter(r).into(),
                "max_level" => w.job_definition(self.owner, j)?.max_level.into(),
                "staff" => w.job_staff_stats(self.owner, j).0 as i64,
                "highest_level" => w.job_staff_stats(self.owner, j).1.into(),
                "recipes" => w.workshop_recipes(self.owner, j).count() as i64,
                "orders" => w.workshops[j.index()].count(self.owner) as i64,
                _ => return None,
            },
            Selected::Recipe(d) => match key {
                "min_level" => d.min_level.into(), "worth" => d.worth.into(),
                "inputs" => d.ingredients.len() as i64, "outputs" => d.produces.len() as i64,
                "input_amount" => d.ingredients.get(usize::try_from(n).ok()?)?.amount.into(),
                "output_amount" => d.produces.get(usize::try_from(n).ok()?)?.1.into(),
                "job" => d.job.index() as i64, "work_ms" => (d.work_secs * 1000.0).round() as i64,
                _ => return None,
            },
        })
    }

    //静态字段直接借用目录中的字符串，只有居民状态需要生成显示文字。
    pub fn text(&self, key: &str) -> Option<Cow<'_, str>> {
        if key == "kingdom" { return self.world.kingdom_id(self.owner).map(Cow::Borrowed); }
        if key == "biome" {
            return Some(Cow::Borrowed(&self.world.resources.biomes[self.world.biome.slot as usize].id));
        }
        if let Some(path) = key.strip_prefix("component/") { return self.component_text(path).map(Cow::Borrowed); }
        let w = self.world;
        let r = &w.resources;
        Some(Cow::Borrowed(match self.selection? {
            Selected::Result(msg) => match key { "message" => msg, _ => return None },
            Selected::Entry(e) => self.catalog_text(e, key)?,
            Selected::Actor(e) => self.actor_text(e, key)?,
            Selected::Trader(t) => match key {
                "name" => &t.shop_name, "merchant" => t.merchant.as_deref()?, _ => return None,
            },
            Selected::Quest(q) => match key {
                "tag" => &q.tag, "name" => &q.title, "description" => &q.description,
                "reward" => &q.reward.summary, _ => return None,
            },
            Selected::Party(party) => match key { "name" => &w.town(self.owner).parties[party].name, _ => return None },
            Selected::Citizen(c) => match key {
                "name" => &c.name, "job" => c.job.alias(r), "race" => c.race.id(r.vanilla.as_ref()?),
                field if field.starts_with("equipment_role/") || field.starts_with("equipment_role_label/") => {
                    let (key, index) = field.split_once('/')?;
                    let role = w.job_definition(c.owner, c.job)?.equipment_roles.get(index.parse::<usize>().ok()?)?;
                    if key == "equipment_role" { &role.key } else { &role.label }
                }
                "mainhand" => match c.gear.slot(sh_sim::GearSlot::MainHand) {
                    Some(item) => &r.get(item.resource).display_name,
                    None => w.issued_gear(c, sh_sim::GearSlot::MainHand)?.display_name.as_deref()?,
                },
                "status" => return Some(Cow::Owned(c.status_text(r))),
                "work_step" => match c.task {
                    CitizenTask::ModWork { slot, activity, .. } => &r.mod_work[slot].steps.get(activity.step_index)?.id,
                    _ => return None,
                },
                "work_phase" => match c.task {
                    CitizenTask::ModWork { remaining: 0, .. } => "settle",
                    CitizenTask::ModWork { activity, .. } => activity.phase(),
                    _ => "",
                },
                "work" => match c.task { CitizenTask::ModWork { slot, .. } => &r.native.hooks(Point::Work).get(slot)?.def.id, _ => "" },
                _ => return None,
            },
            Selected::Hostile(m) => match key {
                "name" => m.custom_name.as_deref().unwrap_or_else(|| m.kind.label()),
                "model" => w.hostile_model(m), _ => return None,
            },
            Selected::Skill(d) => match key {
                "id" => &d.id, "name" => &d.label, "job" => &d.job,
                "target" => match d.target {
                    sh_assets::abilities::Target::Enemy => "enemy", sh_assets::abilities::Target::Ally => "ally",
                    sh_assets::abilities::Target::Caster => "caster",
                }, _ => return None,
            },
            Selected::Status(d) => match key { "id" => &d.id, "name" => &d.label, _ => return None },
            Selected::Building(b) => match key {
                "name" => &b.name, "status" => b.phase.label(), _ => return None,
            },
            Selected::Object(o) => match key {
                "location" => o.location, "name" => &r.get(o.kind).display_name,
                "uri" => &r.get(o.kind).uri, "key" => &r.get(o.kind).key,
                "icon" => r.get(o.kind).icon_path.as_deref()?, _ => return self.item_text(key),
            },
            Selected::Item(d) | Selected::Preview(d, _) => match key {
                "name" => &d.display_name, "uri" => &d.uri, "key" => &d.key, "icon" => d.icon_path.as_deref()?,
                _ => return self.item_text(key),
            },
            Selected::Crop(d) => match key {
                "name" => &d.display_name, "uri" => &d.uri, "key" => &d.key, "icon" => d.icon_path.as_deref()?,
                "description" => &d.description, "product" => &r.get(d.drop_resource).uri,
                _ => return None,
            },
            Selected::Species(k) => match key {
                "uri" => &k.pasture_definition(r).uri,
                "name" => &k.pasture_definition(r).display_name,
                "feed" => &r.get(k.pasture_definition(r).feed_resource?).uri,
                "product" => &r.get(k.habitat(w).product?).uri,
                "renewable" => &r.get(k.habitat(w).renewable?.0).uri,
                _ => return None,
            },
            Selected::Pasture(p) => match key {
                "species" => &p.definition(r)?.uri,
                "name" => &p.definition(r)?.display_name,
                _ => return None,
            },
            Selected::Farm(f) => match key {
                "name" => &f.name,
                "layout" if f.underground => "underfarm",
                "layout" if w.crops.layouts.is_empty() => "farm",
                "layout" => &w.crops.layouts.get(f.layout as usize)?.key,
                "crop" => &w.crops.get(f.crop?).uri,
                _ => return None,
            },
            Selected::Station(f) => match key {
                "uri" => &f.uri, "name" => &r.get(r.find(&f.uri)?).display_name,
                "visual_state" => &r.fixtures.visuals[f.visual_state? as usize].name,
                "icon" => r.get(r.find(&f.uri)?).icon_path.as_deref()?,
                _ => return self.item_text(key),
            },
            Selected::Work(slot, d) => match key {
                key if key.starts_with("step/") => &r.mod_work[slot].steps.get(key.strip_prefix("step/")?.parse::<usize>().ok()?)?.id,
                "auto_stage" => match r.mod_schedule.rules[slot].as_ref()?.stage {
                    sh_assets::native::automation::Stage::Profession => "profession",
                    sh_assets::native::automation::Stage::Idle => "idle",
                },
                "maintain" => &r.get(r.mod_schedule.rules[slot].as_ref()?.product?).uri,
                "station" => &r.get(r.mod_work[slot].station?).uri,
                key if key.starts_with("output/") => {
                    let i = key.strip_prefix("output/")?.parse::<usize>().ok()?;
                    &r.get(r.mod_work[slot].outputs.get(i)?.0).uri
                }
                key if key.starts_with("input/") => {
                    let i = key.strip_prefix("input/")?.parse::<usize>().ok()?;
                    &r.get(r.mod_work[slot].inputs.get(i)?.0).uri
                }
                "id" => &d.id, "job" => &d.subject, "name" => &d.label, "description" => &d.description,
                _ => return None,
            },
            Selected::Job(j) => match key {
                "uri" => j.alias(r), "name" => &w.job_definition(self.owner, j)?.display_name,
                "icon" => w.job_definition(self.owner, j)?.icon_path.as_deref()?,
                _ => return None,
            },
            Selected::Recipe(d) => match key {
                "id" => &d.id, "job" => d.job.alias(r), "name" => &d.name, "description" => &d.description,
                "icon" => &d.icon_path, "workshop" => d.workshop_uri.as_deref()?, "category" => &d.category_name,
                _ => {
                    let (name, index) = key.split_once('/')?;
                    let i = index.parse::<usize>().ok()?;
                    match name {
                        "input" => &r.get(d.ingredients.get(i)?.exact_item()?).uri,
                        "material" => d.ingredients.get(i)?.material.as_deref()?,
                        "ingredient" => &d.ingredients.get(i)?.label,
                        "output" => &r.get(d.produces.get(i)?.0).uri,
                        _ => return None,
                    }
                }
            },
        }))
    }
}

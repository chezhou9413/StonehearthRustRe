mod components;
mod battle;

use std::{borrow::Cow, cell::OnceCell};
use sh_assets::{defs::{ResourceDef, CropDef}, native::Point};
use sh_mod_api::{SKILL_STATUS, SKILL_WAIT, STATUS_STACKS, STATUS_WAIT, AUTO_STATUS, AUTO_PRIORITY, AUTO_WAIT, COMP_HAS, COMP_GET, SELECT, SELECT_NTH, FIELD, CAN_WORK, WORK_STATUS, WORK_READY};
use sh_sim::{Citizen, CitizenTask, GameWorld, JobId, crafting::ResolvedRecipe};

//一次调用只借用当前世界，选中对象不穿过 DLL 边界，也不跨帧保留。
#[derive(Clone, Copy)]
enum Selected<'a> {
    Citizen(&'a Citizen),
    Hostile(&'a sh_sim::HostileUnit),
    Skill(&'a sh_assets::abilities::Skill),
    Status(&'a sh_assets::abilities::Status),
    Building(&'a sh_sim::ConstructionSite),
    Object(sh_sim::mod_components::Object),
    Item(&'a ResourceDef),
    Crop(&'a CropDef),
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
        Self { world, owner, ns, selection: None, citizens: OnceCell::new(), hostiles: OnceCell::new(),
            buildings: OnceCell::new(), furniture: OnceCell::new(), objects: OnceCell::new(),
            edits: Default::default(), stock: OnceCell::new(), one_item: Default::default(), stations: None, recipes: None }
    }

    //操作失败时清空选择，避免后续命令误用上一个居民。
    pub fn request(&mut self, op: u32, a: &str, b: &str, n: i64) -> Option<i64> {
        match op {
            SELECT | SELECT_NTH => {
                self.selection = self.select(op == SELECT_NTH, a, b, n);
                Some(i64::from(self.selection.is_some()))
            }
            SKILL_STATUS | SKILL_WAIT | STATUS_STACKS | STATUS_WAIT => self.battle_field(op, a, n),
            COMP_HAS | COMP_GET => self.read_component(op, a, b),
            FIELD => self.field(a, b, n),
            AUTO_STATUS | AUTO_PRIORITY | AUTO_WAIT => {
                let slot = self.world.resources.native.work_slot(self.ns, a)?;
                let c = self.world.citizens.iter().find(|c| c.owner == self.owner && i64::from(c.id) == n)?;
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
        Some(match (kind, nth) {
            ("citizen", true) => Selected::Citizen(self.citizens.get_or_init(||
                w.citizens.iter().filter(|c| c.owner == self.owner).collect()).get(index()?)?),
            ("citizen", false) => Selected::Citizen(w.citizens.iter().find(|c| c.owner == self.owner && i64::from(c.id) == n)?),
            ("hostile", true) => Selected::Hostile(*self.hostiles().get(index()?)?),
            ("hostile", false) => Selected::Hostile(w.hostiles.iter().find(|m| i64::from(m.id) == n
                && w.mod_enemy_visible(self.owner, m))?),
            ("skill", _) => Selected::Skill(r.abilities.skills.get(if nth { index()? } else { self.skill_slot(key)? })?),
            ("status", _) => Selected::Status(r.abilities.statuses.get(if nth { index()? } else { self.status_slot(key, false)? })?),
            ("building", true) => Selected::Building(self.buildings.get_or_init(||
                w.buildings.iter().filter(|b| b.owner == self.owner).collect()).get(index()?)?),
            ("building", false) => Selected::Building(w.buildings.iter().find(|b| b.owner == self.owner && i64::from(b.id) == n)?),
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
            ("item", true) => Selected::Item(r.items.get(index()?)?),
            ("item", false) => Selected::Item(r.get(r.find(key)?)),
            ("crop", true) => Selected::Crop(w.crops.items.get(index()?)?),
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

    //写操作只能使用归属已验证的居民。
    pub(super) fn citizen(&self) -> Option<&'a Citizen> {
        if let Some(Selected::Citizen(c)) = self.selection { Some(c) } else { None }
    }

    //整数走服务返回值，不序列化世界对象。
    fn field(&self, key: &str, arg: &str, n: i64) -> Option<i64> {
        let w = self.world;
        let r = &w.resources;
        Some(match self.selection? {
            Selected::Citizen(c) => match key {
                "id" => c.id.into(), "owner" => c.owner.into(), "job" => c.job.index() as i64,
                "level" => c.job_level.into(), "xp" => c.job_xp.floor() as i64,
                "xp_next" => c.xp_to_next_level(r).into(), "can_level" => w.job_can_level(c).into(),
                "highest_level" => c.highest_level_for(JobId::by_alias(r, arg)?).into(),
                "mind" => c.mind.into(), "body" => c.body.into(), "spirit" => c.spirit.into(),
                "hp" => c.hp.round() as i64, "max_hp" => c.max_hp.round() as i64, "energy" => c.food_energy.round() as i64,
                "sleepiness" => c.sleepiness.round() as i64, "happiness" => c.happiness.round() as i64,
                "incapacitated" => c.is_incapacitated().into(),
                "x" => c.pos.x.floor() as i64, "y" => c.pos.y.floor() as i64, "z" => c.pos.z.floor() as i64,
                "work_station" => match c.task {
                    CitizenTask::ModWork { activity, .. } => activity.station.unwrap_or(0).into(), _ => 0,
                },
                "attack_power" => w.attack_power(c).round() as i64,
                "attack_range" => w.attack_range(c).round() as i64,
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
                _ => return None,
            },
            Selected::Item(d) => match key {
                "index" => d.id.0.into(), "worth" => d.meta.net_worth_gold.into(),
                "stock" => self.stock(d.id).into(),
                _ => return None,
            },
            Selected::Crop(d) => match key {
                "index" => d.id.0.into(), "min_level" => d.level_requirement.into(),
                "stages" => d.stage_qb_paths.len() as i64,
                _ => return None,
            },
            Selected::Station(f) => match key {
                "id" => f.id.into(), "owner" => f.owner.into(),
                "object" => f.component_id.map_or(0, |id| id.get()).into(),
                "building" => f.building_id.unwrap_or(0).into(), "reserved_by" => f.reserved_by.unwrap_or(0).into(),
                "quality" => (f.quality as u8).into(), "hp" => f.hp.round() as i64, "max_hp" => f.max_hp.round() as i64,
                "x" => f.cell.x.into(), "y" => f.cell.y.into(), "z" => f.cell.z.into(),
                _ => return None,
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
                "index" => j.index() as i64, "combat" => j.is_combat().into(), "crafter" => j.is_crafter().into(),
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
        if let Some(path) = key.strip_prefix("component/") { return self.component_text(path).map(Cow::Borrowed); }
        let w = self.world;
        let r = &w.resources;
        Some(Cow::Borrowed(match self.selection? {
            Selected::Citizen(c) => match key {
                "name" => &c.name, "job" => c.job.alias(r),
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
            Selected::Hostile(m) => match key { "name" => m.kind.label(), _ => return None },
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
                "icon" => r.get(o.kind).icon_path.as_deref()?, _ => return None,
            },
            Selected::Item(d) => match key {
                "name" => &d.display_name, "uri" => &d.uri, "key" => &d.key, "icon" => d.icon_path.as_deref()?,
                _ => return None,
            },
            Selected::Crop(d) => match key {
                "name" => &d.display_name, "uri" => &d.uri, "key" => &d.key, "icon" => d.icon_path.as_deref()?,
                "description" => &d.description, "product" => &r.get(d.drop_resource).uri,
                _ => return None,
            },
            Selected::Station(f) => match key {
                "uri" => &f.uri, "name" => &r.get(r.find(&f.uri)?).display_name,
                "icon" => r.get(r.find(&f.uri)?).icon_path.as_deref()?,
                _ => return None,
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
                        "input" => &r.get(d.ingredients.get(i)?.exact_res?).uri,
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

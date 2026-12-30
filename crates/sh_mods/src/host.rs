use sh_assets::i18n as lang;
use sh_assets::palette::Season;
use sh_mod_api::*;
use sh_sim::{BulletinKind, CampKind, GameWorld, JobId, ModTimer, PlayerCommand, ResourceId};
use super::{ModRuntime, ModToast};

//宿主只读借用世界，写操作先暂存，插件返回成功后才执行。
pub(super) struct Host<'a> {
    world: &'a GameWorld,
    ns: &'a str,
    owner: u8,
    actor: u32,
    view: super::Inspector<'a>,
    pub pos: [f32; 3],
    pub action: Option<&'a str>,
    pub commands: Pending,
}

#[derive(Default)]
pub(super) struct Pending {
    operation: Option<(String, String, sh_sim::dev_ops::Operation)>,
    travel: Option<sh_sim::mod_maps::Travel>,
    delivery: Option<(u32, bool)>,
    pull: Option<(u32, ResourceId, u16)>,
    queue: Vec<Command>,
    costs: Vec<(ResourceId, u32)>,
    edits: sh_sim::mod_components::Edits,
    products: Option<(u32, Vec<(ResourceId, u32)>)>,
    pub step: Option<super::steps::Transition>,
    gold: Option<u32>,
    rejected: bool,
}

enum Command {
    Label(sh_sim::mod_labels::Label),
    Merchant(String, u32),
    Delivery(String),
    Crop(String),
    Encounter(String, [i32; 3], Option<String>),
    Need(u32, usize, i64),
    GearPriority(u32, ResourceId, i16),
    EquipmentRole(u32, u8),
    PatrolRoute(usize, sh_sim::PatrolRoute),
    FishTrap(u32, String, String),
    Festival(String),
    Title(u32, String, u32),
    WaterDevice(String, u32, i8),
    WaterPipe(String, u32, u8, u8),
    Planter(u32, Option<usize>),
    FixtureState(u32, Option<u16>),
    Pasture(u32, u16),
    FarmModifier(String, u32, u16),
    Machine(u32, bool),
    MachineRecipe(u32, u16),
    Number(String, i64), Text(String, String), Notify(String, String), Bulletin(String, String, Option<u8>, Option<u16>),
    Drop(ResourceId, usize), Season(Season), Citizen(String, String), Camp(CampKind, String),
    Gong, Timer(u64, ModTimer), CancelTimer(String, u32, String),
    Focus(u32, sh_sim::mod_combat::Focus),
    Cast(u32, usize, sh_sim::mod_combat::Unit),
    Status(u32, sh_sim::mod_combat::Unit, usize, bool),
    Experience(u32, u32), Work(u32, usize, bool, Option<u32>), Craft(JobId, String, u32), Learn(String),
}

impl<'a> Host<'a> {
    //一次回调共享一份收件箱，不复制整座城镇的库存或居民。
    pub fn new(world: &'a GameWorld, ns: &'a str, owner: u8, actor: u32) -> Self {
        Self { world, ns, owner, actor, pos: [0.0; 3], action: None, view: super::Inspector::new(world, owner, ns), commands: Pending::default() }
    }

    //回调成功后才把组件编辑与物资命令交给同一次结算。
    pub fn finish(mut self) -> Pending {
        self.commands.edits = self.view.edits;
        self.commands
    }

    //持久键必须属于当前执行包。
    fn key(&self, name: &str) -> Option<String> {
        (!name.is_empty() && name.len() <= 128 && !name.contains(':')).then(|| format!("{}:{name}", self.ns))
    }

    //查询同一回调剩余可支配的物资。赠品落地后才计入后续回调。
    fn available(&self, id: ResourceId) -> u32 {
        let spent = self.commands.costs.iter().find(|(item, _)| *item == id).map_or(0, |(_, n)| *n);
        self.view.stock(id) - spent
    }

    //昂贵查询只在插件明确请求时结算。
    pub fn query(&self, key: &str, arg: &str) -> Option<i64> {
        let w = self.world;
        Some(match key {
            "api_level" => API_LEVEL.into(),
            "definition_stamp" => (w.resources.definition_stamp & i64::MAX as u64) as i64,
            "mod_debug" => (self.owner == 0 && w.mod_debug).into(),
            "damage_pct" => (w.dev_damage_mult * 100.0).round() as i64,
            "pierce_pct" => (w.dev_pierce_bonus * 100.0).round() as i64,
            "free_craft" => w.dev_free_craft.into(),
            "damage_numbers" => w.dev_damage_numbers.into(),
            "monsters" => w.catalog_monsters().len() as i64,
            "creatures" => w.catalog_creatures().len() as i64,
            "fish" => w.catalog_creatures().iter().filter(|e| e.aquatic).count() as i64,
            "plants" => w.catalog_plants().len() as i64,
            "camp_props" => w.catalog_props().len() as i64,
            "landmarks" => w.catalog_landmarks().len() as i64,
            "traders" => w.traders.iter().filter(|t| t.owner == self.owner).count() as i64,
            "quests" => w.campaigns.active_quests.iter().filter(|q| q.owner == self.owner).count() as i64,
            "story_day" | "story_choice" => w.story_field(self.owner, arg, key == "story_choice")?,
            "delivery_completed" if w.resources.encounters.quests.contains_key(arg) =>
                w.delivery_completed(self.owner, arg).into(),
            "can_start_delivery" => w.can_start_delivery(self.owner, arg).into(),
            "can_invite" => w.plan_merchant(self.owner, arg, 0).is_some().into(),
            "can_invite_festival" => w.can_invite_festival(self.owner, arg).into(),
            "biome" => i64::from(w.biome.slot),
            "is_biome" => i64::from(w.resources.biomes[w.biome.slot as usize].id == arg),
            "ticks_per_second" => sh_sim::calendar::FIXED_TICK_DT.recip().round() as i64,
            "hostiles" => self.view.hostiles().len() as i64,
            "actor_count" => self.view.actor_count(arg)?,
            "skills" => w.resources.abilities.skills.len() as i64,
            "statuses" => w.resources.abilities.statuses.len() as i64,
            "town_buildings" => w.buildings.iter().filter(|b| b.owner == self.owner).count() as i64,
            "furniture" => w.furniture.iter().filter(|f| f.owner == self.owner && f.built).count() as i64,
            "objects" => self.view.objects().len() as i64,
            "town_citizens" => w.citizens.iter().filter(|c| c.owner == self.owner).count() as i64,
            "jobs" => JobId::count(&w.resources) as i64,
            "work_count" => w.resources.native.hooks(sh_assets::native::Point::Work).len() as i64,
            "stock" => self.available(w.resources.find(arg)?).into(),
            "can_learn" => w.can_learn_mod_recipe(self.owner, arg).into(),
            "crop_known" if w.crops.find(arg).is_some() => w.crop_known(self.owner, arg).into(),
            "encounter_registered" => w.resources.creatures.spawns.contains_key(arg).into(),
            "trade_reputation" => w.trade_reputation(self.owner, arg)?.into(),
            "alert" => w.town(self.owner).town_alert.into(),
            "citizens" => w.citizens.len() as i64,
            "farms" => w.farm_zones.len() as i64,
            "town_farms" => w.farm_zones.iter().filter(|z| z.owner == self.owner).count() as i64,
            "town_pastures" => w.pasture_zones.iter().filter(|p| p.owner == self.owner).count() as i64,
            "species" => w.resources.habitats.species.len() as i64,
            "pasture_allowed" => {
                let index = w.resources.habitats.species.iter().position(|s| s == arg)?;
                let kind = sh_sim::LivestockKind::from_u8(index as u8);
                (kind.habitat(w).pasture && kind.pasture_definition(&w.resources).feed_resource.is_some()).into()
            }
            "buildings" => w.buildings.len() as i64,
            "completed" => w.buildings.iter().filter(|b| b.phase == sh_sim::ConstructionPhase::Completed).count() as i64,
            "day" => i64::from(w.calendar.elapsed_days + 1),
            "hour" => w.calendar.hour as i64,
            "season" => w.season as i64,
            "gold" => i64::from(self.commands.gold.unwrap_or_else(|| w.shop_gold(self.owner))),
            "tier" => i64::from(w.town(self.owner).town_progression.tier),
            "worth" => i64::from(sh_sim::compute_town_net_worth(w)),
            "morale" => sh_sim::compute_town_morale(w).round() as i64,
            "inventory" => w.town_inventory().counts[w.resources.find(arg)?.0 as usize] as i64,
            "resources" => w.resources.len() as i64,
            "crops" => w.crops.items.len() as i64,
            "recipes" => w.resources.vanilla.as_ref()?.recipes.recipes.len() as i64,
            _ => return None,
        })
    }

    //拒绝无法识别的命令和跨包定时器，避免用错误的职业或营地替代。
    fn handle(&mut self, op: u32, a: &str, b: &str, n: i64) -> Option<i64> {
        //迁移仅由所属操作入口发起，一次回调不得混用其它会转移居民或货源的结算。
        if self.commands.travel.is_some() && matches!(op, SUBMIT_DELIVERY | ABANDON_DELIVERY | MACHINE_PULL) {
            self.commands.rejected = true;
            return Some(0);
        }
        let cmd = match op {
            DEV_CREATE | DEV_EDIT | DEV_RULE | SPAWN_UNIT => {
                use sh_sim::dev_ops::Operation;
                let Some(action) = self.action else { return Some(0); };
                if self.commands.operation.is_some() || a.is_empty() || b.len() > 4096
                    || op != SPAWN_UNIT && (self.owner != 0 || !self.world.mod_debug) {
                    return Some(0);
                }
                let request = match op {
                    DEV_CREATE if n == 0 => Operation::Create { kind: a.into(), json: b.into() },
                    DEV_EDIT => Operation::Edit { actor: n.try_into().ok()?, field: a.into(), value: b.into() },
                    DEV_RULE if b.is_empty() => Operation::Rule { key: a.into(), value: n },
                    SPAWN_UNIT => Operation::Summon { uri: a.into(), position: b.into(), actor: n.try_into().ok()? },
                    _ => return None,
                };
                self.commands.operation = Some((self.ns.into(), action.into(), request));
                return Some(1);
            }
            MAP_DEPART | MAP_RETURN => {
                let action = self.action?;
                if self.commands.travel.is_some() || self.commands.delivery.is_some() || self.commands.pull.is_some() {
                    return Some(0);
                }
                self.commands.travel = match op {
                    MAP_DEPART if n == 0 => self.world.plan_departure(self.owner, action, a, b),
                    MAP_RETURN if b.is_empty() => self.world.plan_return(self.owner, action, a, n.try_into().ok()?),
                    _ => return None,
                };
                return Some(self.commands.travel.is_some().into());
            }
            OPEN_MERCHANT => {
                let key = self.key(a)?;
                let Some(target) = self.world.plan_merchant(self.owner, &key, n.try_into().ok()?) else { return Some(0) };
                if self.commands.queue.iter().any(|c| matches!(c, Command::Merchant(k, stall)
                    if *k == key || target != 0 && *stall == target)) { return Some(0); }
                Command::Merchant(key, target)
            }
            START_DELIVERY => {
                let key = self.key(a)?;
                if !self.world.can_start_delivery(self.owner, &key)
                    || self.commands.queue.iter().any(|c| matches!(c, Command::Delivery(k) if *k == key)) { return Some(0); }
                Command::Delivery(key)
            }
            SUBMIT_DELIVERY | ABANDON_DELIVERY => {
                let key = self.key(a)?;
                if !self.world.resources.encounters.quests.contains_key(&key) { return None; }
                let Some(q) = self.world.campaigns.active_quests.iter().find(|q|
                    q.owner == self.owner && q.tag == key && i64::from(q.id) == n) else { return Some(0) };
                let submit = op == SUBMIT_DELIVERY;
                if self.commands.delivery.is_some() || self.commands.pull.is_some() || !self.commands.costs.is_empty() || self.commands.gold.is_some()
                    || submit && !self.world.quest_progress(self.owner, q).1 || !submit && !q.can_abandon { return Some(0); }
                self.commands.delivery = Some((q.id, submit));
                return Some(1);
            }
            TAKE | CHANGE_GOLD if self.commands.delivery.is_some() || self.commands.pull.is_some() => return Some(0),
            MACHINE_PULL => {
                let target = self.view.machine_id()?;
                let kind = self.world.resources.find(a)?;
                let count = n.try_into().ok()?;
                if self.commands.pull.is_some() || self.commands.delivery.is_some() || !self.commands.costs.is_empty()
                    || self.commands.gold.is_some() || !self.world.can_pull_storage(self.owner, target, kind, count) {
                    return Some(0);
                }
                self.commands.pull = Some((target, kind, count));
                return Some(1);
            }
            MACHINE_ENABLE if matches!(n, 0 | 1) => Command::Machine(self.view.machine_id()?, n == 1),
            MACHINE_RECIPE => {
                let recipe = u16::try_from(n).ok()?;
                Command::MachineRecipe(self.view.machine_recipe(recipe)?, recipe)
            }
            QUERY => return self.query(a, b),
            SET_PASTURE => {
                let w = self.world;
                let Some(p) = w.pasture_zones.iter().find(|p| p.owner == self.owner && i64::from(p.id) == n
                    && p.animal_kind.is_none()) else { return Some(0) };
                let Some(index) = w.resources.habitats.species.iter().position(|s| s == a) else { return Some(0) };
                let kind = sh_sim::LivestockKind::from_u8(index as u8);
                if !kind.can_introduce(w, self.owner)
                    || self.commands.queue.iter().any(|c| matches!(c, Command::Pasture(id, _) if *id == p.id)) {
                    return Some(0);
                }
                Command::Pasture(p.id, index as u16)
            }
            FIXTURE_STATE => {
                let id = n.try_into().ok()?;
                let Some(state) = self.world.fixture_state(self.owner, self.ns, id, a) else { return Some(0) };
                Command::FixtureState(id, state)
            }
            PLANTER_SELECT if b.is_empty() => {
                let id = u32::try_from(n).ok()?;
                let Some(f) = self.world.furniture.iter().find(|f| f.id == id && f.owner == self.owner
                    && f.built && !f.should_restock && f.uri.split_once(':').is_some_and(|(ns, _)| ns == self.ns))
                    else { return Some(0) };
                let Some(defs) = &self.world.crops.planters else { return Some(0) };
                let Some(pot) = defs.pots.get(&f.uri) else { return Some(0) };
                let choice = pot.choices.iter().copied().find(|&i| defs.crops[i].key == a);
                if choice.is_none() && (!a.is_empty() || !pot.clear)
                    || self.commands.queue.iter().any(|c| matches!(c, Command::Planter(other, _) if *other == id)) {
                    return Some(0);
                }
                Command::Planter(id, choice)
            }
            WATER_PIPE => {
                let id = a.parse().ok()?;
                let direction = b.parse().ok()?;
                let length = u8::try_from(n).ok()?;
                if !self.world.can_set_water_pipe(self.owner, self.ns, id, direction, length) { return Some(0); }
                Command::WaterPipe(self.ns.into(), id, direction, length)
            }
            WATER_DEVICE => {
                let id = a.parse().ok()?;
                let mode = i8::try_from(n).ok()?;
                if !self.world.can_set_water_device(self.owner, self.ns, id, mode) { return Some(0); }
                Command::WaterDevice(self.ns.into(), id, mode)
            }
            FARM_MODIFIER if (1..=10000).contains(&n) => {
                let id = a.parse().ok()?;
                if !self.world.farm_zones.iter().any(|z| z.id == id && z.owner == self.owner) { return Some(0); }
                Command::FarmModifier(self.ns.into(), id, n as u16)
            }
            FIELD if a == "stock" => return Some(self.available(self.view.item()?).into()),
            COMP_ATTACH | COMP_REMOVE | COMP_SET | COMP_ADD | COMP_TEXT => return self.view.write_component(op, a, b, n),
            WORK_GOTO | WORK_MOVE | WORK_ABORT => return self.commands.step.as_mut()?.command(self.world, op, a, b, n),
            COMBAT_FOCUS => {
                let actor = self.view.citizen()?.id;
                let target = u32::try_from(n).ok()?;
                let (priority, until) = if target == 0 { (0, 0) } else {
                    if !self.view.hostiles().iter().any(|m| m.id == target) { return Some(0); }
                    let ticks = b.parse::<std::num::NonZeroU32>().ok()?.get();
                    (a.parse::<i32>().ok()?, self.world.tick_count.checked_add(ticks.into())?)
                };
                Command::Focus(actor, sh_sim::mod_combat::Focus { namespace: self.ns.to_owned(), target, priority, until })
            }
            CAST_SKILL => {
                let actor = self.view.citizen()?.id;
                let slot = self.view.skill_slot(a)?;
                if self.commands.queue.iter().any(|cmd| matches!(cmd,
                    Command::Cast(id, ..) | Command::Work(id, ..) if *id == actor)) { return Some(0); }
                let Ok(unit) = self.world.plan_mod_skill(self.owner, actor, slot, n.try_into().ok()?) else { return Some(0) };
                Command::Cast(actor, slot, unit)
            }
            STATUS_APPLY | STATUS_REMOVE => {
                let target = self.view.unit()?;
                let source = u32::try_from(n).ok()?;
                if source != 0 && !self.world.citizens.by_id(source).is_some_and(|c| c.owner == self.owner) { return Some(0); }
                if self.view.citizen().is_some_and(|c| c.is_incapacitated() || c.hp <= 0.0) { return Some(0); }
                Command::Status(source, target, self.view.status_slot(a, true)?, op == STATUS_REMOVE)
            }
            ROUTE_FIND | ROUTE_POINT | CELL_INFO | WATER_VOLUME | FIXTURE_CAN_PLACE | SKILL_STATUS | SKILL_WAIT | STATUS_STACKS | STATUS_WAIT
            | AUTO_STATUS | AUTO_PRIORITY | AUTO_WAIT | COMP_HAS | COMP_GET | SELECT | SELECT_NTH | FIELD
            | CAN_WORK | WORK_STATUS => return self.view.request(op, a, b, n),
            WORK_PRODUCT if (1..=i64::from(u16::MAX)).contains(&n) => {
                let (_, rows) = self.commands.products.as_mut()?;
                rows.push((self.world.resources.find(a)?, n as u32));
                return Some(1);
            }
            TAKE if n > 0 => {
                let id = self.world.resources.find(a)?;
                let amount = u32::try_from(n).ok()?;
                if self.available(id) < amount { return Some(0); }
                if let Some((_, used)) = self.commands.costs.iter_mut().find(|(item, _)| *item == id) {
                    *used += amount;
                } else { self.commands.costs.push((id, amount)); }
                return Some(1);
            }
            CHANGE_GOLD => {
                let old = self.commands.gold.unwrap_or_else(|| self.world.player_gold(self.owner));
                let Some(value) = i64::from(old).checked_add(n).and_then(|v| u32::try_from(v).ok()) else { return Some(0) };
                self.commands.gold = Some(value);
                return Some(1);
            }
            NEED_ADD => {
                let citizen = self.view.citizen()?;
                if citizen.race == sh_sim::CitizenRace::Construct { return Some(0); }
                let id = self.key(a)?;
                let slot = self.world.resources.needs.iter().position(|d| d.id == id)?;
                Command::Need(citizen.id, slot, n)
            }
            GEAR_PRIORITY => {
                let citizen = self.view.citizen()?;
                let item = self.world.resources.find(a)?;
                if citizen.race == sh_sim::CitizenRace::Construct || self.world.resources.get(item).meta.equipment.is_none() {
                    return Some(0);
                }
                Command::GearPriority(citizen.id, item, n.try_into().ok()?)
            }
            SET_EQUIPMENT_ROLE if b.is_empty() && n == 0 => {
                let citizen = self.view.citizen()?;
                if citizen.race == sh_sim::CitizenRace::Construct { return Some(0); }
                let job = self.world.job_definition(self.owner, citizen.job)?;
                let Some(index) = job.equipment_roles.iter().position(|role| role.key == a) else { return Some(0) };
                Command::EquipmentRole(citizen.id, index as u8)
            }
            PATROL_ROUTE => {
                let party = usize::try_from(n).ok()?;
                let Some(route) = self.world.parse_patrol_route(self.owner, party, a) else { return Some(0); };
                Command::PatrolRoute(party, route)
            }
            FISH_TRAP_PLACE if b.split_once(':').is_some_and(|(ns, _)| ns == self.ns) => {
                let actor = u32::try_from(n).ok()?;
                if self.commands.queue.iter().any(|c| matches!(c, Command::FishTrap(..)))
                    || self.world.fish_trap_site(self.owner, actor, b, a).is_none() { return Some(0); }
                Command::FishTrap(actor, b.into(), a.into())
            }
            FESTIVAL_INVITE if b.is_empty() && n == 0 => {
                if !a.split_once(':').is_some_and(|(ns, _)| ns == self.ns)
                    || self.commands.queue.iter().any(|c| matches!(c, Command::Festival(id) if id == a))
                    || !self.world.can_invite_festival(self.owner, a) { return Some(0); }
                Command::Festival(a.into())
            }
            TITLE_CREDIT if n > 0 => {
                let c = self.view.citizen()?;
                if c.owner != self.owner || c.golem.is_some() || !self.world.resources.titles.population.contains_key(a) {
                    return Some(0);
                }
                Command::Title(c.id, a.into(), n.try_into().ok()?)
            }
            AWARD_XP if n > 0 => {
                let citizen = self.view.citizen()?;
                if !self.world.job_can_level(citizen) || citizen.is_incapacitated() { return Some(0); }
                Command::Experience(citizen.id, n.try_into().ok()?)
            }
            START_WORK | CANCEL_WORK => {
                let id = u32::try_from(n).ok()?;
                let slot = self.world.resources.native.work_slot(self.ns, a)?;
                let cancel = op == CANCEL_WORK;
                if self.commands.queue.iter().any(|c| matches!(c, Command::Work(other, ..) | Command::Cast(other, ..) if *other == id)) {
                    return Some(0);
                }
                let station = if cancel {
                    if !self.world.can_cancel_mod_work(self.owner, id, slot) { return Some(0); }
                    None
                } else {
                    let claimed: Vec<_> = self.commands.queue.iter().filter_map(|cmd| match cmd {
                        Command::Work(_, _, false, station) => *station, _ => None,
                    }).collect();
                    let target = if b.is_empty() { None } else { Some(b.parse().ok()?) };
                    let Ok(station) = self.world.plan_mod_work(self.owner, id, slot, &claimed, target) else { return Some(0) };
                    station
                };
                Command::Work(id, slot, cancel, station)
            }
            ENQUEUE_CRAFT => {
                let job = JobId::by_alias(&self.world.resources, a)?;
                let count = u32::try_from(n).ok()?;
                let pending = self.commands.queue.iter().filter(|c| matches!(c, Command::Craft(j, ..) if *j == job)).count();
                if !self.world.can_queue_mod_craft(self.owner, job, b, count, pending) { return Some(0); }
                Command::Craft(job, b.into(), count)
            }
            SPAWN_ENCOUNTER => {
                if self.commands.queue.iter().any(|cmd| matches!(cmd, Command::Encounter(..))) { return Some(0); }
                let actor = if n == 0 { self.actor } else { u32::try_from(n).ok()? };
                let Some(citizen) = self.world.citizens.by_id(actor).filter(|c| c.owner == self.owner) else { return Some(0) };
                let Some(cell) = self.world.encounter_site(self.owner, citizen.cell_pos(), a) else { return Some(0) };
                Command::Encounter(a.to_owned(), cell.to_array(), (!b.is_empty()).then(|| b.to_owned()))
            }
            UNLOCK_CROP => {
                self.world.crops.find(a)?;
                if self.world.crop_known(self.owner, a)
                    || self.commands.queue.iter().any(|c| matches!(c, Command::Crop(id) if id == a)) { return Some(0); }
                Command::Crop(a.into())
            }
            UNLOCK_RECIPE => {
                if !self.world.can_learn_mod_recipe(self.owner, a)
                    || self.commands.queue.iter().any(|c| matches!(c, Command::Learn(id) if id == a)) { return Some(0); }
                Command::Learn(a.into())
            }
            GET => {
                let key = self.key(a)?;
                let value = self.commands.queue.iter().rev().find_map(|c| match c {
                    Command::Number(k, v) if *k == key => Some(*v), _ => None,
                }).or_else(|| self.world.mod_counters.get(&key).copied()).unwrap_or(0);
                return Some(value);
            }
            SET => Command::Number(self.key(a)?, n),
            PUT_TEXT => Command::Text(self.key(a)?, b.into()),
            WORLD_TEXT => Command::Label(self.world.plan_label(self.owner, self.ns, n.try_into().ok()?, self.pos, a, b)?),
            NOTIFY => Command::Notify(a.into(), b.into()),
            BULLETIN | TOWN_BULLETIN => Command::Bulletin(a.into(), b.into(), (op == TOWN_BULLETIN).then_some(self.owner), None),
            SHORT_BULLETIN if (0..=3600).contains(&n) => Command::Bulletin(a.into(), b.into(), Some(self.owner),
                Some(if n == 0 { 5 } else { n as u16 })),
            DROP if (1..=65535).contains(&n) => Command::Drop(self.world.resources.find(a)?, n as usize),
            CITIZEN | CAMP | GONG | SEASON if self.owner != 0 => return None,
            CITIZEN => Command::Citizen(a.into(), b.into()),
            CAMP => Command::Camp(match a {
                "goblin_raid" => CampKind::GoblinRaidCamp, "goblin_wolf" => CampKind::GoblinWolfOutpost,
                "ogo" => CampKind::OgoInvasionCamp, "kobold" => CampKind::KoboldOutpost,
                "orc" => CampKind::OrcWarchiefFortress, "undead" => CampKind::UndeadCrypt,
                "titan" => CampKind::TitanRift, "forest" => CampKind::ForestWildsLair,
                _ => return None,
            }, b.into()),
            GONG => Command::Gong,
            SEASON => Command::Season(Season::ALL.iter().find(|s| s.key() == a).copied()?),
            AFTER | CANCEL_TIMER if n >= 0 => {
                let id = self.key(a)?;
                if !self.world.resources.native.hooks(sh_assets::native::Point::Timer).iter().any(|h| h.def.id == id) { return None; }
                if op == CANCEL_TIMER {
                    Command::CancelTimer(id, self.actor, b.into())
                } else {
                    Command::Timer(self.world.tick_count.checked_add(n.max(1) as u64)?,
                        ModTimer { id, owner: self.owner, actor: self.actor, text: b.into() })
                }
            }
            _ => return None,
        };
        self.commands.queue.push(cmd);
        Some(1)
    }
}

//跨边界文本均由调用方管理，只保留已经复制到宿主的内容。
pub(super) unsafe extern "C" fn request(ctx: *mut std::ffi::c_void, op: u32, a: Text<'_>, b: Text<'_>, n: i64) -> i64 {
    let host = unsafe { &mut *ctx.cast::<Host>() };
    let (Some(a), Some(b)) = (unsafe { a.read() }, unsafe { b.read() }) else { return INVALID };
    let result = host.handle(op, a, b, n);
    //任意一项支付或玩法操作未获批准，整组奖励、扣款和状态写入同时撤销。
    if matches!(op, DEV_CREATE | DEV_EDIT | DEV_RULE | SPAWN_UNIT | MAP_DEPART | MAP_RETURN | GEAR_PRIORITY | SET_EQUIPMENT_ROLE | FISH_TRAP_PLACE | TITLE_CREDIT | FESTIVAL_INVITE | PATROL_ROUTE | FIXTURE_STATE | NEED_ADD | WATER_DEVICE | WATER_PIPE | PLANTER_SELECT | FARM_MODIFIER | COMBAT_FOCUS | WORK_GOTO | WORK_MOVE | WORK_ABORT | CAST_SKILL | STATUS_APPLY | STATUS_REMOVE | COMP_ATTACH | COMP_REMOVE | COMP_SET | COMP_ADD | COMP_TEXT | TAKE | WORK_PRODUCT | CHANGE_GOLD | AWARD_XP | START_WORK | CANCEL_WORK | ENQUEUE_CRAFT | UNLOCK_RECIPE | UNLOCK_CROP | SPAWN_ENCOUNTER)
        && result != Some(1) { host.commands.rejected = true; }
    result.unwrap_or_else(|| {
        log::error!("{}", lang::trf("mods.host.invalid_original_command_parameters", &[format_args!("{}", host.ns), format_args!("{op}"), format_args!("{a}")]));
        INVALID
    })
}

//容量不足时仅返回所需长度，插件自行管理结果缓冲区。
pub(super) unsafe extern "C" fn read_text(ctx: *mut std::ffi::c_void, name: Text<'_>, dest: *mut u8, cap: usize) -> usize {
    let host = unsafe { &*ctx.cast::<Host>() };
    let Some(key) = (unsafe { name.read() }) else { return 0 };
    if let Some(field) = key.strip_prefix(':') {
        let Some(value) = host.view.text(field) else { return 0 };
        if !dest.is_null() && cap >= value.len() { unsafe { std::ptr::copy_nonoverlapping(value.as_ptr(), dest, value.len()) }; }
        return value.len();
    }
    let Some(key) = host.key(key) else { return 0 };
    let value = host.commands.queue.iter().rev().find_map(|c| match c {
        Command::Text(k, v) if *k == key => Some(v), _ => None,
    }).or_else(|| host.world.mod_state.text.get(&key));
    let Some(s) = value else { return 0; };
    if !dest.is_null() && cap >= s.len() { unsafe { std::ptr::copy_nonoverlapping(s.as_ptr(), dest, s.len()) }; }
    s.len()
}

impl Pending {
    //只有完工回调才有生产者，其他事件不能冒用工匠身份生成物品。
    pub fn start_products(&mut self, actor: u32) {
        self.products = Some((actor, Vec::new()));
    }

    //命令按处理器内的提交顺序结算，后续处理器能读取已经提交的状态。
    pub fn commit(self, w: &mut GameWorld, rt: &mut ModRuntime, owner: u8) -> bool {
        if self.rejected || self.step.as_ref().is_some_and(|s| !s.accepts(w)) { return false; }
        if let Some((ns, action, op)) = self.operation {
            let mixed = self.pull.is_some() || self.travel.is_some() || self.delivery.is_some()
                || !self.costs.is_empty() || self.gold.is_some() || !self.edits.is_empty() || !self.queue.is_empty();
            let result = if mixed {
                Err("创建或编辑动作不能与其它写操作混用".into())
            } else { w.apply_mod_operation(owner, &action, op) };
            let ok = result.is_ok();
            let (id, count, msg) = result.unwrap_or_else(|reason| (0, 0, reason));
            //保留每个城镇每个包最后一条回执，复用已有快照和差量同步。
            let prefix = format!("@operation:{owner}:{ns}");
            w.mod_counters.insert(format!("{prefix}:ok"), ok.into());
            w.mod_counters.insert(format!("{prefix}:id"), id.into());
            w.mod_counters.insert(format!("{prefix}:count"), count as i64);
            w.mod_counters.insert(format!("{prefix}:tick"), w.tick_count as i64);
            w.mod_state.text.insert(prefix, msg);
            return ok;
        }
        if let Some((id, kind, count)) = self.pull && !w.pull_storage(owner, id, kind, count) { return false; }
        //交货由原有委托逻辑统一扣料发奖，避免同批次再通过物资命令支用同一份库存。
        if let Some((id, submit)) = self.delivery {
            let ok = if submit { w.complete_active_quest(owner, id) } else { w.abandon_active_quest(owner, id) };
            if !ok { return false; }
        }
        if (!self.costs.is_empty() || self.gold.is_some()) && !w.settle_mod_cost(owner, &self.costs, self.gold) {
            log::error!("{}", lang::tr("mods.host.material_insufficient_time_mod_settlement"));
            return false;
        }
        if let Some(travel) = self.travel { w.apply_travel(travel); }
        if !self.edits.is_empty() { w.apply_mod_components(owner, self.edits); }
        if let Some(step) = self.step { step.commit(w, owner); }
        if let Some((actor, extra)) = self.products {
            w.make_mod_products(owner, actor, &extra);
        }
        for cmd in self.queue {
            match cmd {
                Command::WaterDevice(ns, id, mode) => w.set_water_device(owner, &ns, id, mode),
                Command::WaterPipe(ns, id, axis, len) => w.set_water_pipe(owner, &ns, id, axis, len),
                Command::Planter(id, choice) => {
                    w.configure_planter(owner, id, sh_sim::planters::PlanterOrder::Select(choice));
                }
                Command::FixtureState(id, state) => w.set_fixture_state(owner, id, state),
                Command::Pasture(zone_id, sub_opt) => w.apply_player_command(owner, PlayerCommand::SetZoneConfig {
                    zone_kind: 2, zone_id, sub_opt, mask: 0, crop_key: None, delete: false,
                }),
                Command::FarmModifier(ns, id, rate) => w.set_farm_modifier(owner, id, ns, rate),
                Command::Number(key, n) => { w.mod_counters.insert(key, n); }
                Command::Text(key, text) => { w.mod_state.text.insert(key, text); }
                Command::Timer(due, id) => w.mod_state.timers.entry(due).or_default().push(id),
                Command::CancelTimer(id, actor, text) => w.mod_state.timers.retain(|_, list| {
                    list.retain(|t| t.id != id || t.owner != owner || t.actor != actor || (!text.is_empty() && t.text != text));
                    !list.is_empty()
                }),
                Command::Focus(id, order) => w.set_combat_focus(id, order),
                Command::Machine(id, enabled) => w.set_machine_enabled(owner, id, enabled),
                Command::MachineRecipe(id, recipe) => w.set_machine_recipe(owner, id, recipe),
                Command::Merchant(key, target) => {
                    if w.invite_merchant(owner, &key, target).is_none() {
                        log::warn!("{}", lang::trf("mods.host.businessman_visit_conditions_have_changed", &[format_args!("{key}")]));
                    }
                }
                Command::Crop(key) => { w.unlock_crop_for(owner, &key); }
                Command::Encounter(entity, cell, title) => w.spawn_encounter(owner, cell.into(), &entity, title.as_deref()),
                Command::Delivery(key) => {
                    if w.start_mod_delivery(owner, &key).is_none() {
                        log::warn!("{}", lang::trf("mods.host.quest_access_conditions_have_changed", &[format_args!("{key}")]));
                    }
                }
                Command::Cast(id, slot, target) => {
                    if !w.perform_mod_skill(owner, id, slot, target) {
                        log::warn!("{}", lang::trf("mods.host.citizens_skill_targets_conditions_have", &[format_args!("{id}")]));
                    }
                }
                Command::Status(source, target, slot, remove) => w.set_mod_status(owner, source, target, slot, remove),
                Command::Experience(id, amount) => w.mod_experience(owner, id, amount),
                Command::Need(id, slot, delta) => w.change_mod_need(owner, id, slot, delta),
                Command::GearPriority(id, item, value) => w.set_gear_priority(owner, id, item, value),
                Command::EquipmentRole(id, role) => w.set_equipment_role(owner, id, role),
                Command::PatrolRoute(party, route) => w.set_patrol_route(owner, party, route),
                Command::FishTrap(actor, key, point) => {
                    if !w.place_fish_trap(owner, actor, key, &point) { return false; }
                }
                Command::Festival(key) => {
                    if !w.invite_festival(owner, &key) { return false; }
                }
                Command::Title(actor, stat, amount) => {
                    if !w.credit_title(owner, actor, &stat, amount) { return false; }
                }
                Command::Work(id, slot, cancel, station) => w.set_mod_work(owner, id, slot, cancel, station),
                Command::Craft(job, recipe_id, count) => w.apply_player_command(owner, PlayerCommand::EnqueueCraft {
                    job_idx: job.index(), recipe_id, count, maintain: false, front: false,
                }),
                Command::Learn(id) => { w.unlock_recipe_for(owner, &id); }
                Command::Label(line) => w.push_label(line),
                Command::Notify(title, body) => {
                    if rt.toasts.len() == 32 { rt.toasts.remove(0); }
                    rt.toasts.push(ModToast { title, body, remaining_secs: 5.5 });
                }
                Command::Bulletin(title, body, recipient, duration) => {
                    w.push_bulletin(BulletinKind::Info, title, body, None, vec![]);
                    w.bulletins[0].recipient = recipient;
                    w.bulletins[0].expires_at = duration.map(|seconds| w.sim_time + f32::from(seconds));
                }
                Command::Drop(id, count) => w.mod_supplies(owner, id, count),
                Command::Season(s) => w.set_season(s),
                Command::Citizen(name, role) => if w.spawn_single_citizen(owner, name, role).is_none() {
                    log::error!("{}", lang::tr("mods.host.native_model_team_requested_recruit"));
                },
                Command::Camp(kind, name) => if w.spawn_enemy_camp(owner, kind, &name, 46.0).is_none() {
                    log::error!("{}", lang::tr("mods.host.site_requested_prototype_team_map"));
                },
                Command::Gong => w.ring_orc_titan_gong(owner),
            }
        }
        true
    }
}

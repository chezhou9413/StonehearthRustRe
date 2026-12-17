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
    pub commands: Pending,
}

#[derive(Default)]
pub(super) struct Pending {
    queue: Vec<Command>,
    costs: Vec<(ResourceId, u32)>,
    edits: sh_sim::mod_components::Edits,
    products: Option<(u32, Vec<(ResourceId, u32)>)>,
    pub step: Option<super::steps::Transition>,
    gold: Option<u32>,
    rejected: bool,
}

enum Command {
    Number(String, i64), Text(String, String), Notify(String, String), Bulletin(String, String, Option<u8>),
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
        Self { world, ns, owner, actor, view: super::Inspector::new(world, owner, ns), commands: Pending::default() }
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
            "ticks_per_second" => sh_sim::calendar::FIXED_TICK_DT.recip().round() as i64,
            "hostiles" => self.view.hostiles().len() as i64,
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
            "alert" => w.town(self.owner).town_alert.into(),
            "citizens" => w.citizens.len() as i64,
            "farms" => w.farm_zones.len() as i64,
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
        let cmd = match op {
            LOG => { log::info!("[{}] {a}", self.ns); return Some(1); }
            QUERY => return self.query(a, b),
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
                if source != 0 && !self.world.citizens.iter().any(|c| c.owner == self.owner && c.id == source) { return Some(0); }
                if self.view.citizen().is_some_and(|c| c.is_incapacitated() || c.hp <= 0.0) { return Some(0); }
                Command::Status(source, target, self.view.status_slot(a, true)?, op == STATUS_REMOVE)
            }
            SKILL_STATUS | SKILL_WAIT | STATUS_STACKS | STATUS_WAIT
            | AUTO_STATUS | AUTO_PRIORITY | AUTO_WAIT | COMP_HAS | COMP_GET
            | SELECT | SELECT_NTH | FIELD | CAN_WORK | WORK_STATUS => return self.view.request(op, a, b, n),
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
            NOTIFY => Command::Notify(a.into(), b.into()),
            BULLETIN | TOWN_BULLETIN => Command::Bulletin(a.into(), b.into(), (op == TOWN_BULLETIN).then_some(self.owner)),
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
    if matches!(op, COMBAT_FOCUS | WORK_GOTO | WORK_MOVE | WORK_ABORT | CAST_SKILL | STATUS_APPLY | STATUS_REMOVE | COMP_ATTACH | COMP_REMOVE | COMP_SET | COMP_ADD | COMP_TEXT | TAKE | WORK_PRODUCT | CHANGE_GOLD | AWARD_XP | START_WORK | CANCEL_WORK | ENQUEUE_CRAFT | UNLOCK_RECIPE)
        && result != Some(1) { host.commands.rejected = true; }
    result.unwrap_or_else(|| {
        log::error!("[{}] 无效原生命令 {op}，参数 {a}", host.ns);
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
        if (!self.costs.is_empty() || self.gold.is_some()) && !w.settle_mod_cost(owner, &self.costs, self.gold) {
            log::error!("模组结算时物资不足，已放弃本次提交");
            return false;
        }
        if !self.edits.is_empty() { w.apply_mod_components(owner, self.edits); }
        if let Some(step) = self.step { step.commit(w, owner); }
        if let Some((actor, extra)) = self.products {
            w.make_mod_products(owner, actor, &extra);
        }
        for cmd in self.queue {
            match cmd {
                Command::Number(key, n) => { w.mod_counters.insert(key, n); }
                Command::Text(key, text) => { w.mod_state.text.insert(key, text); }
                Command::Timer(due, id) => w.mod_state.timers.entry(due).or_default().push(id),
                Command::CancelTimer(id, actor, text) => w.mod_state.timers.retain(|_, list| {
                    list.retain(|t| t.id != id || t.owner != owner || t.actor != actor || (!text.is_empty() && t.text != text));
                    !list.is_empty()
                }),
                Command::Focus(id, order) => w.set_combat_focus(id, order),
                Command::Cast(id, slot, target) => {
                    if !w.perform_mod_skill(owner, id, slot, target) {
                        log::warn!("居民 {id} 的技能目标或施放条件已经改变，跳过这次施放");
                    }
                }
                Command::Status(source, target, slot, remove) => w.set_mod_status(owner, source, target, slot, remove),
                Command::Experience(id, amount) => w.mod_experience(owner, id, amount),
                Command::Work(id, slot, cancel, station) => w.set_mod_work(owner, id, slot, cancel, station),
                Command::Craft(job, recipe_id, count) => w.apply_player_command(owner, PlayerCommand::EnqueueCraft {
                    job_idx: job.index(), recipe_id, count, maintain: false,
                }),
                Command::Learn(id) => { w.unlock_recipe_for(owner, &id); }
                Command::Notify(title, body) => {
                    if rt.toasts.len() == 32 { rt.toasts.remove(0); }
                    rt.toasts.push(ModToast { title, body, remaining_secs: 5.5 });
                }
                Command::Bulletin(title, body, recipient) => {
                    w.push_bulletin(BulletinKind::Info, title, body, None, vec![]);
                    w.bulletins[0].recipient = recipient;
                }
                Command::Drop(id, count) => w.mod_supplies(owner, id, count),
                Command::Season(s) => w.set_season(s),
                Command::Citizen(name, role) => if w.spawn_single_citizen(name, role).is_none() {
                    log::error!("原生模组请求招募居民，营地没有可用落点");
                },
                Command::Camp(kind, name) => if w.spawn_enemy_camp(kind, &name, 46.0).is_none() {
                    log::error!("原生模组请求生成营地，地图没有可用落点");
                },
                Command::Gong => w.ring_orc_titan_gong(),
            }
        }
        true
    }
}

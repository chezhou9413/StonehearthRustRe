use crate::ui::{ManagementPanel, ToolMode, UiActions, UiState};
use crate::ui_menu::{Command, activate};
use crate::ui_workshop::WorkshopTarget;
use glam::Vec3;
use sh_sim::{CitizenTask, GameWorld, PastureZone, ResourceId, TrappingZone};

//区域可定位工作人员或打开备料预览，确认后才会提交工单。
pub(super) enum Link {
    Staff,
    Stock,
    Locate(&'static str, Vec3),
    Worker(&'static str, Vec3, u32),
    Workshop(&'static str, WorkshopTarget),
    Feed(WorkshopTarget, u32),
}

impl Link {
    //按钮简短说明下一步会打开的内容。
    pub fn label(&self) -> &'static str {
        match self {
            Self::Staff => "查看居民与工作分配",
            Self::Stock => "查看城镇库存",
            Self::Feed(..) => "预览全城同类饲料备料",
            Self::Locate(label, _) | Self::Worker(label, ..) | Self::Workshop(label, _) => label,
        }
    }

    //保留区域选择，方便查看送达和生产进度。
    pub fn open(self, select: bool, world: &GameWorld, owner: u8, state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions) {
        actions.clicked_ui = true;
        match self {
            Self::Staff => {
                if !state.show_citizens_panel { activate(Command::Panel(ManagementPanel::Citizens), state, tool, actions); }
            }
            Self::Stock => {
                if !state.show_town_panel { activate(Command::Panel(ManagementPanel::Town), state, tool, actions); }
                state.town_tab = 1;
                state.town_inv_filter = 0;
                state.town_inv_search.clear();
            }
            Self::Worker(_, pos, id) => {
                actions.focus_pos = Some(pos);
                actions.small_click = true;
                if select { actions.select_target = Some(crate::ui::SelectedTarget::Citizen(id)); }
            }
            Self::Locate(_, pos) => {
                actions.focus_pos = Some(pos);
                actions.small_click = true;
            }
            Self::Workshop(_, target) => {
                state.inspect_cost(target);
                actions.submenu_select = true;
            }
            Self::Feed(target, pasture_id) => {
                state.inspect_feed(world, owner, target, pasture_id);
                actions.submenu_select = true;
            }
        }
    }
}

//优先打开本城已有的饲料订单，副产物按实际净产量换算批数。
fn feed_order(world: &GameWorld, p: &PastureZone, feed: ResourceId, bags: u32) -> Option<Link> {
    let owner = p.owner;
    let link = |label, target| {
        if bags > 0 { Link::Feed(target, p.id) } else { Link::Workshop(label, target) }
    };
    if let Some(target) = WorkshopTarget::existing(world, owner, |r| r.net_output(feed) > 0) {
        return Some(link("查看饲料工单", target));
    }
    let rec = world.workshop_producers(owner, feed).filter(|r| r.net_output(feed) > 0)
        .min_by_key(|r| {
            let (staff, level) = world.job_staff_stats(owner, r.job);
            (staff == 0 || level < r.min_level, r.min_level, std::cmp::Reverse(r.net_output(feed)))
        })?;
    Some(link("查看饲料配方", WorkshopTarget::product(rec, feed, bags.max(1))))
}

//同一块区域短时共用通路诊断，实际派工不依赖界面缓存。
fn cached<T: Copy + Send + Sync + 'static>(ctx: &egui::Context, world: &GameWorld, key: egui::Id,
                                           check: impl FnOnce() -> T) -> T {
    let now = ctx.input(|i| i.time);
    if let Some((at, tick, value)) = ctx.data(|d| d.get_temp::<(f64, u64, T)>(key))
        && tick <= world.tick_count && (0.0..0.5).contains(&(now - at)) {
        return value;
    }
    let value = check();
    ctx.data_mut(|d| d.insert_temp(key, (now, world.tick_count, value)));
    value
}

//饲料堆按份，工坊和库存按袋。只把已经领取或正在领取的本栏任务计为在途。
pub(super) fn feeding(ctx: &egui::Context, world: &GameWorld, p: &PastureZone) -> (String, Option<Link>) {
    let Some(def) = p.definition(&world.resources) else { return ("选择畜种可查看饲料需求".into(), None) };
    let Some(feed) = def.feed_resource else { return ("没有可用的饲料定义".into(), None) };
    let name = &world.resources.get(feed).display_name;
    if let Some((worker, task)) = world.citizens.iter().filter(|c| c.owner == p.owner).find_map(|c| match c.task {
        CitizenTask::AnimalWork(w) if w.fetching_feed_for(p.id) => Some((c, "领料中")),
        CitizenTask::TendPasture { pasture_id, .. } if pasture_id == p.id => Some((c, "送料中")),
        _ => None,
    }) {
        let step = worker.animal_progress(world).map_or_else(String::new, |p| format!(" {:.0}%", p * 100.0));
        return (format!("{name} · {}{task}{step}", worker.name), Some(Link::Worker("定位牧羊人", worker.pos, worker.id)));
    }
    let town = world.town(p.owner);
    let animals = world.livestock.iter().filter(|a| a.pasture_id == p.id);
    let waiting = animals.clone().filter(|a| p.waiting_for_feed(a, &world.resources));
    let hungry = waiting.clone().count() as u32;
    let key = egui::Id::new(("pasture_feed", world.world_seed, p.owner, p.id, feed, p.feed_piles.len(), p.feed_portions(),
        hungry, town.town_alert, town.work_enabled.job));
    let access = cached(ctx, world, key, || world.feed_access(p, feed));
    if let Some(pos) = access.blocked_animal.filter(|_| access.workers > 0) {
        return ("牧羊人到不了缺料的牲畜身边".into(), Some(Link::Locate("定位被隔开的牲畜", pos)));
    }
    if town.town_alert { return ("城镇警戒中，牧羊人暂停接单".into(), None); }
    if !town.work_enabled.job || access.workers == 0 {
        return ("没有可接单的牧羊人，请检查职业和工作开关".into(), Some(Link::Staff));
    }
    let stock = access.stock;
    if access.needs_delivery && access.reachable == 0 && stock > 0 {
        let center = |cell: glam::IVec3| cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
        if let Some(cell) = access.retry {
            return (format!("{name} · 取料寻路失败，稍后重试"), Some(Link::Locate("定位取料点", center(cell))));
        }
        if let Some(cell) = access.blocked_supply {
            return (format!("{name} · 有 {stock} 袋，暂无可达货源"), Some(Link::Locate("定位被隔开的饲料", center(cell))));
        }
    }
    let bags = access.town_bags.saturating_sub(stock);
    if bags > 0 {
        let link = feed_order(world, p, feed, bags);
        let hint = if link.is_some() { "" } else { " · 本城暂无配方" };
        return (format!("{name} · 全城待供 {} 袋 · 可领 {stock} 袋{hint}", access.town_bags), link.or(Some(Link::Stock)));
    }
    if let Some(c) = world.citizens.iter().find(|c| c.owner == p.owner
        && matches!(c.task, CitizenTask::AnimalWork(w) if w.pasture_id() == p.id)) {
        let step = c.animal_progress(world).map_or_else(String::new, |p| format!(" {:.0}%", p * 100.0));
        return (format!("{} · {}{step}", c.name, c.status_text(&world.resources)),
            Some(Link::Worker("定位牧羊人", c.pos, c.id)));
    }
    let status = if access.reachable < stock { format!("{name} · 可送达 {} / {stock} 袋", access.reachable) }
        else { format!("{name} · 可领 {stock} 袋 · 每袋 {} 份", def.feed_servings) };
    let focus = if let Some(a) = animals.clone().find(|a| a.stray || a.following()) {
        Some(Link::Locate("定位栏外牲畜", Vec3::from_array(a.pos)))
    } else if let Some(a) = waiting.min_by(|a, b| a.calories.total_cmp(&b.calories)) {
        Some(Link::Locate("定位最饿的牲畜", Vec3::from_array(a.pos)))
    } else if let Some(a) = animals.clone().find(|a| a.wool_ready(&world.resources)) {
        Some(Link::Locate("定位待剪毛的绵羊", Vec3::from_array(a.pos)))
    } else if let Some(f) = p.feed_piles.first() {
        Some(Link::Locate("定位饲料堆", f.cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5)))
    } else if stock == 0 && animals.count() > 0 {
        feed_order(world, p, feed, 0)
    } else { None };
    (status, focus)
}

//按在途巡查、城镇状态、可达性、满仓和倒计时顺序给出巡查提示。
pub(super) fn patrol(ctx: &egui::Context, world: &GameWorld, z: &TrappingZone, catches: usize) -> (String, Option<Link>) {
    use sh_sim::PatrolAccess;
    let Some(kind) = z.target else { return ("选择目标后开始巡查".into(), None) };
    if let Some(c) = world.citizens.iter().find(|c| c.owner == z.owner
        && matches!(c.task, CitizenTask::TrapPatrol { zone_id, .. } if zone_id == z.id)) {
        let text = if let Some(progress) = c.animal_progress(world) {
            let action = if !z.surveyed { "勘察" }
                else if z.trap_timer <= 0.0 && !z.traps.is_empty() { "巡查" } else { "布设" };
            format!("{} 正在{action} · {:.0}%", c.name, 100.0 * progress)
        } else { format!("{} 正在赶往目标", c.name) };
        return (text, Some(Link::Worker("定位捕兽者", c.pos, c.id)));
    }
    let town = world.town(z.owner);
    if town.town_alert {
        return ("城镇警戒中，巡查已暂停".into(), None);
    }
    if !town.work_enabled.job {
        return ("职业工作已暂停，捕兽者不会巡查".into(), Some(Link::Staff));
    }
    let center = |cell: glam::IVec3| cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
    let link = z.traps.iter().find(|t| t.caught.is_some())
        .map(|t| Link::Locate("定位已捕获的猎物", center(t.cell)));
    let full = town.inventory_full();
    let key = egui::Id::new(("patrol", world.world_seed, z.owner, z.id, kind as u8, z.traps.len(),
        z.trap_timer <= 0.0, z.surveyed, z.pending_trap, catches, full));
    let access = cached(ctx, world, key, || world.patrol_access(z));
    match access {
        PatrolAccess::NoWorker => {
            return ("没有可接单的捕兽者，请检查职业和工作开关".into(), Some(Link::Staff));
        }
        PatrolAccess::NoRoute(cell) => {
            return ("所有捕兽者都无法到达目标".into(), Some(Link::Locate("定位不通位置", center(cell))));
        }
        PatrolAccess::Retry(cell) => {
            return ("寻路受阻，稍后重试巡查".into(), Some(Link::Locate("定位受阻位置", center(cell))));
        }
        PatrolAccess::InventoryFull => return ("仓库已满，腾出空间后继续收夹".into(), Some(Link::Stock)),
        PatrolAccess::Waiting => {}
        PatrolAccess::NoSpace => {
            let status = if z.trap_timer > 0.0 {
                format!("暂无可用位置，{:.1} 小时后复查", z.trap_timer)
            } else {
                "区域内暂无可用布设位置".into()
            };
            return (status, link);
        }
        PatrolAccess::Ready => {}
    }
    if let Some(p) = z.pending_trap {
        return ("等待捕兽者布设猎夹".into(), Some(Link::Locate("定位布设位置", center(p))));
    }
    if z.armed_traps > 0 && z.trap_timer > 0.0
        && let Some(p) = cached(ctx, world, key.with("traffic"), ||
            z.traps.iter().find(|t| t.armed && world.trap_threatened(t.cell)).map(|t| t.cell)) {
        let distance = world.trapping_rules().threat_distance;
        return (format!("猎夹附近 {distance} 格内有人员活动，可能惊走猎物"), Some(Link::Locate("定位受干扰的猎夹", center(p))));
    }
    let status = if z.traps.is_empty() && z.trap_timer > 0.0 {
        format!("暂无可用位置，{:.1} 小时后复查", z.trap_timer)
    } else if z.trap_timer > 0.0 {
        format!("约 {:.1} 小时后巡查", z.trap_timer)
    } else if !z.surveyed { "等待捕兽者勘察".into() }
    else if z.traps.is_empty() { "等待布设".into() }
    else { "已到巡查时间，等待捕兽者到达".into() };
    (status, link)
}

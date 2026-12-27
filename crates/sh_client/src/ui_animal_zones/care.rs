use sh_assets::i18n as lang;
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
            Self::Staff => lang::tr("ui.animal_zones.checking_hearthlings_job_assignments"),
            Self::Stock => lang::tr("ui.animal_zones.check_town_inventory"),
            Self::Feed(..) => lang::tr("ui.animal_zones.preview_city_s_own_kind"),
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
        return Some(link(lang::tr("ui.animal_zones.check_feed_bill"), target));
    }
    let rec = world.workshop_producers(owner, feed).filter(|r| r.net_output(feed) > 0)
        .min_by_key(|r| {
            let (staff, level) = world.job_staff_stats(owner, r.job);
            (staff == 0 || level < r.min_level, r.min_level, std::cmp::Reverse(r.net_output(feed)))
        })?;
    Some(link(lang::tr("ui.animal_zones.view_feed_formulations"), WorkshopTarget::product(rec, feed, bags.max(1))))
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
    let Some(def) = p.definition(&world.resources) else { return (lang::tr("ui.animal_zones.select_animal_see_feed_needs").into(), None) };
    let Some(feed) = def.feed_resource else { return (lang::tr("ui.animal_zones.feed_definition_available").into(), None) };
    if let Some((worker, kind, task)) = world.citizens.iter().filter(|c| c.owner == p.owner).find_map(|c| match c.task {
        CitizenTask::AnimalWork(w) if w.fetching_feed_for(p.id) => Some((c, w.feed_pickup()?.0, lang::tr("ui.animal_zones.lead"))),
        CitizenTask::TendPasture { pasture_id, .. } if pasture_id == p.id => Some((c, c.carrying?, lang::tr("ui.animal_zones.delivery"))),
        _ => None,
    }) {
        let name = &world.resources.get(kind).display_name;
        let step = worker.animal_progress(world).map_or_else(String::new, |p| format!(" {:.0}%", p * 100.0));
        return (format!("{name} · {}{task}{step}", worker.name), Some(Link::Worker(lang::tr("ui.animal_zones.find_shepherd"), worker.pos, worker.id)));
    }
    let town = world.town(p.owner);
    let animals = world.livestock.iter().filter(|a| a.pasture_id == p.id);
    let waiting = animals.clone().filter(|a| p.waiting_for_feed(a, &world.resources));
    let hungry = waiting.clone().count() as u32;
    let key = egui::Id::new(("pasture_feed", world.world_seed, p.owner, p.id, feed, p.feed_piles.len(), p.feed_portions(),
        hungry, town.town_alert, town.work_enabled.job));
    let access = cached(ctx, world, key, || world.feed_access(p, feed));
    let name = if def.feeds.len() > 1 { lang::tr("ui.animal_zones.compatible_feed") }
        else { &world.resources.get(feed).display_name };
    if hungry != 0 && !access.needs_delivery && let Some(animal) = waiting.clone().next() {
        return (lang::trf("ui.animal_zones.grazing", &[format_args!("{}", p.feed_portions())]),
            Some(Link::Locate(lang::tr("ui.animal_zones.we_ll_locate_hungry_animals"), Vec3::from_array(animal.pos))));
    }
    if let Some(pos) = access.blocked_animal.filter(|_| access.workers > 0) {
        return (lang::tr("ui.animal_zones.shepherds_t_reach_animals_missing").into(), Some(Link::Locate(lang::tr("ui.animal_zones.we_ll_locate_isolated_animals"), pos)));
    }
    if town.town_alert { return (lang::tr("ui.animal_zones.shepherds_suspending_their_orders").into(), None); }
    if !town.work_enabled.job || access.workers == 0 {
        return (lang::tr("ui.animal_zones.shepherds_take_order_check_professional").into(), Some(Link::Staff));
    }
    let stock = access.stock;
    if access.needs_delivery && access.reachable == 0 && stock > 0 {
        let center = |cell: glam::IVec3| cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
        if let Some(cell) = access.retry {
            return (lang::trf("ui.animal_zones.we_ll_try_again_later_2", &[format_args!("{name}")]), Some(Link::Locate(lang::tr("ui.animal_zones.position_material_points"), center(cell))));
        }
        if let Some(cell) = access.blocked_supply {
            return (lang::trf("ui.animal_zones.yes_bag_we_t_reach", &[format_args!("{name}"), format_args!("{stock}")]), Some(Link::Locate(lang::tr("ui.animal_zones.we_ll_locate_cut_feed"), center(cell))));
        }
    }
    let bags = access.town_bags.saturating_sub(stock);
    if bags > 0 {
        let link = feed_order(world, p, feed, bags);
        let hint = if link.is_some() { "" } else { lang::tr("ui.animal_zones.city_recipe") };
        return (lang::trf("ui.animal_zones.whole_city_s_waiting_bag", &[format_args!("{name}"),
                            format_args!("{}", access.town_bags),
                            format_args!("{stock}"),
                            format_args!("{hint}")]), link.or(Some(Link::Stock)));
    }
    if let Some(c) = world.citizens.iter().find(|c| c.owner == p.owner
        && matches!(c.task, CitizenTask::AnimalWork(w) if w.pasture_id() == p.id)) {
        let step = c.animal_progress(world).map_or_else(String::new, |p| format!(" {:.0}%", p * 100.0));
        return (format!("{} · {}{step}", c.name, c.status_text(&world.resources)),
            Some(Link::Worker(lang::tr("ui.animal_zones.find_shepherd"), c.pos, c.id)));
    }
    let status = if access.reachable < stock { lang::trf("ui.animal_zones.serviceable_bag", &[format_args!("{name}"), format_args!("{}", access.reachable), format_args!("{stock}")]) }
        else { lang::trf("ui.animal_zones.accessible_bag_every_bag_grandpa", &[format_args!("{name}"), format_args!("{stock}"), format_args!("{}", access.stock_portions)]) };
    let focus = if let Some(a) = animals.clone().find(|a| a.stray || a.following()) {
        Some(Link::Locate(lang::tr("ui.animal_zones.livestock_outside_locator"), Vec3::from_array(a.pos)))
    } else if let Some(a) = waiting.min_by(|a, b| a.calories.total_cmp(&b.calories)) {
        Some(Link::Locate(lang::tr("ui.animal_zones.we_ll_locate_hungry_animals"), Vec3::from_array(a.pos)))
    } else if let Some(a) = animals.clone().find(|a| a.wool_ready(&world.resources)) {
        Some(Link::Locate(lang::tr("ui.animal_zones.we_ll_locate_sheep_s"), Vec3::from_array(a.pos)))
    } else if let Some(f) = p.feed_piles.first() {
        Some(Link::Locate(lang::tr("ui.animal_zones.position_feed_piles"), f.cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5)))
    } else if stock == 0 && animals.count() > 0 {
        feed_order(world, p, feed, 0)
    } else { None };
    (status, focus)
}

//按在途巡查、城镇状态、可达性、满仓和倒计时顺序给出巡查提示。
pub(super) fn patrol(ctx: &egui::Context, world: &GameWorld, z: &TrappingZone, catches: usize) -> (String, Option<Link>) {
    use sh_sim::PatrolAccess;
    let Some(kind) = z.target else { return (lang::tr("ui.animal_zones.we_ll_have_check_after").into(), None) };
    if let Some(c) = world.citizens.iter().find(|c| c.owner == z.owner
        && matches!(c.task, CitizenTask::TrapPatrol { zone_id, .. } if zone_id == z.id)) {
        let text = if let Some(progress) = c.animal_progress(world) {
            let action = if !z.surveyed { lang::tr("ui.animal_zones.survey") }
                else if z.trap_timer <= 0.0 && !z.traps.is_empty() { lang::tr("ui.animal_zones.patrol") } else { lang::tr("ui.animal_zones.built") };
            lang::trf("ui.animal_zones.process", &[format_args!("{}", c.name), format_args!("{action}"), format_args!("{:.0}", 100.0 * progress)])
        } else { lang::trf("ui.animal_zones.we_re_our_way_target", &[format_args!("{}", c.name)]) };
        return (text, Some(Link::Worker(lang::tr("ui.animal_zones.find_trapper"), c.pos, c.id)));
    }
    let town = world.town(z.owner);
    if town.town_alert {
        return (lang::tr("ui.animal_zones.patrol_suspended").into(), None);
    }
    if !town.work_enabled.job {
        return (lang::tr("ui.animal_zones.professional_work_suspended_hunters_won").into(), Some(Link::Staff));
    }
    let center = |cell: glam::IVec3| cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
    let link = z.traps.iter().find(|t| t.caught.is_some())
        .map(|t| Link::Locate(lang::tr("ui.animal_zones.we_ll_locate_prey"), center(t.cell)));
    let full = town.inventory_full();
    let key = egui::Id::new(("patrol", world.world_seed, z.owner, z.id, kind as u8, z.traps.len(),
        z.trap_timer <= 0.0, z.surveyed, z.pending_trap, catches, full));
    let access = cached(ctx, world, key, || world.patrol_access(z));
    match access {
        PatrolAccess::NoWorker => {
            return (lang::tr("ui.animal_zones.s_catcher_order_check_professional").into(), Some(Link::Staff));
        }
        PatrolAccess::NoRoute(cell) => {
            return (lang::tr("ui.animal_zones.none_hunters_have_able_reach").into(), Some(Link::Locate(lang::tr("ui.animal_zones.we_t_locate_him"), center(cell))));
        }
        PatrolAccess::Retry(cell) => {
            return (lang::tr("ui.animal_zones.we_ll_try_again_later").into(), Some(Link::Locate(lang::tr("ui.animal_zones.positioning_blocked"), center(cell))));
        }
        PatrolAccess::InventoryFull => return (lang::tr("ui.animal_zones.warehouse_s_full_we_ll").into(), Some(Link::Stock)),
        PatrolAccess::NoSpace => {
            let status = if z.trap_timer > 0.0 {
                lang::trf("ui.animal_zones.position_available_now_review_hours", &[format_args!("{:.1}", z.trap_timer)])
            } else {
                lang::tr("ui.animal_zones.available_location_area").into()
            };
            return (status, link);
        }
        PatrolAccess::Waiting | PatrolAccess::Ready => {}
    }
    if let Some(p) = z.pending_trap {
        return (lang::tr("ui.animal_zones.waiting_catcher_lay_out_trap").into(), Some(Link::Locate(lang::tr("ui.animal_zones.positioning_layout"), center(p))));
    }
    if z.armed_traps > 0 && z.trap_timer > 0.0
        && let Some(p) = cached(ctx, world, key.with("traffic"), ||
            z.traps.iter().find(|t| t.armed && world.trap_threatened(t.cell)).map(|t| t.cell)) {
        let distance = world.trapping_rules().threat_distance;
        return (lang::trf("ui.animal_zones.s_near_trap_s_activity", &[format_args!("{distance}")]), Some(Link::Locate(lang::tr("ui.animal_zones.we_ll_locate_jamming_hunts"), center(p))));
    }
    let status = if z.traps.is_empty() && z.trap_timer > 0.0 {
        lang::trf("ui.animal_zones.position_available_now_review_hours", &[format_args!("{:.1}", z.trap_timer)])
    } else if z.trap_timer > 0.0 {
        lang::trf("ui.animal_zones.approximately_we_ll_patrol_hour", &[format_args!("{:.1}", z.trap_timer)])
    } else if !z.surveyed { lang::tr("ui.animal_zones.waiting_catcher_investigate").into() }
    else if z.traps.is_empty() { lang::tr("ui.animal_zones.waiting_emplacement").into() }
    else { lang::tr("ui.animal_zones.we_re_patrol_waiting_catcher").into() };
    (status, link)
}

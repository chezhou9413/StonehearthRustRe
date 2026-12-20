use sh_assets::i18n as lang;
use super::*;
use std::cell::OnceCell;

//居民表会话态，保存检索、筛选、排序与防跳行锚点。
#[derive(Clone, Default)]
pub(super) struct RosterViewState {
    pub(super) query: String,
    pub(super) idle_only: bool,
    pub(super) column: usize,
    pub(super) reverse: bool,
    pub(super) last_owner: Option<u8>,
    //按显示顺序记录居民编号和筛选后的行下标，每帧先核对下标是否仍指向本人。
    pub(super) order: Vec<(u32, usize)>,
    pub(super) top_anchor: Option<(u32, f32)>,
    pub(super) pointer_anchor: Option<(u32, f32)>,
    pub(super) last_scroll_y: f32,
    pub(super) pending_reposition: bool,
}

//同城同职业只翻译一次。活动和权限只在检索、对应列排序或绘制可见行时求值。
pub(super) struct RowEntry<'a> {
    pub(super) citizen: &'a Citizen,
    label: &'a OnceCell<String>,
    activity: OnceCell<String>,
    options: OnceCell<[bool; 4]>,
}

impl<'a> RowEntry<'a> {
    //仅在本帧内复用，换工作、受伤或调整分工后立即反映最新状态。
    pub(super) fn new(citizen: &'a Citizen, label: &'a OnceCell<String>) -> Self {
        Self { citizen, label, activity: OnceCell::new(), options: OnceCell::new() }
    }

    //职业名遵循当前语言和本城王国的扩展职业定义。
    fn job(&self, world: &GameWorld) -> &str {
        self.label.get_or_init(|| world.job_label(self.citizen))
    }

    //检索和排序复用实际绘制的活动文案。
    pub(super) fn activity(&self, world: &GameWorld) -> &str {
        self.activity.get_or_init(|| self.citizen.status_text(&world.resources))
    }

    //四项权限共用一次职业和外派检查。
    pub(super) fn options(&self, world: &GameWorld) -> &[bool; 4] {
        self.options.get_or_init(|| flags(self.citizen.work_options(world)))
    }
}

//未倒地且没有待运货物的空闲或围炉居民可随时接活。
pub(super) fn is_idle_or_standby(c: &Citizen) -> bool {
    !c.is_incapacitated()
        && c.carrying.is_none()
        && c.backpack.is_empty()
        && matches!(c.task, CitizenTask::Idle | CitizenTask::AdmireFire { .. })
}

//按本城居民姓名、职业和当前工作进行不区分大小写的关键词匹配。
pub(super) fn matches_query(entry: &RowEntry<'_>, world: &GameWorld, terms: &[String]) -> bool {
    if terms.is_empty() {
        return true;
    }
    let name = entry.citizen.name.to_lowercase();
    let job = entry.job(world).to_lowercase();
    let job_zh = entry.citizen.job.label();
    let activity = OnceCell::new();
    terms.iter().all(|term| {
        name.contains(term)
            || job.contains(term)
            || job_zh.contains(term)
            || activity.get_or_init(|| entry.activity(world).to_lowercase()).contains(term)
    })
}

//名单未变时沿用上一帧的行序。指针悬停期间冻结行序，新成员追加在末尾。
pub(super) fn update_order(entries: &[RowEntry<'_>], world: &GameWorld, view: &mut RosterViewState, hold: bool) -> bool {
    let order = &mut view.order;
    let same = order.len() == entries.len() && order.iter().all(|&(id, i)| entries[i].citizen.id == id);
    if !same {
        let mut rank = sh_sim::nav::FastIdMap::default();
        if hold { rank.extend(order.iter().enumerate().map(|(i, &(id, _))| (id, i))); }
        order.clear();
        order.extend(entries.iter().enumerate().map(|(i, e)| (e.citizen.id, i)));
        if hold { order.sort_by_key(|&(id, _)| rank.get(&id).copied().unwrap_or(usize::MAX)); }
    }
    if hold { return !same; }

    let column = view.column;
    let compare = |&(_, i): &(u32, usize), &(_, j): &(u32, usize)| {
        let (a, b) = (&entries[i], &entries[j]);
        let ca = a.citizen;
        let cb = b.citizen;
        let ord = match column {
            0 => a.job(world).cmp(b.job(world)),
            1 => ca.name.cmp(&cb.name),
            2 => ca.mind.cmp(&cb.mind),
            3 => ca.body.cmp(&cb.body),
            4 => ca.spirit.cmp(&cb.spirit),
            5 => ca.happiness.total_cmp(&cb.happiness),
            6 => a.activity(world).cmp(b.activity(world)),
            7 => employer(world, ca).0.cmp(employer(world, cb).0),
            _ => {
                let idx = column - 8;
                let fa = flags(ca.work_orders)[idx] && a.options(world)[idx];
                let fb = flags(cb.work_orders)[idx] && b.options(world)[idx];
                fa.cmp(&fb)
            }
        };
        let ord = ord.then_with(|| ca.name.cmp(&cb.name));
        let ord = if view.reverse { ord.reverse() } else { ord };
        ord.then_with(|| ca.id.cmp(&cb.id))
    };
    if same && order.is_sorted_by(|a, b| !compare(a, b).is_gt()) { return false; }
    order.sort_unstable_by(compare);
    true
}

//在过滤变更、手动排序或列表被动变动时计算目标滚动位置。
#[allow(clippy::too_many_arguments)]
pub(super) fn compute_scroll_target(
    ids_changed: bool,
    view: &RosterViewState,
    chosen_id: Option<u32>,
    viewport_h: f32,
    filter_changed: bool,
    sort_changed: bool,
    pointer_in_body: bool,
) -> Option<f32> {
    let max_scroll = (view.order.len() as f32 * ROW_H - viewport_h).max(0.0);
    if filter_changed {
        let row = chosen_id.and_then(|id| view.order.iter().position(|&(member, _)| member == id));
        return Some(
            row.map(|idx| (idx as f32 * ROW_H + ROW_H * 0.5 - viewport_h * 0.5).clamp(0.0, max_scroll))
                .unwrap_or(0.0),
        );
    }
    if sort_changed {
        return Some(0.0);
    }
    if !ids_changed {
        return None;
    }
    let anchor = if pointer_in_body { view.pointer_anchor.or(view.top_anchor) } else { view.top_anchor };
    if let Some((anchor_id, offset_in_view)) = anchor {
        if let Some(new_row) = view.order.iter().position(|&(id, _)| id == anchor_id) {
            if pointer_in_body || view.last_scroll_y > 0.5 {
                let desired = (new_row as f32 * ROW_H - offset_in_view).clamp(0.0, max_scroll);
                if (desired - view.last_scroll_y).abs() > 0.5 {
                    return Some(desired);
                }
            }
            return None;
        }
    }
    (view.last_scroll_y > max_scroll).then_some(max_scroll)
}

//顶部检索与空闲筛选条固定在表头之上，不遮挡表头、滚动条与页脚。
pub(super) fn draw_toolbar(
    ui: &mut Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    toolbar: Rect,
    idle_count: usize,
    view: &mut RosterViewState,
    actions: &mut UiActions,
) -> (bool, Rect) {
    skin::border(ui, tex, assets, "stonehearth/ui/root/css/images/gui/well2.png", toolbar, [7.0, 7.0, 7.0, 7.0]);
    let bar = toolbar.shrink2(vec2(10.0, 5.0));
    let count_rect = Rect::from_min_max(pos2((bar.right() - 210.0).max(bar.left()), bar.top()), bar.max);
    let left_rect = Rect::from_min_max(bar.min, pos2((count_rect.left() - 8.0).max(bar.left()), bar.bottom()));
    let mut changed = false;
    skin::region(ui, left_rect, |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (sr, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
            if let Some(ic) = tex.get_or_load_icon(ui.ctx(), assets, ICON_SEARCH) {
                skin::icon(ui, &ic, sr, Color32::WHITE);
            }
            let search_w = (left_rect.width() - 252.0).clamp(140.0, 320.0);
            if ui
                .push_id("roster_search_input", |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut view.query)
                            .hint_text(lang::tr("ui.jobs.retrieving_name_occupation_current_job"))
                            .desired_width(search_w),
                    )
                })
                .inner
                .changed()
            {
                changed = true;
            }
            let has_filter = !view.query.is_empty() || view.idle_only;
            let clear = ui
                .add_enabled_ui(has_filter, |ui| {
                    skin_button_variant(ui, tex, assets, lang::tr("ui.jobs.clear"), vec2(64.0, 30.0), SkinButtonStyle::Metal)
                })
                .inner
                .on_hover_text(lang::tr("ui.jobs.empty_search_words_free_filters"))
                .on_disabled_hover_text(lang::tr("ui.jobs.search_filter_currently_enabled"));
            if clear.clicked() {
                view.query.clear();
                view.idle_only = false;
                changed = true;
                actions.clicked_ui = true;
            }
            let idle_style = if view.idle_only { SkinButtonStyle::Gold } else { SkinButtonStyle::Metal };
            let idle_btn = skin_button_variant(ui, tex, assets, lang::tr("ui.jobs.just_watch_free_stand"), vec2(144.0, 30.0), idle_style)
                .on_hover_text(lang::trf("ui.jobs.show_only_those_hearthlings_city", &[format_args!("{idle_count}")]));
            if idle_btn.clicked() {
                view.idle_only = !view.idle_only;
                changed = true;
                actions.clicked_ui = true;
            }
        });
    });
    (changed, count_rect)
}

use super::*;

//居民表会话态，保存检索、筛选、排序与防跳行锚点。
#[derive(Clone, Default)]
pub(super) struct RosterViewState {
    pub(super) query: String,
    pub(super) idle_only: bool,
    pub(super) column: usize,
    pub(super) reverse: bool,
    pub(super) last_owner: Option<u8>,
    pub(super) displayed_ids: Vec<u32>,
    pub(super) top_anchor: Option<(u32, f32)>,
    pub(super) pointer_anchor: Option<(u32, f32)>,
    pub(super) last_scroll_y: f32,
    pub(super) pending_reposition: bool,
}

//单行缓存的本地化职业与当前活动文案，避免过滤、排序与绘制重复生成。
pub(super) struct RowEntry<'a> {
    pub(super) citizen: &'a Citizen,
    pub(super) options: [bool; 4],
    pub(super) job_label: String,
    pub(super) activity: String,
}

//未倒地且没有待运货物的空闲或围炉居民可随时接活。
pub(super) fn is_idle_or_standby(c: &Citizen) -> bool {
    !c.is_incapacitated()
        && c.carrying.is_none()
        && c.backpack.is_empty()
        && matches!(c.task, CitizenTask::Idle | CitizenTask::AdmireFire { .. })
}

//按本城居民姓名、职业和当前工作进行不区分大小写的关键词匹配。
pub(super) fn matches_query(entry: &RowEntry<'_>, terms: &[String]) -> bool {
    if terms.is_empty() {
        return true;
    }
    let name = entry.citizen.name.to_lowercase();
    let job = entry.job_label.to_lowercase();
    let job_zh = entry.citizen.job.label();
    let activity = entry.activity.to_lowercase();
    terms.iter().all(|term| {
        name.contains(term)
            || job.contains(term)
            || (job_zh != entry.job_label && job_zh.contains(term))
            || activity.contains(term)
    })
}

//按选定列排序，数值相同时固定以姓名和居民编号决出次序。
pub(super) fn sort(entries: &mut [RowEntry<'_>], world: &GameWorld, column: usize, reverse: bool) {
    entries.sort_by(|a, b| {
        let ca = a.citizen;
        let cb = b.citizen;
        let ord = match column {
            0 => a.job_label.cmp(&b.job_label),
            1 => ca.name.cmp(&cb.name),
            2 => ca.mind.cmp(&cb.mind),
            3 => ca.body.cmp(&cb.body),
            4 => ca.spirit.cmp(&cb.spirit),
            5 => ca.happiness.total_cmp(&cb.happiness),
            6 => a.activity.cmp(&b.activity),
            7 => employer(world, ca).0.cmp(employer(world, cb).0),
            _ => {
                let idx = column - 8;
                let fa = flags(ca.work_orders)[idx] && a.options[idx];
                let fb = flags(cb.work_orders)[idx] && b.options[idx];
                fa.cmp(&fb)
            }
        };
        let ord = ord.then_with(|| ca.name.cmp(&cb.name));
        let ord = if reverse { ord.reverse() } else { ord };
        ord.then_with(|| ca.id.cmp(&cb.id))
    });
}

//交互或弹窗打开期间保持已有行次序，新抵达居民追加在末尾，避免眼前点选滑向他人。
pub(super) fn keep_displayed_order(entries: &mut [RowEntry<'_>], displayed_ids: &[u32]) {
    let mut rank = HashMap::with_capacity(displayed_ids.len());
    for (idx, &id) in displayed_ids.iter().enumerate() {
        rank.insert(id, idx);
    }
    let tail = displayed_ids.len();
    entries.sort_by_key(|e| rank.get(&e.citizen.id).copied().unwrap_or(tail));
}

//在过滤变更、手动排序或列表被动变动时计算目标滚动位置。
#[allow(clippy::too_many_arguments)]
pub(super) fn compute_scroll_target(
    entries: &[RowEntry<'_>],
    view: &RosterViewState,
    chosen_id: Option<u32>,
    viewport_h: f32,
    filter_changed: bool,
    sort_changed: bool,
    pointer_in_body: bool,
) -> Option<f32> {
    let max_scroll = (entries.len() as f32 * ROW_H - viewport_h).max(0.0);
    if filter_changed {
        let row = chosen_id.and_then(|id| entries.iter().position(|e| e.citizen.id == id));
        return Some(
            row.map(|idx| (idx as f32 * ROW_H + ROW_H * 0.5 - viewport_h * 0.5).clamp(0.0, max_scroll))
                .unwrap_or(0.0),
        );
    }
    if sort_changed {
        return Some(0.0);
    }
    let ids_changed = view.displayed_ids.len() != entries.len()
        || view.displayed_ids.iter().zip(entries.iter()).any(|(&old, e)| old != e.citizen.id);
    if !ids_changed {
        return None;
    }
    let anchor = if pointer_in_body { view.pointer_anchor.or(view.top_anchor) } else { view.top_anchor };
    if let Some((anchor_id, offset_in_view)) = anchor {
        if let Some(new_row) = entries.iter().position(|e| e.citizen.id == anchor_id) {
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
                            .hint_text("检索姓名、职业或当前工作...")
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
                    skin_button_variant(ui, tex, assets, "清空", vec2(64.0, 30.0), SkinButtonStyle::Metal)
                })
                .inner
                .on_hover_text("清空检索词与空闲筛选")
                .on_disabled_hover_text("当前未启用检索或筛选");
            if clear.clicked() {
                view.query.clear();
                view.idle_only = false;
                changed = true;
                actions.clicked_ui = true;
            }
            let idle_style = if view.idle_only { SkinButtonStyle::Gold } else { SkinButtonStyle::Metal };
            let idle_btn = skin_button_variant(ui, tex, assets, "仅看空闲/待命", vec2(144.0, 30.0), idle_style)
                .on_hover_text(format!("仅显示当前空闲或待命的本城居民（当前 {idle_count} 人）"));
            if idle_btn.clicked() {
                view.idle_only = !view.idle_only;
                changed = true;
                actions.clicked_ui = true;
            }
        });
    });
    (changed, count_rect)
}

use egui::{Id, Rangef, ScrollArea, Sense, Ui, scroll_area::{ScrollBarVisibility, State}};
use crate::ui_build_templates::{PAPER_BLUE, PAPER_BORDER};

//滚动和换列会使上一帧的控件移位。只接受在本帧可见部分松开的点击，保留键盘激活。
pub(crate) fn clicked(response: &egui::Response) -> bool {
    response.clicked() && response.interact_pointer_pos().is_none_or(|p| response.interact_rect.contains(p))
}

//按下后滚动、改变窗口或调整界面缩放时，松开不能触发移到指针下的条目。
pub(crate) fn scrolled_since_press(ui: &Ui, scroll_top: f32) -> bool {
    //远征名册和物资栏等并列子区域共享稳定 ID，按实际控件隔离按下时的滚动位置。
    let key = ui.unique_id().with("list_press_scroll");
    let viewport = ui.ctx().layer_transform_to_global(ui.layer_id()).unwrap_or_default() * ui.clip_rect();
    let (pressed, down, released, wheel) = ui.input(|i| (
        i.pointer.primary_pressed() || i.pointer.button_pressed(egui::PointerButton::Secondary),
        i.pointer.primary_down() || i.pointer.secondary_down(),
        i.pointer.primary_released() || i.pointer.secondary_released(),
        i.raw_scroll_delta.y.abs() > 0.5,
    ));
    let state = if pressed {
        Some((scroll_top, viewport, wheel))
    } else if down || released {
        ui.data(|d| d.get_temp::<Option<(f32, egui::Rect, bool)>>(key))
            .flatten()
            .map(|(start, bounds, moved)| {
                let changed = bounds != viewport || (scroll_top - start).abs() > 0.5;
                (start, bounds, moved || wheel || changed)
            })
    } else {
        None
    };
    let moved = state.is_some_and(|(_, _, moved)| moved);
    ui.data_mut(|d| d.insert_temp(key, if down { state } else { None }));
    moved
}

//按下后列表发生滚动时忽略指针松开，保留键盘激活。
pub(crate) fn card_clicked(response: &egui::Response, scrolled: bool) -> bool {
    clicked(response)
        && (!scrolled || response.interact_pointer_pos().is_none())
}

//物品身份与所在行分开记录，换列或补货后仍能找到原物品。每组首行的范围包含标题。
#[derive(Clone, Copy)]
pub(crate) struct ListItem {
    id: Id,
    row: Rangef,
    pinned: f32,
    selected: bool,
    follow: bool,
}

impl ListItem {
    //数量和行号都不参与物品标识。
    pub(crate) fn new(key: impl std::hash::Hash, top: f32, bottom: f32, selected: bool) -> Self {
        Self { id: Id::new(key), row: Rangef::new(top, bottom), pinned: 0.0, selected, follow: false }
    }

    //只在按键当帧强制显示目标行，停止导航后仍可用滚轮自由浏览。
    pub(crate) fn browsing(mut self, focused: Option<bool>, moved: bool) -> Self {
        if let Some(here) = focused {
            self.selected = here;
            self.follow = here && moved;
        }
        self
    }

    //吸顶标题占用可见区域的上沿，定位整行时仍需把标题和图标一起移入视口。
    pub(super) fn under_header(mut self, height: f32) -> Self {
        self.pinned = height;
        self
    }

    //滚到这一点时，整行图标已经被分类标题遮住。
    fn hidden_at(self) -> f32 {
        self.row.max - self.pinned
    }
}

//搜索条件和行高只保留最近一次显示的值，搜索词不参与滚动区编号。
#[derive(Clone, Copy)]
struct View {
    host: Id,
    top: f32,
    filter: Id,
    selected: Option<ListItem>,
    anchor: Option<ListItem>,
    height: f32,
    row_height: f32,
    overflow: bool,
}

impl View {
    //按首行物品的下沿保留可见比例，分组标题换行不会把图标推走。
    fn offset(self, previous: Option<Self>, offset: f32) -> f32 {
        let Some(last) = previous else { return self.reveal(offset); };
        if last.filter != self.filter { return 0.0; }
        if !last.overflow { return self.reveal(0.0); }
        //侧栏和放大窗口有独立滚动条，用同一件物品衔接不同列数。
        let switched = last.host != self.host;
        let offset = if switched { last.top } else { offset };
        let ratio = self.row_height / last.row_height;
        let mut top = offset * ratio;
        if offset > 0.0 && let (Some(old), Some(new)) = (last.anchor, self.anchor) {
            top += new.hidden_at() - old.hidden_at() * ratio;
        }
        let changed = last.selected.map(|s| s.id) != self.selected.map(|s| s.id);
        let visible = last.selected.is_some_and(|s| s.hidden_at() > offset && s.row.min + s.pinned < offset + last.height);
        let moved = last.selected.map(|s| s.row) != self.selected.map(|s| s.row);
        //主动滚离选中项后再切换页签，保留浏览位置。只有改选或本来可见的选中项移位才跟随。
        if changed || (visible && (moved || last.height > self.height)) {
            self.reveal(top)
        } else { top }
    }

    //仅移动到刚好能看见整行的位置。
    fn reveal(self, offset: f32) -> f32 {
        self.selected.map_or(offset, |s| offset.clamp((s.row.max - self.height).min(s.row.min), s.row.min))
    }
}

//短列表也留出滚动条宽度。两种状态使用独立编号，避免滚动条动画和面板同时挤占最后一列。
pub(crate) fn item_scroll(ui: &mut Ui, name: impl std::hash::Hash + Copy, filter: Id,
    content: f32, row_height: f32, mut items: impl Iterator<Item = ListItem> + Clone, locate: Option<f32>) -> ScrollArea {
    let viewport = ui.available_rect_before_wrap();
    let height = viewport.height().max(0.0);
    let limit = (content - height).max(0.0);
    let overflow = limit > 0.01;
    let key = Id::new(("building_catalog_view", name));
    let last = ui.data(|data| data.get_temp::<View>(key));
    let mut view = View { host: ui.id(), top: 0.0, filter, selected: None, anchor: None,
        height, row_height, overflow };
    ui.set_clip_rect(ui.clip_rect().intersect(viewport));
    let width = (viewport.width() - ui.spacing().scroll.allocated_width()).max(0.0);
    let salt = (name, overflow);
    let area = ScrollArea::vertical().id_salt(salt).max_height(height).min_scrolled_height(0.0)
        .auto_shrink([false, false]);
    if !overflow {
        //放大后能一次看完全部条目时，保留侧栏之前的浏览位置。
        let saved = match last {
            Some(old) if locate.is_none() && old.host != view.host && old.filter == filter && old.overflow => old,
            _ => view,
        };
        ui.data_mut(|data| data.insert_temp(key, saved));
        return area.max_width(width).scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden);
    }

    let id = ui.make_persistent_id(Id::new(salt));
    let mut scroll = State::load(ui.ctx(), id).unwrap_or_default();
    let anchor = last.and_then(|v| v.anchor).map(|item| item.id);
    for item in items.clone() {
        if item.selected { view.selected = Some(item); }
        if Some(item.id) == anchor { view.anchor = Some(item); }
        if view.selected.is_some() && (anchor.is_none() || view.anchor.is_some()) { break; }
    }
    //拖动期间保留滑块的抓取点，等松手后再跟随当前位置的物品。
    let follow = view.selected.is_some_and(|s| s.follow);
    let reset = follow || locate.is_some() || last.is_some_and(|v| v.host != view.host || v.filter != filter || !v.overflow);
    let dragging = ui.ctx().dragged_id().and_then(|id| ui.ctx().read_response(id))
        .is_some_and(|r| r.layer_id == ui.layer_id() && r.rect.intersects(viewport));
    //跳到分组或当前画刷时，在记录首行之前应用目标位置。下一帧即使换列也以新位置为准。
    let mut next = locate.unwrap_or_else(|| {
        if dragging && !reset { scroll.offset.y } else { view.offset(last, scroll.offset.y) }
    });
    //默认拖动使用屏幕位移。缩放过的图层用控件的局部位移，滚动条本身仍交给原控件处理。
    let scaled = ui.ctx().layer_transform_to_global(ui.layer_id()).is_some_and(|t| t.scaling != 1.0);
    if scaled {
        let body = viewport.with_max_x(viewport.left() + width);
        let response = ui.interact(body, id.with("drag_list"), Sense::drag());
        if !reset { next -= response.drag_delta().y; }
    }
    if follow { next = view.reveal(next); }
    next = next.clamp(0.0, limit);
    view.top = next;
    //换列后原物品可能不在第一列，仍然跟随它，避免来回缩放时位置逐次向前漂移。
    view.anchor = if next == 0.0 { None } else {
        let first = items.find(|item| item.hidden_at() > next);
        view.anchor.filter(|item| first.is_some_and(|f| f.row.max == item.row.max)).or(first)
    };
    ui.data_mut(|data| data.insert_temp(key, view));
    if reset || scroll.offset.y != next {
        if reset || !dragging { scroll = State::default(); }
        scroll.offset.y = next;
        scroll.store(ui.ctx(), id);
    }
    area.drag_to_scroll(!scaled).scroll_bar_visibility(ScrollBarVisibility::AlwaysVisible)
}

//蓝图面板采用纸张配色，独立家具目录沿用普通窗口的滚动条。
pub(crate) fn list_scroll(ui: &mut Ui, name: impl std::hash::Hash + Copy, filter: Id,
    content: f32, row_height: f32, items: impl Iterator<Item = ListItem> + Clone, locate: Option<f32>) -> ScrollArea {
    let viewport = ui.available_rect_before_wrap();
    let track = viewport.with_min_x(viewport.right() - ui.spacing().scroll.bar_width);
    let hover = ui.rect_contains_pointer(track);
    let visuals = ui.visuals_mut();
    visuals.widgets.inactive.bg_fill = if hover { PAPER_BORDER } else { PAPER_BLUE };
    visuals.widgets.hovered.bg_fill = PAPER_BORDER;
    visuals.widgets.active.bg_fill = PAPER_BORDER;
    visuals.widgets.inactive.corner_radius = egui::CornerRadius::ZERO;
    visuals.widgets.hovered.corner_radius = egui::CornerRadius::ZERO;
    visuals.widgets.active.corner_radius = egui::CornerRadius::ZERO;
    item_scroll(ui, name, filter, content, row_height, items, locate)
}

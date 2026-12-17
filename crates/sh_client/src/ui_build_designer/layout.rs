use egui::{Area, Color32, Context, Id, Pos2, Rect, Sense, Ui, Vec2, pos2, vec2};
use crate::ui_build_templates::{PAPER_BLUE, PAPER_BORDER, PAPER_DARK};
use crate::ui_hud::skin;
use crate::ui_build::BuildDrawer;
use crate::settings::{GameSettings, hotkeys::BuildKey};

//原图尺寸包含两层边框，工具状态和系统菜单分占顶栏的两块蓝图纸。
const TOOLS_WIDTH: f32 = 438.0;
const MENU_WIDTH: f32 = 351.0;
const PANEL_WIDTH: f32 = 400.0;
const GAP: f32 = 8.0;
const CLOCK: f32 = 136.0;
//最矮时仍为模板的检索区、两张紧凑卡片和四行原料按钮保留空间。
const MIN_HEIGHT: f32 = 644.0;
const TEMPLATE_MIN: f32 = 20.0 + crate::ui_build_templates::LIST_HEADER + 2.0 * crate::ui_build_templates::MIN_CARD;
const TABS_HEIGHT: f32 = 78.0;

//顶部三栏共享缩放，日历和上下两条常驻菜单使用屏幕坐标。
pub(super) struct Layout<'a> {
    pub(super) settings: &'a GameSettings,
    shortcut: Option<BuildKey>,
    origin: Vec2,
    scale: f32,
    width: f32,
    height: f32,
}

//每份清单独立占位，造价与配件共用左列，模板与材质共用右列。
pub(super) struct Panels {
    pub templates: Option<Rect>,
    pub fixtures: Option<(u8, Rect)>,
    pub materials: Option<Rect>,
    pub costs: bool,
    status: Rect,
}

impl<'a> Layout<'a> {
    //最窄时保证三组顶部控件互不遮挡，最矮时仍能看到两张模板和四种建材。
    pub fn new(ctx: &Context, top: f32, settings: &'a GameSettings, shortcut: Option<BuildKey>) -> Option<Self> {
        let screen = ctx.screen_rect();
        let (_, _, dock) = crate::ui_menu::dock_geometry(screen);
        //聊天按钮固定在距底 96 点处，不随命令栏缩小。
        let free = screen.height() - top - (104.0 * dock).max(100.0);
        if free <= 0.0 || screen.width() <= CLOCK { return None; }
        let header = PANEL_WIDTH * 2.0 + TOOLS_WIDTH + GAP * 3.0;
        let scale = ((screen.width() - CLOCK) / header).min(free / MIN_HEIGHT).min(1.0);
        Some(Self {
            settings, shortcut,
            origin: screen.min.to_vec2() + vec2(0.0, top),
            scale,
            width: screen.width() / scale,
            height: (free / scale).max(MIN_HEIGHT),
        })
    }

    //键盘和鼠标走同一条按钮逻辑。只在指针悬停时拼接按键提示。
    pub fn triggered(&self, response: egui::Response, key: BuildKey) -> bool {
        let clicked = response.clicked();
        if response.hovered() && let Some(tip) = self.settings.build_tip(key) {
            response.on_hover_text(tip);
        }
        clicked || self.shortcut == Some(key)
    }

    //模板和色板共用一列，日历在屏幕空间中固定宽度。
    fn right_column(&self) -> f32 {
        self.width - CLOCK / self.scale - PANEL_WIDTH
    }

    //菜单居中对齐模板列，按钮仍使用自身的设计尺寸。
    pub fn system(&self) -> Rect {
        let x = self.right_column() + (PANEL_WIDTH - MENU_WIDTH) * 0.5;
        Rect::from_min_size(pos2(x, 12.0), vec2(MENU_WIDTH, 74.0))
    }

    //顶栏居中，变窄时先向左移动，始终给两侧清单留出完整宽度。
    pub fn tools(&self) -> Rect {
        let x = ((self.width - TOOLS_WIDTH) * 0.5).min(self.right_column() - GAP - TOOLS_WIDTH);
        let y = if self.origin.y > 0.0 { 0.0 } else { -12.0 };
        Rect::from_min_size(pos2(x, y), vec2(TOOLS_WIDTH, 98.0))
    }

    //造价单和配件栏使用同一条左边线，实际可用宽度决定能排下几列。
    fn fixture_slot(&self) -> Rect {
        let width = (self.tools().left() - GAP * 2.0).min(450.0);
        Rect::from_min_size(pos2(GAP, self.height - TABS_HEIGHT), vec2(width, 74.0))
    }

    //开合配件栏时保持标题和开工按钮原位，矮窗口只收短造价明细。
    fn status(&self, expanded: bool, fixtures: bool) -> Rect {
        let slot = self.fixture_slot();
        let reserved = if fixtures { super::drawers::FIXTURES_MIN } else { 0.0 };
        let max_height = slot.top() - GAP * 2.0 - reserved;
        let height = if expanded { 511.0 } else { 135.0 } * (slot.width() / 522.0);
        Rect::from_min_size(pos2(GAP, GAP), vec2(slot.width(), height.min(max_height)))
    }

    //同一张纸上的控件、背景和鼠标坐标共用一个比例。
    pub fn status_area(&self, ctx: &Context, panels: &Panels, draw: impl FnOnce(&mut Ui)) {
        let rect = panels.status;
        self.scaled_area(ctx, "building3_status", rect, rect.width() / PANEL_WIDTH, 0.0, draw);
    }

    //每个按钮占 66 像素，图标保持原图的 55 像素大小。
    pub fn tabs(&self) -> Rect {
        let slot = self.fixture_slot();
        slot.with_min_x(slot.right() - 4.0 * 66.0 - GAP)
    }

    //按完整色块行收缩，给模板留出检索区和两张完整卡片。
    pub fn materials(&self, height: f32, row_step: f32, templates: bool) -> Rect {
        let x = self.right_column();
        let margin = if self.palette(super::TOOLS.len()).right() + GAP <= x { 4.0 } else { TABS_HEIGHT + GAP };
        let bottom = self.height - margin;
        let available = bottom - self.system().bottom() - TEMPLATE_MIN - GAP * 2.0;
        let height = if templates && height > available {
            height - ((height - available) / row_step).ceil() * row_step
        } else { height };
        Rect::from_min_size(pos2(x, bottom - height), vec2(PANEL_WIDTH, height))
    }

    //在原版系统菜单下展开模板。两侧各自分配可用高度，切换清单不挤掉另一侧。
    pub fn panels(&self, drawers: &[BuildDrawer], materials: Option<Rect>) -> Panels {
        let costs = drawers.contains(&BuildDrawer::Costs);
        let tab = drawers.iter().find_map(|d| match d {
            BuildDrawer::Fixtures(tab) => Some(*tab),
            _ => None,
        });
        let status = self.status(costs, tab.is_some());
        let fixtures = tab.map(|tab| {
            let slot = self.fixture_slot();
            let height = (slot.top() - status.bottom() - GAP).min(super::drawers::FIXTURES_HEIGHT);
            (tab, Rect::from_min_size(slot.min - vec2(0.0, height), vec2(slot.width(), height)))
        });
        let templates = drawers.contains(&BuildDrawer::Templates).then(|| {
            let top = self.system().bottom() + GAP;
            let bottom = materials.map_or(self.height - TABS_HEIGHT, |r| r.top()) - GAP;
            Rect::from_min_size(pos2(self.right_column(), top), vec2(PANEL_WIDTH, (bottom - top).min(642.0)))
        });
        Panels { templates, fixtures, materials, costs, status }
    }

    //参数栏始终与上方工具状态等宽，避开右侧展开的模板。
    pub fn context(&self, height: f32) -> Rect {
        let tools = self.tools();
        Rect::from_min_size(tools.left_bottom() + vec2(0.0, 4.0), vec2(tools.width(), height))
    }

    //长工具栏独立成行，不与任何列表争用底部空间。
    pub fn palette(&self, count: usize) -> Rect {
        let width = count as f32 * 66.0 + GAP;
        Rect::from_min_size(pos2(((self.width - width) * 0.5).max(self.fixture_slot().right() + GAP), self.height - TABS_HEIGHT),
            vec2(width, 74.0))
    }

    //保留左侧楼层操作习惯，有冲突时移到造价单或配件清单的右侧。
    pub fn floors(&self, panels: &Panels) -> Rect {
        let size = vec2(77.0, 157.0);
        let mut rect = Rect::from_min_size(pos2(12.0, self.height * 0.6 - size.y * 0.5), size);
        for obstacle in [panels.status, panels.fixtures.map_or_else(|| self.tabs(), |(_, r)| r)] {
            if rect.bottom() > obstacle.top() && rect.top() < obstacle.bottom()
                && rect.right() + GAP > obstacle.left() && rect.left() < obstacle.right() + GAP
            {
                rect = rect.translate(vec2(obstacle.right() + GAP - rect.left(), 0.0));
            }
        }
        rect
    }

    //公告只占用两列清单之间的空地，按当前的参数栏高度避开屋顶和方块工具。
    pub fn notices(&self, panels: &Panels, editable: bool, context_bottom: f32) -> Rect {
        let mut left = panels.status.right();
        if let Some((_, r)) = panels.fixtures { left = left.max(r.right()); }
        if editable { left = left.max(self.floors(panels).right()); }
        let mut right = self.width - CLOCK / self.scale;
        if let Some(r) = panels.templates { right = right.min(r.left()); }
        if let Some(r) = panels.materials { right = right.min(r.left()); }
        let space = Rect::from_min_max(pos2(left, context_bottom), pos2(right, self.height - TABS_HEIGHT)).shrink(GAP);
        egui::emath::TSTransform::new(self.origin, self.scale) * space
    }

    //按编辑器的统一缩放绘制普通面板。
    pub fn area(&self, ctx: &Context, name: &'static str, rect: Rect, padding: f32, draw: impl FnOnce(&mut Ui)) {
        self.scaled_area(ctx, name, rect, 1.0, padding, draw);
    }

    //快捷键分派在侧栏绘制前进行，使用本帧的位置和缩放判断鼠标所在清单。
    pub fn search_target(&self, ctx: &Context, panels: &Panels, drawers: &[BuildDrawer]) -> Option<BuildDrawer> {
        if !ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::F)) { return None; }
        let screen = egui::emath::TSTransform::new(self.origin, self.scale);
        super::search::target(ctx, drawers, panels.templates.map(|r| screen * r),
            panels.fixtures.map(|(tab, r)| (tab, screen * r)), panels.materials.map(|r| screen * r))
    }

    //绘制、裁剪和点击共用同一变换，只有面板的实际尺寸占用交互范围。
    fn scaled_area(&self, ctx: &Context, name: &'static str, rect: Rect, zoom: f32, padding: f32, draw: impl FnOnce(&mut Ui)) {
        let transform = egui::emath::TSTransform::new(self.origin + rect.min.to_vec2() * self.scale, self.scale * zoom);
        let size = rect.size() / zoom;
        let area = Area::new(Id::new(name)).order(egui::Order::Middle)
            .fixed_pos(Pos2::ZERO).movable(false).fade_in(false).default_size(size)
            //布局已按本帧尺寸定位，不能再用上一帧的面板高度挤动当前原点。
            .constrain_to(transform.inverse() * ctx.screen_rect()).constrain(false).sense(Sense::click());
        ctx.set_transform_layer(area.layer(), transform);
        area.show(ctx, |ui| {
            ui.set_max_size(size);
            let (body, _) = ui.allocate_exact_size(size, Sense::hover());
            if padding > 0.0 {
                paper_frame(ui, body, PAPER_BLUE);
            }
            skin::region(ui, body.shrink(padding), |ui| {
                paper_controls(ui);
                draw(ui);
            });
        });
    }
}

//侧栏与放大列表使用相同的间距和滚动条占位。
pub(super) fn paper_controls(ui: &mut Ui) {
    ui.spacing_mut().item_spacing = vec2(5.0, 4.0);
    //色板八列共 316 像素，滚动条单独占位，拖动时也不遮住最右一列。
    let scroll = &mut ui.spacing_mut().scroll;
    scroll.floating = false;
    scroll.bar_width = 10.0;
    scroll.bar_inner_margin = 4.0;
    scroll.bar_outer_margin = 0.0;
    let visuals = ui.visuals_mut();
    visuals.override_text_color = Some(Color32::WHITE);
    visuals.extreme_bg_color = PAPER_DARK;
    visuals.widgets.inactive.bg_fill = PAPER_BLUE;
    visuals.widgets.hovered.bg_fill = PAPER_BORDER;
    visuals.widgets.active.bg_fill = PAPER_BORDER;
}

//原版蓝图纸外框为一像素黑线，内框为三像素蓝灰线。
pub(super) fn paper_frame(ui: &Ui, body: Rect, fill: Color32) {
    ui.painter().rect_filled(body, 0.0, fill);
    ui.painter().rect_stroke(body, 0.0, (1.0, Color32::BLACK), egui::StrokeKind::Inside);
    ui.painter().rect_stroke(body.shrink(1.0), 0.0, (3.0, PAPER_BORDER), egui::StrokeKind::Inside);
}

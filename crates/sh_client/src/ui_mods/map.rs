use sh_assets::i18n as lang;
use egui::{Align2, Color32, Context, FontId, Stroke};
use glam::{IVec3, Mat4, Vec3};
use sh_sim::PlayerCommand;

pub(crate) mod fishing;

//选点草稿只存在本机，确认后走普通模组操作，由权威端复核。
pub(crate) struct Picker {
    action: String,
    value: i64,
    mode: Mode,
    cells: Vec<IVec3>,
    pub(super) placement: Option<super::placement::Placement>,
}

//单点和矩形自动提交，路线允许撤回最后一个点。
#[derive(PartialEq)]
enum Mode { Point, Area, Route }

impl Picker {
    //放置是带模型和朝向的单点工具。
    pub fn placement(world: &sh_sim::GameWorld, action: String, json: &str, value: i64) -> Option<Self> {
        let placement = Some(super::placement::Placement::new(world, json)?);
        Some(Self { action, value, mode: Mode::Point, cells: Vec::new(), placement })
    }

    pub fn placing(&self) -> bool { self.placement.is_some() }

    pub fn water(&self) -> bool { self.placement.as_ref().is_some_and(|p| p.water) }

    //不影响普通点选、区域框选和路线工具。
    pub fn rotate(&mut self, step: i32) {
        if let Some(p) = &mut self.placement { p.rotate(step); }
    }

    pub fn preview(&self, world: &sh_sim::GameWorld, hit: IVec3) -> Option<crate::renderer::FurniturePreview> {
        Some(self.placement.as_ref()?.preview(world, hit))
    }

    //放置确认或取消后只提交意图，由房主处理。
    pub fn result(&self, cell: Option<IVec3>) -> Option<PlayerCommand> {
        let p = self.placement.as_ref()?;
        Some(PlayerCommand::ModAction { id: self.action.clone(), text: p.result(cell), value: self.value })
    }

    pub fn repeat(&self) -> bool { self.placement.as_ref().is_some_and(|p| p.repeat()) }

    //仅接收宿主能预览的几何类型。
    pub fn new(action: String, mode: &str, value: i64) -> Option<Self> {
        let mode = match mode {
            "point" => Mode::Point,
            "area" => Mode::Area,
            "route" => Mode::Route,
            _ => return None,
        };
        Some(Self { action, value, mode, cells: Vec::new(), placement: None })
    }

    //无效岸格保留选点模式，玩家可以继续移动光标。
    pub fn accepts(&self, world: &sh_sim::GameWorld, cell: IVec3) -> bool {
        self.action != fishing::ACTION || world.fish_trap_water(world.viewer, self.value as u32, fishing::ANCHOR, cell).is_some()
    }

    //命中地形的上一格与队伍移动指令采用相同坐标。
    pub fn add(&mut self, cell: IVec3) -> bool {
        if self.cells.len() == 64 || self.mode == Mode::Route && self.cells.last() == Some(&cell) {
            return false;
        }
        self.cells.push(cell);
        self.mode == Mode::Point || self.mode == Mode::Area && self.cells.len() == 2
    }

    //退回上一步，保留本次操作绑定。
    pub fn undo(&mut self) { self.cells.pop(); }

    //允许回车提前结束已经具备两个点的路线。
    pub fn can_finish(&self) -> bool { self.mode == Mode::Route && self.cells.len() >= 2 }

    //三种模式共用同一数据格式，巡逻接口可以直接接收路线文本。
    pub fn finish(self) -> PlayerCommand {
        let points: Vec<_> = self.cells.into_iter().map(|p| serde_json::json!({"cell":p.to_array()})).collect();
        PlayerCommand::ModAction { id: self.action, text: serde_json::Value::Array(points).to_string(), value: self.value }
    }

    //沿地表投影选区和待提交的路段，镜头背后的点不参与连线。
    pub fn draw(&self, ctx: &Context, vp: Mat4, hover: Option<IVec3>, world: &sh_sim::GameWorld) {
        if self.placing() { return; }
        if self.action == fishing::ACTION {
            fishing::draw(ctx, vp, world, self.value as u32, hover);
            return;
        }
        let screen = ctx.screen_rect();
        let painter = ctx.layer_painter(egui::LayerId::background());
        let hint = match self.mode {
            Mode::Point => lang::tr("ui.mods.left_click_choose_location"),
            Mode::Area => lang::tr("ui.mods.select_two_opposite_corners"),
            Mode::Route => lang::tr("ui.mods.left_click_add_waypoint_backspace"),
        };
        let text = lang::trf("ui.mods.right_click_cancel", &[format_args!("{hint}"), format_args!("{}", self.cells.len())]);
        let pos = screen.center_top() + egui::vec2(0., 82.);
        let color = Color32::from_rgb(255, 220, 108);
        let galley = painter.layout_no_wrap(text, FontId::proportional(16.), color);
        let rect = Align2::CENTER_CENTER.anchor_size(pos, galley.size());
        painter.rect_filled(rect.expand(6.), 4., Color32::from_black_alpha(200));
        painter.galley(rect.min, galley, color);
        let project = |cell: IVec3| crate::world_overlays::project_to_screen(vp,
            cell.as_vec3() + Vec3::new(0.5, 0.05, 0.5), screen);
        let mut previous = None;
        let mut draw = |cell| {
            let pt = project(cell);
            if let Some(p) = pt {
                if let Some(a) = previous { painter.line_segment([a, p], Stroke::new(2.5_f32, color)); }
                painter.circle_filled(p, 4., color);
            }
            previous = pt;
        };
        if self.mode == Mode::Area && let (Some(&a), Some(b)) = (self.cells.first(), hover) {
            for p in [a, IVec3::new(b.x, a.y, a.z), b, IVec3::new(a.x, a.y, b.z), a] { draw(p); }
        } else {
            for p in self.cells.iter().copied().chain(hover.filter(|_| self.cells.len() < 64)) { draw(p); }
        }
    }
}

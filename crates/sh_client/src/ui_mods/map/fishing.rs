use egui::{Align2, Color32, Context, FontId, Shape, Stroke};
use glam::{IVec3, Mat4, Vec3};
use sh_assets::{i18n as lang, native::Point};
use sh_sim::{Citizen, GameWorld, activities::TrapPreview};
use std::sync::Arc;

pub(crate) const ACTION: &str = "stonehearth_ace:set_fish_trap";
pub(crate) const ANCHOR: &str = "stonehearth_ace:trapper:fish_trap_anchor";

//只为已注册捕鱼动作且有权限的本地捕猎者显示快捷入口。
pub(crate) fn available(world: &GameWorld, c: &Citizen) -> bool {
    world.resources.activities.fishing.get(ANCHOR).is_some_and(|rule| c.job.alias(&world.resources) == rule.job)
        && c.working_for.is_none() && !c.is_incapacitated() && !world.on_expedition(c)
        && world.resources.native.hooks(Point::Action).iter().any(|h| h.def.id == ACTION && (c.owner == 0 || h.def.remote))
}

//同一落点短时复用连通水域，水位和名额变化随模拟步刷新。
struct Preview {
    area: Option<TrapPreview>,
    hint: String,
    color: Color32,
}

//水量不足仍允许布笼，等水位回升再开始捕鱼。
fn preview(world: &GameWorld, actor: u32, cell: Option<IVec3>) -> Preview {
    let area = cell.and_then(|p| world.fish_trap_preview(world.viewer, actor, ANCHOR, p));
    let (hint, color) = if let Some(t) = &area {
        let key = if t.enough { "ui.hud.trap_preview" } else { "ui.hud.trap_low" };
        let min = world.resources.activities.fishing[ANCHOR].volumes[0];
        let hint = lang::trf(key, &[format_args!("{}", t.volume), format_args!("{}", t.conflicts), format_args!("{min}")]);
        (hint, if t.enough { Color32::LIGHT_GREEN } else { Color32::GOLD })
    } else {
        let (used, limit) = world.fish_trap_slots(world.viewer);
        let key = if world.citizens.by_id(actor).is_some_and(|c| c.job_level < 1) { "ui.hud.trap_level" }
            else if used >= limit { "ui.hud.trap_limit" } else { "ui.hud.trap_bank" };
        (lang::tr(key).to_owned(), Color32::LIGHT_RED)
    };
    Preview { area, hint, color }
}

//只画水面轮廓内的格子，金色标出与其他鱼笼或渔场共用的部分。
pub(super) fn draw(ctx: &Context, vp: Mat4, world: &GameWorld, actor: u32, hover: Option<IVec3>) {
    let id = egui::Id::new("fish_trap_preview");
    let stamp = (world.world_seed, actor, hover, world.tick_count / 5, world.furniture.len());
    let cached = ctx.data(|d| d.get_temp::<((u32, u32, Option<IVec3>, u64, usize), Arc<Preview>)>(id));
    let data = if let Some((time, item)) = cached && time == stamp { item } else {
        let item = Arc::new(preview(world, actor, hover));
        ctx.data_mut(|d| d.insert_temp(id, (stamp, item.clone())));
        item
    };
    let screen = ctx.screen_rect();
    let painter = ctx.layer_painter(egui::LayerId::background());
    let project = |p| crate::world_overlays::project_to_screen(vp, p, screen);
    if let Some(area) = &data.area {
        for &(cell, shared) in &area.surface {
            let p = cell.as_vec3() + Vec3::Y;
            let [Some(a), Some(b), Some(c), Some(d)] = [p, p + Vec3::X, p + Vec3::X + Vec3::Z, p + Vec3::Z].map(project)
                else { continue };
            let color = if shared { Color32::from_rgba_unmultiplied(255, 180, 48, 144) }
                else { Color32::from_rgba_unmultiplied(70, 204, 247, 104) };
            painter.add(Shape::convex_polygon(vec![a, b, c, d], color, Stroke::NONE));
        }
    }
    if let Some(center) = hover.and_then(|cell| project(cell.as_vec3() + Vec3::new(0.5, 0.05, 0.5))) {
        painter.circle_filled(center, 5.0, data.color);
    }
    let text = painter.layout(data.hint.clone(), FontId::proportional(16.0), data.color, screen.width() - 32.0);
    let rect = Align2::CENTER_TOP.anchor_size(screen.center_top() + egui::vec2(0.0, 72.0), text.size());
    painter.rect_filled(rect.expand(6.0), 4.0, Color32::from_black_alpha(210));
    painter.galley(rect.min, text, data.color);
}

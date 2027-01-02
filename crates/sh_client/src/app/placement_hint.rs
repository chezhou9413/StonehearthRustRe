use sh_assets::i18n as lang;
use super::{FurniturePreview, RunningState, ToolMode};
use egui::{Color32, Context, FontId, LayerId, Pos2, Rect, vec2};

//和占地、模型共用落点。鼠标在窗口上方时不画地图提示。
pub(super) fn preview(state: &mut RunningState) -> (Option<FurniturePreview>, Option<(String, Color32)>) {
    let tool = state.tool;
    if let Some(picker) = &state.ui_state.mod_picker && picker.placing() {
        if !state.pointer_in_world() || state.right_dragging || state.middle_dragging { return (None, None); }
        let preview = state.hover_hit.and_then(|hit| picker.preview(&state.world, hit.cell));
        let mut text = lang::trf("ui.mods.placement_hint", &[format_args!("{}", state.settings.rotation_hint())]);
        let mut color = Color32::from_rgb(163, 237, 226);
        if let Some(reason) = preview.as_ref().and_then(|p| p.problem) {
            text.push('\n');
            text.push_str(reason);
            color = Color32::LIGHT_RED;
        }
        return (preview, Some((text, color)));
    }
    if !matches!(tool, ToolMode::PlaceTemplate | ToolMode::PlaceFurniture | ToolMode::MoveFurniture(_) | ToolMode::MovePlant(_)
        | ToolMode::BuildPortal | ToolMode::BuildFixture) || !state.pointer_in_world()
        || state.right_dragging || state.middle_dragging {
        return (None, None);
    }
    let ready = Color32::from_rgb(163, 237, 226);
    let attention = Color32::from_rgb(255, 218, 139);
    let ui = &state.ui_state;
    if tool == ToolMode::PlaceTemplate {
        let Some(ghost) = state.template_preview.as_ref().and_then(|p| p.drawing()) else { return (None, None) };
        let bp = ghost.bp;
        let angle = ui.placement_rot_steps.rem_euclid(4) * 90;
        let floor = if bp.sunk_floor { lang::tr("client.app.sink") } else { "" };
        let size = lang::trf("client.app.draft_dimensions", &[format_args!("{}", bp.size.x), format_args!("{}", bp.size.z), format_args!("{}", bp.size.y)]);
        let title = format!("{}  {size} · {angle}°{floor}", bp.display_name);
        let hint = if let Some(reason) = &ui.blueprint_problem {
            (format!("{title}\n{reason}"), Color32::LIGHT_RED)
        } else if state.pending_blueprint.is_some() {
            (lang::trf("client.app.waiting_confirmation_owner", &[format_args!("{title}")]), attention)
        } else if !bp.meta.fixture_conflicts.is_empty() && bp.design.is_some() {
            (format!("{title}\n{}", lang::tr("ui.build_designer.edit_conflicts")), attention)
        } else if ui.template_pasture {
            (format!("{title}\n{}", lang::tr("sim.blueprint_site.pasture_warning")), Color32::LIGHT_RED)
        } else if ui.template_adjusted {
            (lang::trf("client.app.pasted_repositioning", &[format_args!("{title}")]), attention)
        } else { (title, ready) };
        return (None, Some(hint));
    }

    let draft = matches!(tool, ToolMode::BuildPortal | ToolMode::BuildFixture);
    let f = if draft {
        match state.draft_fixture() {
            Ok(f) => FurniturePreview {
                model: crate::ui_mods::placement::Model::Fixture,
                uri: f.uri, cell: f.local_pos, extra: Vec::new(), variants: Vec::new(), yaw: (f.rotation_deg as f32).to_radians(), problem: None,
            },
            Err(reason) => return (None, Some((reason.to_owned(), Color32::LIGHT_RED))),
        }
    } else if let Some(gesture) = &state.furniture_drag {
        gesture.target.clone()
    } else {
        let Some(f) = state.furniture_target() else { return (None, None) };
        f
    };
    let lamp = super::lamp_preview::update(state, &f, draft);
    let catalog = &state.world.resources;
    let hint = catalog.find(&f.uri).map(|id| {
        let entry = catalog.get(id);
        let angle = (f.yaw.to_degrees().round() as i32).rem_euclid(360);
        let action = match tool {
            ToolMode::MoveFurniture(_) => lang::tr("client.app.relocation"),
            ToolMode::MovePlant(_) => lang::tr("client.app.deplanting"),
            _ => "",
        };
        let mut title = format!("{action}{}  {angle}°", entry.display_name);
        if let Some(spec) = &entry.meta.furniture {
            let (min, end) = spec.exact_bounds(angle);
            let size = end - min;
            title.push_str(&format!(" · {}×{}", size.x, size.z));
        }
        let ready = if let Some((text, warn)) = lamp {
            title.push('\n');
            title.push_str(&text);
            if warn { attention } else { ready }
        } else { ready };
        if let Some(reason) = f.problem {
            (format!("{title}\n{reason}"), Color32::LIGHT_RED)
        } else if state.furniture_drag.is_some() {
            (lang::trf("client.app.placement_line", &[format_args!("{title}"), format_args!("{}", 1 + f.extra.len())]), ready)
        } else if !draft && !state.pending_placements.is_empty() {
            let count: usize = state.pending_placements.iter().map(|p| p.count()).sum();
            (lang::trf("client.app.confirmed", &[format_args!("{title}"), format_args!("{count}")]), attention)
        } else { (title, ready) }
    });
    (Some(f), hint)
}

//优先放在指针右上，靠近窗口边缘时翻到另一侧并限制在可见区域内，不接管鼠标输入。
pub(super) fn draw(ctx: &Context, bounds: Rect, pos: Pos2, text: String, color: Color32) {
    let clip = bounds.intersect(ctx.screen_rect());
    let outer = clip.shrink(2.0);
    let area = outer.shrink(5.0);
    if area.width() < 72.0 || area.height() < 30.0 || !clip.contains(pos) { return; }
    let painter = ctx.layer_painter(LayerId::background()).with_clip_rect(clip);
    let galley = painter.layout(text, FontId::proportional(16.0), color, area.width().min(320.0));
    let size = galley.size();
    let mut origin = pos + vec2(20.0, -size.y - 17.0);
    if origin.x + size.x > area.right() { origin.x = pos.x - size.x - 20.0; }
    if origin.y < area.top() { origin.y = pos.y + 24.0; }
    origin.x = origin.x.min(area.right() - size.x).max(area.left());
    origin.y = origin.y.min(area.bottom() - size.y).max(area.top());
    let frame = Rect::from_min_size(origin, size).expand(5.0).intersect(outer);
    painter.rect_filled(frame, 3.0, Color32::from_black_alpha(212));
    painter.with_clip_rect(frame.shrink(3.0)).galley(origin, galley, color);
}

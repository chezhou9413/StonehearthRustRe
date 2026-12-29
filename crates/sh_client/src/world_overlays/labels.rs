use super::*;

//跟随实体时使用渲染插值，实体已离场时不继续跟踪同名目标。
fn origin(world: &GameWorld, motion: &RenderMotion, label: &sh_sim::mod_labels::Label) -> Option<Vec3> {
    let id = label.actor;
    if id == 0 { return Some(Vec3::from_array(label.pos)); }
    if let Some(c) = world.citizens.by_id(id).filter(|c| c.owner == label.owner) { return Some(motion.sample(id, Pose::citizen(c)).pos); }
    if let Some(m) = world.hostiles.by_id(id) {
        return world.hostile_in_view(m).then(|| motion.sample(id, Pose::hostile(m)).pos);
    }
    if let Some(w) = world.wild_critters.iter().find(|a| a.id == id) {
        return Some(motion.sample(id, Pose::moving(w.pos, w.yaw, w.anim_time, w.moving)).pos);
    }
    world.furniture.iter().find(|f| f.id == id && f.owner == label.owner).map(|f| f.cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5))
}

//只让当前切层中可见的地形和建筑遮挡世界提示。
pub(super) fn unobstructed(world: &GameWorld, cut: &MiningCut, eye: Vec3, target: Vec3) -> bool {
    let ray = target - eye;
    let distance = ray.length();
    distance <= 1.0 || world.terrain.raycast_visible(eye, ray / distance, distance - 0.55,
        |v| !cut.entity_visible(v), |v| !cut.entity_visible(v)).is_none()
}

//字幕和战斗数字共用视野、切层、遮挡、上浮与避让。
pub(super) fn draw(ctx: &egui::Context, textures: &mut UiTextures, assets: &AssetDatabase,
    world: &GameWorld, motion: &RenderMotion, cut: &MiningCut, vp: Mat4, eye: Vec3) {
    if world.mod_state.labels.is_empty() && motion.damage.is_empty() { return; }
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Background, egui::Id::new("mod_world_text")));
    let screen = ctx.screen_rect();
    let mut used = Vec::<Rect>::with_capacity(32);
    let mut put = |p: Vec3, lift: f32, t: f32, float: bool, rgb: [u8; 3], text: &str, icon: Option<&str>| {
        if used.len() == 32 || p.distance_squared(eye) > 95.0 * 95.0
            || !cut.entity_visible(p.floor().as_ivec3()) || !world.terrain_visible(p) { return; }
        let anchor = p + Vec3::Y * lift;
        let Some(mut target) = project_to_screen(vp, anchor, screen) else { return };
        if !screen.contains(target) { return; }
        if !unobstructed(world, cut, eye, anchor) { return; }
        if float { target.y -= t * 44.0; }
        let alpha = (255.0 * ((1.0 - t) * 4.0).clamp(0.0, 1.0)) as u8;
        let fg = Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], alpha);
        let tex = icon.and_then(|path| textures.get_or_load_icon(ctx, assets, path)).map(|t| t.id());
        let gap = if tex.is_some() { 23.0 } else { 0.0 };
        let galley = painter.layout(lang::label(text).to_owned(), FontId::proportional(if float { 17.0 } else { 14.0 }), fg, 268.0);
        let mut rect = Rect::from_center_size(target, galley.size() + EguiVec2::new(14.0 + gap, 7.0));
        for _ in 0..5 {
            let Some(other) = used.iter().find(|r| r.intersects(rect)) else { break };
            rect = rect.translate(EguiVec2::new(0.0, other.top() - rect.bottom() - 2.0));
        }
        if !screen.intersects(rect) || used.iter().any(|r| r.intersects(rect)) { return; }
        used.push(rect);
        let pos = rect.min + EguiVec2::new(7.0 + gap, 3.0);
        if float {
            painter.galley_with_override_text_color(pos + EguiVec2::splat(1.5), galley.clone(), Color32::from_black_alpha(alpha));
        } else {
            painter.rect_filled(rect, 5.0, Color32::from_rgba_unmultiplied(39, 29, 21, alpha.min(215)));
        }
        if let Some(id) = tex {
            let mid = Pos2::new(rect.left() + 15.0, rect.center().y);
            painter.image(id, Rect::from_center_size(mid, EguiVec2::splat(18.0)), FULL_UV, Color32::from_white_alpha(alpha));
        }
        painter.galley(pos, galley, fg);
    };
    let tick = world.tick_count;
    let mut lines: Vec<_> = world.mod_state.labels.iter().filter(|l|
        l.owner == world.viewer && l.start <= tick && tick < l.end).collect();
    lines.sort_unstable_by_key(|l| std::cmp::Reverse((l.priority, l.start)));
    for l in lines {
        if let Some(p) = origin(world, motion, l) {
            let t = (tick - l.start) as f32 / (l.end - l.start) as f32;
            put(p, l.lift, t, l.floating, l.color, &l.text, l.icon.as_deref());
        }
    }
    for &(at, p, amount, hostile, element) in motion.damage.iter().rev().take(32) {
        let color = match element {
            1 => [145, 245, 105], 2 => [255, 156, 65], 3 => [140, 225, 255], 4 => [218, 160, 251],
            _ if hostile => [255, 233, 143], _ => [255, 123, 99],
        };
        put(p, 0.0, (world.sim_time - at) / 1.2, true, color, &format!("−{:.0}", amount.ceil()), None);
    }
}

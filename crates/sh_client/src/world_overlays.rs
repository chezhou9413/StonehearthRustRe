use sh_assets::i18n::{self as lang, ExpectText as _};
use egui::{Color32, FontId, Pos2, Rect, Stroke, Vec2 as EguiVec2};
use glam::{Mat4, Vec3};
use sh_assets::AssetDatabase;
use sh_sim::{BubbleKind, CitizenTask, ConstructionPhase, GameWorld, HungerLevel};

use crate::camera::OrbitCamera;
use crate::map_marks::MiningCut;
use crate::motion::{Pose, RenderMotion};
use crate::ui::SelectedTarget;
use crate::ui_assets::UiTextures;

mod conversation;
mod labels;

//玩家居民红心血量精灵（0..8 扇形缺口 + 满血）
const PLAYER_HEARTS: [&str; 10] = [
    "stonehearth/data/horde/materials/thoughts/health/hearts/heart_0_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts/heart_1_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts/heart_2_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts/heart_3_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts/heart_4_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts/heart_5_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts/heart_6_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts/heart_7_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts/heart_8_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts/heart_full.png",
];

//倒地濒死/毅力空心血量精灵（hearts_empty）
const GUTS_HEARTS: [&str; 10] = [
    "stonehearth/data/horde/materials/thoughts/health/hearts_empty/heart_0_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts_empty/heart_1_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts_empty/heart_2_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts_empty/heart_3_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts_empty/heart_4_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts_empty/heart_5_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts_empty/heart_6_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts_empty/heart_7_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts_empty/heart_8_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts_empty/heart_full.png",
];

//敌对怪物/NPC 银白心血量精灵（hearts_white）
const NPC_HEARTS: [&str; 10] = [
    "stonehearth/data/horde/materials/thoughts/health/hearts_white/heart_0_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts_white/heart_1_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts_white/heart_2_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts_white/heart_3_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts_white/heart_4_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts_white/heart_5_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts_white/heart_6_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts_white/heart_7_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts_white/heart_8_8.png",
    "stonehearth/data/horde/materials/thoughts/health/hearts_white/heart_full.png",
];

const THOUGHT_BG: &str = "stonehearth/data/horde/materials/thoughts/thought_empty_512.png";
const SPEECH_POS: &str = "stonehearth/data/horde/materials/thoughts/conversation/conclusion/positive_face_512.png";
const SPEECH_NEU: &str = "stonehearth/data/horde/materials/thoughts/conversation/conclusion/neutral_face_512.png";
const SPEECH_NEG: &str = "stonehearth/data/horde/materials/thoughts/conversation/conclusion/negative_face_512.png";
const ICON_HUNGRY: &str = "stonehearth/data/horde/materials/thoughts/hungry.png";
const ICON_SLEEPY: &str = "stonehearth/data/horde/materials/thoughts/sleepy.png";
const THOUGHT_LIKE: &str = "stonehearth/data/horde/materials/thoughts/thought_like_empty_512.png";
const THOUGHT_LOVE: &str = "stonehearth/data/horde/materials/thoughts/thought_love_empty_512.png";

//53×90 心形贴图内部有效非透明区域（y=20..68），裁切留白后紧凑贴合头顶
const HEART_UV: Rect = Rect::from_min_max(Pos2::new(0.0, 20.0 / 90.0), Pos2::new(1.0, 68.0 / 90.0));
const FULL_UV: Rect = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));

// 将世界坐标投影到 egui 逻辑屏幕坐标（屏幕外或相机后方返回 None）
pub(crate) fn project_to_screen(vp: Mat4, world_pos: Vec3, screen: Rect) -> Option<Pos2> {
    let clip = vp * world_pos.extend(1.0);
    if clip.w <= 0.05 || clip.z < 0.0 || clip.z > clip.w {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    if ndc.x.abs() > 1.08 || ndc.y.abs() > 1.08 {
        return None;
    }
    let x = screen.left() + (ndc.x * 0.5 + 0.5) * screen.width();
    let y = screen.top() + (0.5 - ndc.y * 0.5) * screen.height();
    Some(Pos2::new(x, y))
}

//人物档案与头顶状态使用同一组分级心形图。
pub(crate) fn citizen_heart(c: &sh_sim::Citizen, max_guts: f32) -> &'static str {
    if c.hp > 0.0 { heart_sprite_path(&PLAYER_HEARTS, c.hp / c.max_hp) }
    else { heart_sprite_path(&GUTS_HEARTS, c.guts / max_guts) }
}

#[inline]
fn heart_sprite_path(table: &[&'static str; 10], ratio: f32) -> &'static str {
    let r = ratio.clamp(0.0, 1.0);
    if r >= 0.995 {
        table[9]
    } else {
        table[((r * 9.0).floor() as usize).min(8)]
    }
}

//绘制头顶状态、工坊制作条、工事弹药与战术旗帜。
#[allow(clippy::too_many_arguments)]
pub fn draw_world_overlays(
    ctx: &egui::Context,
    textures: &mut UiTextures,
    assets: &AssetDatabase,
    models: &crate::model_cache::ModelCache,
    world: &GameWorld,
    camera: &OrbitCamera,
    motion: &RenderMotion,
    cut: &MiningCut,
    buildings: &crate::terrain_vision::BuildingCut,
    selected: Option<SelectedTarget>,
) {
    let screen = ctx.screen_rect();
    if screen.width() < 64.0 || screen.height() < 64.0 {
        return;
    }
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::new("world_space_overlays"),
    ));
    let vp = camera.view_proj();
    let eye = camera.eye_position();
    let max_dist2 = 95.0_f32 * 95.0;

    //在居民头顶显示健康、救援、制作进度和交谈气泡。
    for c in &world.citizens {
        let mut pose = motion.sample(c.id, Pose::citizen(c));
        if !cut.entity_visible(pose.pos.floor().as_ivec3()) {
            continue;
        }
        if let Some((carry, _)) = models.captive_transform(world, c.id, motion.display_time(world.sim_time)) {
            pose.pos = carry.w_axis.truncate();
        }
        let d2 = pose.pos.distance_squared(eye);
        let is_sel = selected == Some(SelectedTarget::Citizen(c.id));
        if d2 > max_dist2 && !is_sel {
            continue;
        }
        //气泡锚点位于发型和头盔上方。
        let head_height = if c.is_incapacitated() { 1.95 } else { 3.60 };
        let Some(anchor) = project_to_screen(vp, pose.pos + Vec3::Y * head_height, screen) else {
            continue;
        };
        let px_scale = (26.0 / d2.sqrt().max(7.0)).clamp(0.70, 1.30);

        let mut stack_y = 0.0_f32;
        let mut heart_shown_w = 0.0_f32;
        let in_combat = matches!(c.task, CitizenTask::Fight { .. })
            || (world.town(c.owner).town_alert && c.job.is_combat());

        if c.is_incapacitated() {
            let ratio = (c.guts / world.resources.max_guts()).clamp(0.0, 1.0);
            let being_carried = c.anim_state == sh_sim::AnimState::Carried;
            let on_bed = c.anim_state == sh_sim::AnimState::SleepFlat;
            let hw = 26.0 * px_scale;
            let hh = hw * (48.0 / 53.0);
            let heart_center = Pos2::new(anchor.x, anchor.y - hh * 0.5);
            draw_heart_sprite(
                ctx,
                &painter,
                textures,
                assets,
                heart_sprite_path(&GUTS_HEARTS, ratio),
                heart_center,
                EguiVec2::new(hw, hh),
                Color32::WHITE,
                None,
            );
            let (status_tag, cross_col, tag_bg) = if being_carried {
                (
                    lang::tr("client.world_overlays.escort_treatment"),
                    Color32::from_rgb(108, 220, 255),
                    Color32::from_rgba_unmultiplied(20, 52, 66, 224),
                )
            } else if c.rescue_reserved_by.is_some() {
                (
                    lang::tr("client.world_overlays.we_re_our_way"),
                    Color32::from_rgb(255, 210, 112),
                    Color32::from_rgba_unmultiplied(82, 51, 17, 224),
                )
            } else if on_bed || c.recuperating_on_ground {
                (
                    if on_bed { lang::tr("client.world_overlays.bedtime_rest") } else { lang::tr("client.world_overlays.camp_rest") },
                    Color32::from_rgb(112, 232, 134),
                    Color32::from_rgba_unmultiplied(24, 62, 46, 224),
                )
            } else {
                (
                    if c.rescue_requested { lang::tr("client.world_overlays.stay_down") } else { lang::tr("client.world_overlays.call_help_yet") },
                    Color32::from_rgb(255, 112, 98),
                    Color32::from_rgba_unmultiplied(154, 28, 28, 232),
                )
            };
            draw_rescue_badge(
                &painter,
                Pos2::new(anchor.x, anchor.y - hh - 10.0),
                status_tag,
                cross_col,
                tag_bg,
                if c.rescue_requested && !c.recuperating_on_ground {
                    textures.get_or_load_icon(ctx, assets, "stonehearth/data/horde/materials/rescue_overlay/rescue.png")
                        .map(|tex| tex.id())
                } else { None },
            );
            //专用徽标已经显示救援阶段，不再叠加警报、饥饿或睡意气泡。
            continue;
        } else if c.hp < c.max_hp - 0.5 || in_combat || is_sel {
            let ratio = (c.hp / c.max_hp.max(1.0)).clamp(0.0, 1.0);
            let party_pip = c
                .party
                .and_then(|pi| world.town(c.owner).parties.get(pi as usize))
                .map(|p| Color32::from_rgb(p.color_rgb[0], p.color_rgb[1], p.color_rgb[2]));
            let hw = (if is_sel { 27.0 } else { 23.0 }) * px_scale;
            let hh = hw * (48.0 / 53.0);
            let heart_center = Pos2::new(anchor.x, anchor.y - hh * 0.5);
            draw_heart_sprite(
                ctx,
                &painter,
                textures,
                assets,
                heart_sprite_path(&PLAYER_HEARTS, ratio),
                heart_center,
                EguiVec2::new(hw, hh),
                Color32::WHITE,
                party_pip,
            );
            stack_y = hh + 4.0;
            heart_shown_w = hw;
        }

        if let CitizenTask::CraftWork { elapsed, duration, .. } = c.task
            && c.path.is_empty()
            && duration > 0.01
        {
            let ratio = (elapsed / duration).clamp(0.0, 1.0);
            draw_mini_bar(
                &painter,
                Pos2::new(anchor.x, anchor.y - stack_y - 4.0),
                34.0 * px_scale,
                4.2,
                ratio,
                Color32::from_rgb(96, 198, 248),
                Color32::from_rgba_unmultiplied(18, 28, 38, 215),
            );
            stack_y += 10.0;
        }

        //睡眠和吹哨按动作挂点投影，使用模型的实际朝向和缩放。
        let effect = match pose.anim_state {
            sh_sim::AnimState::Sleep if !c.is_incapacitated() && !c.task.resting_from_injury() => Some(&textures.sleep),
            sh_sim::AnimState::Whistle => Some(&textures.whistle),
            _ => None,
        };
        if let Some(effect) = effect && let Some(tex) = effect.frame(pose.anim_time) {
            pose = pose.styled(world, c);
            let key = crate::citizen_models::CitizenVisualKey::from_citizen(world, c);
            if let Some(&index) = models.citizen_variant_map.get(&key) {
                let tpl = &models.citizen_templates[index];
                let entity = Mat4::from_translation(pose.pos) * Mat4::from_rotation_y(pose.yaw)
                    * Mat4::from_scale(Vec3::splat(tpl.render_scale));
                let matrix = models.sample_citizen_part_matrix_for(tpl.rig_kind, &pose, entity, &effect.bone);
                let pos = matrix.w_axis.truncate();
                if let Some(origin) = project_to_screen(vp, pos, screen) {
                    let scale = 0.5 * screen.height() * vp.row(1).truncate().length() / (vp * pos.extend(1.0)).w;
                    let size = effect.size * scale;
                    let center = origin + egui::vec2(effect.offset.x, -effect.offset.y) * scale
                        - egui::vec2(0.0, size.y * 0.5 + stack_y);
                    painter.image(tex.id(), Rect::from_center_size(center, size), FULL_UV, Color32::WHITE);
                }
            }
            continue;
        }
        //没有主动气泡时提示严重饥饿或困倦。
        let bubble = c.bubble.or_else(|| {
            if matches!(c.hunger_level(world.resources.meal_rules()), HungerLevel::Famished | HungerLevel::Starving) {
                Some((BubbleKind::Hungry, 1.0))
            } else if !c.task.resting_from_injury() && c.effective_sleepiness(&world.resources) > world.resources.sleep_rules().thresholds.fatigued_thought_threshold {
                Some((BubbleKind::Sleepy, 1.0))
            } else {
                None
            }
        });
        if let Some((kind, remaining)) = bubble {
            let alpha = (remaining / 0.35).clamp(0.0, 1.0);
            let tint = Color32::from_rgba_unmultiplied(255, 255, 255, (alpha * 255.0).round() as u8);
            let bubble_side = (38.0 * px_scale).clamp(26.0, 50.0);
            //当同时有血量红心时按 thought_bubble_base 向右上方微移，避免重叠
            let shift_x = if heart_shown_w > 0.0 { heart_shown_w * 0.45 } else { 0.0 };
            let tail_anchor = Pos2::new(anchor.x + shift_x, anchor.y - stack_y);
            draw_vanilla_bubble(
                ctx,
                &painter,
                textures,
                assets,
                kind,
                tail_anchor,
                bubble_side,
                tint,
                world.sim_time,
                Some(c),
            );
        }
    }

    //宠物回应与家畜饥饿气泡共用头顶投影、裁剪和距离缩放。
    let pets = world.wild_critters.iter().filter_map(|w| {
        let bubble = w.pet?.speech().or_else(|| w.pet_hungry(&world.resources).then_some(BubbleKind::Hungry))?;
        Some((w.pos, bubble))
    });
    let herd = world.livestock.iter().filter_map(|a| {
        let bubble = a.speech().or_else(|| (!a.eating() && a.hungry(&world.resources)).then_some(BubbleKind::Hungry))?;
        Some((a.pos, bubble))
    });
    for (point, kind) in pets.chain(herd) {
        let pos = Vec3::from_array(point);
        let d2 = pos.distance_squared(eye);
        if d2 > max_dist2 || !cut.entity_visible(pos.floor().as_ivec3()) { continue; }
        let Some(anchor) = project_to_screen(vp, pos + Vec3::Y * 1.9, screen) else { continue };
        let side = (38.0 * 26.0 / d2.sqrt().max(7.0)).clamp(26.0, 50.0);
        draw_vanilla_bubble(ctx, &painter, textures, assets, kind, anchor, side, Color32::WHITE, world.sim_time, None);
    }

    //按当前守卫阶段标注闸门、龙王和龙蛋，破门后不再绘制闸门数字。
    for guard in world.visits().filter_map(|v| v.dragon_guard).filter(|g| g.visible()) {
        use sh_sim::campaigns_visitors::DragonGuard;
        for (p, height, label) in [
            Some((guard.king, 7.2, lang::trf("client.world_overlays.felix", &[format_args!("{:.0}", guard.king_hp), format_args!("{:.0}", DragonGuard::KING_HEALTH)]))),
            Some((guard.egg, 2.6, lang::tr("client.world_overlays.bronze_eggs").to_owned())),
            guard.gate_hp.map(|hp| (guard.gate, 5.1, lang::trf("client.world_overlays.gate", &[format_args!("{hp:.0}"), format_args!("{:.0}", DragonGuard::GATE_HEALTH)]))),
        ].into_iter().flatten() {
            let pos = Vec3::from_array(p);
            if pos.distance_squared(eye) > max_dist2 || !cut.entity_visible(pos.floor().as_ivec3()) { continue; }
            let Some(anchor) = project_to_screen(vp, pos + Vec3::Y * height, screen) else { continue };
            let threatened = world.hostiles.iter().any(|m| m.wave_id == guard.wave && m.hp > 0.0 && world.hostile_in_view(m)
                && Vec3::from_array(m.pos).distance_squared(pos) <= 144.0);
            let fg = if threatened { Color32::from_rgb(255, 146, 112) } else { Color32::from_rgb(255, 230, 157) };
            let text = painter.layout_no_wrap(label, FontId::proportional(14.0), fg);
            let rect = Rect::from_center_size(anchor, text.size() + EguiVec2::new(12.0, 6.0));
            painter.rect_filled(rect, 3.0, Color32::from_rgba_unmultiplied(31, 22, 25, 222));
            painter.galley(rect.min + EguiVec2::new(6.0, 3.0), text, fg);
        }
    }

    //敌军受嘲讽时，即使没有受到伤害也要显示头顶提示。
    let taunt_duration = assets.vanilla.constants.melee.taunt_hours * sh_sim::calendar::SIM_SECONDS_PER_HOUR;
    let display_delay = world.sim_time - motion.display_time(world.sim_time);
    let locked = match selected {
        Some(SelectedTarget::Citizen(id)) => world.citizens.by_id(id).filter(|c| c.owner == world.viewer)
            .and_then(|c| world.ordered_enemy(c)),
        Some(SelectedTarget::Party(i)) => world.town(world.viewer).parties.get(i as usize).and_then(|p| p.attack_target()),
        _ => None,
    };
    for m in &world.hostiles {
        if m.hp <= 0.0 || !world.hostile_on_map(m) {
            continue;
        }
        let pose = motion.sample(m.id, Pose::hostile(m));
        if !cut.entity_visible(pose.pos.floor().as_ivec3()) {
            continue;
        }
        let d2 = pose.pos.distance_squared(eye);
        let is_locked = locked == Some(m.id);
        let is_sel = is_locked || selected == Some(SelectedTarget::Hostile(m.id));
        if d2 > max_dist2 && !m.kind.is_boss() && !is_sel {
            continue;
        }
        let damaged = m.hp < m.max_hp - 0.5;
        let engaged = m.target_citizen.is_some() || m.attack_anim_timer > 0.0 || (m.raiding && d2 <= 58.0 * 58.0);
        let taunt = m.buffs.active.iter().find(|s| s.kind == sh_sim::buffs::BuffKind::KnightTaunted);
        if !damaged && !engaged && !m.kind.is_boss() && !is_sel && taunt.is_none() {
            continue;
        }
        if m.kind == sh_sim::MonsterKind::TitanGary { continue; }
        let y_off = if m.kind.is_boss() {
            (world.hostile_scale(m) * 35.0).max(5.0)
        } else {
            (world.hostile_scale(m) * 34.0).max(3.45)
        };
        let mut point = pose.pos + Vec3::Y * y_off;
        if m.kind.is_tentacle()
            && let Some(t) = world.campaigns.titan.tentacles.iter().find(|t| t.unit == m.id)
            && let Some(frame) = models.tentacle_frame(t, &assets.vanilla.tentacles, motion.display_time(world.sim_time)) {
            point = frame.bone("ATTOVERCOG").w_axis.truncate();
        }
        let Some(anchor) = project_to_screen(vp, point, screen) else {
            continue;
        };
        let px_scale = (26.0 / d2.sqrt().max(7.0)).clamp(0.70, 1.32);
        let ratio = (m.hp / m.max_hp.max(1.0)).clamp(0.0, 1.0);
        let hw = if m.kind.is_boss() {
            32.0 * px_scale
        } else if is_sel {
            27.0 * px_scale
        } else {
            23.0 * px_scale
        };
        let hh = hw * (48.0 / 53.0);
        let heart_center = Pos2::new(anchor.x, anchor.y - hh * 0.5);
        draw_heart_sprite(
            ctx,
            &painter,
            textures,
            assets,
            heart_sprite_path(&NPC_HEARTS, ratio),
            heart_center,
            EguiVec2::new(hw, hh),
            Color32::WHITE,
            None,
        );
        let mut top = anchor.y - hh;
        if m.kind.is_boss() || is_sel {
            let prefix = if is_locked { lang::tr("client.world_overlays.lock") } else { "" };
            let label = format!("{prefix}{}  {:.0}/{:.0}", m.kind.localized_label(), m.hp.max(0.0), m.max_hp);
            let fg = if m.kind.is_boss() {
                Color32::from_rgb(255, 224, 132)
            } else {
                Color32::from_rgb(255, 214, 206)
            };
            let galley = painter.layout_no_wrap(label, FontId::proportional(10.5), fg);
            let rect = Rect::from_center_size(
                Pos2::new(anchor.x, anchor.y - hh - 10.0),
                galley.size() + EguiVec2::new(8.0, 2.5),
            );
            painter.rect_filled(rect, 3.0, Color32::from_rgba_unmultiplied(46, 14, 14, 212));
            painter.galley(rect.min + EguiVec2::new(4.0, 1.2), galley, fg);
            top = rect.top();
        }
        let effect = &textures.alert;
        if let Some(status) = taunt
            && let Some(tex) = effect.frame((taunt_duration - status.remaining_secs - display_delay).max(0.0)) {
            //没有独立头顶挂点的模型沿用血量位置，标签和感叹号分层显示。
            let pos = if !m.kind.is_tentacle()
                && let Some(rc) = models.rigged_creature(world.hostile_model(m))
                && rc.rig.bones.contains_key(&effect.bone) {
                let entity = Mat4::from_translation(pose.pos) * Mat4::from_rotation_y(pose.yaw)
                    * Mat4::from_scale(Vec3::splat(world.hostile_scale(m)));
                let (clip, time, looping) = rc.hostile_clip(m, &pose, world.goblin_motion(m));
                rc.sample_clip(entity, &effect.bone, clip, time, looping).w_axis.truncate()
            } else { point };
            if let Some(origin) = project_to_screen(vp, pos, screen) {
                let scale = 0.5 * screen.height() * vp.row(1).truncate().length() / (vp * pos.extend(1.0)).w;
                let size = effect.size * scale;
                let center = Pos2::new(origin.x, origin.y.min(top - 2.0) - size.y * 0.5)
                    + egui::vec2(effect.offset.x, -effect.offset.y) * scale;
                painter.image(tex.id(), Rect::from_center_size(center, size), FULL_UV, Color32::WHITE);
            }
        }
    }

    //在选中的建筑上方显示施工进度。
    if let Some(SelectedTarget::Building(bid)) = selected
        && let Some(site) = world.building(bid)
        && !matches!(site.phase, ConstructionPhase::Completed | ConstructionPhase::Demolishing)
    {
        let center = site.origin.as_vec3() + Vec3::new(site.size.x as f32 * 0.5, site.size.y as f32 + 1.5, site.size.z as f32 * 0.5);
        if let Some(anchor) = project_to_screen(vp, center, screen) {
            let pct = site.placed_voxel_count() as f32 / site.voxels.len().max(1) as f32;
            draw_mini_bar(
                &painter,
                anchor,
                64.0,
                6.0,
                pct,
                Color32::from_rgb(88, 186, 244),
                Color32::from_rgba_unmultiplied(16, 24, 34, 215),
            );
        }
    }

    //本城缺料工位使用燃料提示，防御设施只在选中或需要维护时显示耐久和剩余次数。
    for f in &world.furniture {
        if !f.built { continue; }
        let fuel = f.storage.as_ref().and_then(|s| s.fuel.as_ref())
            .filter(|_| f.owner == world.viewer && !f.should_restock);
        let empty = fuel.is_some_and(|bin| !bin.ready(&world.resources.fuels[&bin.station]));
        if (fuel.is_none() && !f.is_repairable()) || !cut.entity_visible(f.cell) {
            continue;
        }
        let is_sel = selected == Some(SelectedTarget::Furniture(f.id));
        if f.pos.distance_squared(eye) > max_dist2 && !is_sel {
            continue;
        }
        if let Some(bin) = fuel && world.terrain_visible(f.pos)
            && buildings.fixture_visible(f, assets.catalog.get(&f.uri)) && models.entity_mesh(&f.uri).is_some()
            && !world.dismantling_fixture(f)
            && let Some(anchor) = project_to_screen(vp, f.work_surface(&world.resources) + Vec3::Y * 0.45, screen)
            && screen.contains(anchor) {
            let rule = &world.resources.fuels[&bin.station];
            let batches = bin.units(rule) / u32::from(rule.per_use);
            //用工位本身而非抬高后的图标检查遮挡，避免地底设施的提示穿出地表。
            let visible = (empty || is_sel || batches == 1) && labels::unobstructed(world, cut, eye, f.pos + Vec3::Y * 0.5);
            if visible {
                let (label, color) = if empty { (lang::tr("ui.hud.fuel_shortage").to_owned(), Color32::LIGHT_RED) }
                    else { (lang::trf("ui.hud.fuel_batches_left", &[format_args!("{batches}")]), Color32::GOLD) };
                let galley = painter.layout_no_wrap(label, crate::ui_game_skin::control_font(14.0), color);
                let center = if empty { anchor - egui::vec2(0.0, 24.0) } else { anchor };
                let r = Rect::from_center_size(center, galley.size());
                painter.rect_filled(r.expand2(egui::vec2(5.0, 2.0)), 2.0, Color32::from_black_alpha(220));
                painter.galley(r.min, galley, color);
            }
            if empty && visible {
                let icon = world.ace_enabled().then(|| textures.get_or_load_icon(ctx, assets,
                    "stonehearth_ace/data/horde/materials/requires_fuel_overlay/fuel.png")).flatten();
                let rect = Rect::from_center_size(anchor, EguiVec2::splat(30.0));
                painter.rect_filled(rect, 5.0, Color32::from_rgba_unmultiplied(108, 37, 12, 235));
                painter.rect_stroke(rect, 5.0, (1.5, Color32::GOLD), egui::StrokeKind::Inside);
                if let Some(icon) = icon {
                    painter.image(icon.id(), rect.shrink(2.0), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                } else {
                    painter.text(anchor, egui::Align2::CENTER_CENTER, "!", FontId::proportional(22.0), Color32::GOLD);
                }
            }
        }
        if !f.is_repairable() { continue; }
        let max_hp = f.max_hp.max(1.0);
        let damaged = f.hp < max_hp;
        let threshold = world.resources.vanilla.as_ref().expect_text("client.world_overlays.need_job_chart_body_tip").constants.engineer.threshold;
        if !is_sel && !f.needs_engineer_service(threshold) {
            continue;
        }
        let Some(anchor) = project_to_screen(vp, f.pos + Vec3::Y * 2.5, screen) else {
            continue;
        };
        if damaged || is_sel {
            draw_mini_bar(
                &painter,
                Pos2::new(anchor.x, anchor.y - 6.0),
                32.0,
                4.0,
                (f.hp / max_hp).clamp(0.0, 1.0),
                Color32::from_rgb(84, 212, 112),
                Color32::from_rgba_unmultiplied(18, 22, 26, 200),
            );
        }
        if f.max_ammo > 0 {
            draw_mini_bar(
                &painter,
                anchor,
                32.0,
                3.5,
                (f.ammo as f32 / f.max_ammo as f32).clamp(0.0, 1.0),
                Color32::from_rgb(245, 198, 66),
                Color32::from_rgba_unmultiplied(24, 20, 14, 200),
            );
        }
    }

    //用小队颜色标出地图上的战旗。
    for (target, player, party, pos) in crate::ui::ownership::flags(world) {
        if !cut.entity_visible(pos.floor().as_ivec3()) {
            continue;
        }
        let is_sel = selected == Some(target);
        if pos.distance_squared(eye) > 130.0 * 130.0 && !is_sel {
            continue;
        }
        if let Some(anchor) = project_to_screen(vp, pos + Vec3::Y * 3.4, screen) {
            let order_tag = match party.order {
                sh_sim::PartyOrder::Defend(_) => lang::tr("client.world_overlays.guard"),
                sh_sim::PartyOrder::Attack(_) => lang::tr("client.world_overlays.attack"),
                sh_sim::PartyOrder::Move(_) => lang::tr("client.world_overlays.march"),
                sh_sim::PartyOrder::Patrol(_) => lang::tr("client.world_overlays.patrol"),
                sh_sim::PartyOrder::Siege { .. } | sh_sim::PartyOrder::Hunt(_) | sh_sim::PartyOrder::None => continue,
            };
            let (label, [r, g, b]) = if world.players.len() > 1 {
                (format!("{} · {} · {order_tag}", player.display_name, party.name), player.color_rgb)
            } else { (format!("{} · {order_tag}", party.name), party.color_rgb) };
            let col = Color32::from_rgb(r, g, b);
            let galley = painter.layout_no_wrap(label, FontId::proportional(11.5), Color32::WHITE);
            let rect = Rect::from_center_size(anchor, galley.size() + EguiVec2::new(14.0, 5.0));
            painter.rect_filled(rect, 4.0, Color32::from_rgba_unmultiplied(22, 22, 26, 222));
            painter.rect_filled(
                Rect::from_min_size(rect.min, EguiVec2::new(4.0, rect.height())),
                2.0,
                col,
            );
            painter.rect_stroke(
                rect,
                4.0,
                Stroke::new(if is_sel { 1.8_f32 } else { 1.1_f32 }, col),
                egui::StrokeKind::Outside,
            );
            painter.galley(rect.min + EguiVec2::new(8.0, 2.5), galley, Color32::WHITE);
        }
    }

    for ping in &world.signal_pings {
        let pos = Vec3::from_array(ping.pos) + Vec3::Y * 5.0;
        if let Some(anchor) = project_to_screen(vp, pos, screen) {
            let [r, g, b] = ping.color_rgb;
            let label = painter.layout_no_wrap(lang::trf("client.world_overlays.signal", &[format_args!("{}", ping.sender_name)]), FontId::proportional(13.0), Color32::WHITE);
            let rect = Rect::from_center_size(anchor, label.size() + EguiVec2::new(12.0, 6.0));
            painter.rect_filled(rect, 3.0, Color32::from_black_alpha(205));
            painter.rect_stroke(rect, 3.0, Stroke::new(1.5_f32, Color32::from_rgb(r, g, b)), egui::StrokeKind::Outside);
            painter.galley(rect.min + EguiVec2::new(6.0, 3.0), label, Color32::WHITE);
        }
    }

    //敌方营地名牌、停火徽标和来访旅人名牌。
    for camp in world.known_enemy_camps() {
        let base = Vec3::from_array(camp.center);
        if !cut.entity_visible(base.floor().as_ivec3()) || base.distance_squared(eye) > 130.0 * 130.0 {
            continue;
        }
        let alive_props = camp.alive_props();
        let total_props = camp.props.len();
        if let Some(anchor) = project_to_screen(vp, base + Vec3::Y * 5.2, screen) {
            let label = if camp.peaceful_truce {
                lang::trf("client.world_overlays.cease_fire", &[format_args!("{}", camp.name)])
            } else if let Some((_, minutes)) = world.scout_cage(camp.id) {
                lang::trf("client.world_overlays.count_wolves_down", &[format_args!("{}", camp.name),
                            format_args!("{}", minutes / 60),
                            format_args!("{:02}", minutes % 60)])
            } else if total_props > 0 {
                lang::trf("client.world_overlays.buildings", &[format_args!("{}", camp.name), format_args!("{alive_props}"), format_args!("{total_props}")])
            } else {
                lang::resolve_text(&camp.name)
            };
            let bg = if camp.peaceful_truce {
                Color32::from_rgba_unmultiplied(28, 62, 46, 205)
            } else {
                Color32::from_rgba_unmultiplied(92, 24, 24, 210)
            };
            let fg = if camp.peaceful_truce {
                Color32::from_rgb(168, 240, 184)
            } else {
                Color32::from_rgb(255, 214, 186)
            };
            let galley = painter.layout_no_wrap(label, FontId::proportional(11.0), fg);
            let rect = Rect::from_center_size(anchor, galley.size() + EguiVec2::new(10.0, 4.0));
            painter.rect_filled(rect, 4.0, bg);
            painter.galley(rect.min + EguiVec2::new(5.0, 2.0), galley, fg);
        }
        if !camp.peaceful_truce {
            for (pi, prop) in camp.props.iter().enumerate() {
                if prop.hp <= 0.0 || prop.hp >= prop.max_hp - 0.5 {
                    continue;
                }
                let ppos = camp.prop_world_pos(&world.terrain, pi);
                if ppos.distance_squared(eye) > max_dist2 || !world.terrain_visible(ppos) {
                    continue;
                }
                if let Some(anchor) = project_to_screen(vp, ppos + Vec3::Y * 3.2, screen) {
                    let ratio = (prop.hp / prop.max_hp.max(1.0)).clamp(0.0, 1.0);
                    draw_heart_sprite(
                        ctx,
                        &painter,
                        textures,
                        assets,
                        heart_sprite_path(&NPC_HEARTS, ratio),
                        Pos2::new(anchor.x, anchor.y - 10.0),
                        EguiVec2::new(22.0, 20.0),
                        Color32::from_rgb(255, 210, 150),
                        None,
                    );
                }
            }
        }
    }
    for tr in &world.travelers {
        let pose = motion.sample(tr.id, Pose::traveler(tr));
        if !cut.entity_visible(pose.pos.floor().as_ivec3()) {
            continue;
        }
        let is_sel = selected == Some(SelectedTarget::Traveler(tr.id));
        if pose.pos.distance_squared(eye) > 65.0 * 65.0 && !is_sel {
            continue;
        }
        if let Some(anchor) = project_to_screen(vp, pose.pos + Vec3::Y * 3.65, screen) {
            let label = lang::trf("client.world_overlays.travelers", &[format_args!("{}", tr.name)]);
            let fg = Color32::from_rgb(255, 232, 140);
            let galley = painter.layout_no_wrap(label, FontId::proportional(10.5), fg);
            let rect = Rect::from_center_size(anchor, galley.size() + EguiVec2::new(8.0, 3.0));
            painter.rect_filled(rect, 4.0, Color32::from_rgba_unmultiplied(44, 34, 20, 198));
            painter.galley(rect.min + EguiVec2::new(4.0, 1.5), galley, fg);
        }
    }
    labels::draw(ctx, textures, assets, world, motion, cut, vp, eye);
}

//绘制 8 扇区心形血量精灵，并可选附加小队色标棱块
#[allow(clippy::too_many_arguments)]
fn draw_heart_sprite(
    ctx: &egui::Context,
    painter: &egui::Painter,
    textures: &mut UiTextures,
    assets: &AssetDatabase,
    vfs_path: &str,
    center: Pos2,
    size: EguiVec2,
    tint: Color32,
    party_pip: Option<Color32>,
) {
    let rect = Rect::from_center_size(center, size);
    if let Some(tex) = textures.get_or_load_icon(ctx, assets, vfs_path) {
        painter.image(tex.id(), rect, HEART_UV, tint);
    }
    if let Some(pip_col) = party_pip {
        let pip = Rect::from_center_size(
            Pos2::new(rect.left() - 5.5, center.y + 1.0),
            EguiVec2::splat(7.0),
        );
        painter.rect_filled(pip, 1.5, pip_col);
        painter.rect_stroke(
            pip,
            1.5,
            Stroke::new(1.1_f32, Color32::from_rgba_unmultiplied(12, 14, 18, 235)),
            egui::StrokeKind::Outside,
        );
    }
}

//绘制思绪气泡、对话结语或警戒感叹号。
#[allow(clippy::too_many_arguments)]
fn draw_vanilla_bubble(
    ctx: &egui::Context,
    painter: &egui::Painter,
    textures: &mut UiTextures,
    assets: &AssetDatabase,
    kind: BubbleKind,
    tail_anchor: Pos2,
    side: f32,
    tint: Color32,
    sim_time: f32,
    speaker: Option<&sh_sim::Citizen>,
) {
    match kind {
        BubbleKind::Alert => {
            let alert = &textures.alert;
            let size = alert.size * (side * 0.92 / alert.size.y);
            let rect = Rect::from_center_size(tail_anchor - egui::vec2(0.0, size.y * 0.5), size);
            painter.image(alert.looping_frame(sim_time).id(), rect, FULL_UV, tint);
        }
        BubbleKind::PetHeart | BubbleKind::PetChicken | BubbleKind::PetPelt | BubbleKind::PetSurprise => {
            let background = if kind == BubbleKind::PetHeart {
                "stonehearth/data/horde/materials/thoughts/conversation/positive_empty_512.png"
            } else {
                "stonehearth/data/horde/materials/thoughts/conversation/neutral_empty_512.png"
            };
            let foreground = match kind {
                BubbleKind::PetHeart => "stonehearth/data/horde/materials/thoughts/conversation/foreground/heart.png",
                BubbleKind::PetChicken => "stonehearth/data/horde/materials/thoughts/conversation/foreground/chicken_leg.png",
                BubbleKind::PetPelt => "stonehearth/entities/resources/pelt/rabbit_pelt/rabbit_pelt.png",
                _ => "stonehearth/data/horde/materials/thoughts/conversation/foreground/exclamation_yellow.tga",
            };
            let rect = Rect::from_min_size(tail_anchor - EguiVec2::new(side * 0.56, side), EguiVec2::splat(side));
            let center = rect.center() - EguiVec2::new(0.0, side * 0.10);
            let icon = Rect::from_center_size(center, EguiVec2::splat(side * 0.53));
            for (bounds, path) in [(rect, background), (icon, foreground)] {
                if let Some(tex) = textures.get_or_load_icon(ctx, assets, path) {
                    painter.image(tex.id(), bounds, FULL_UV, tint);
                }
            }
        }
        BubbleKind::Conversation(cue) => {
            if let Some(c) = speaker {
                let (frame, foreground) = conversation::layers(c, assets, cue);
                let rect = Rect::from_min_size(tail_anchor - EguiVec2::new(side * 0.56, side), EguiVec2::splat(side));
                let center = rect.center() - EguiVec2::new(0.0, side * 0.10);
                let icon = Rect::from_center_size(center, EguiVec2::splat(side * 0.55));
                if let Some(tex) = textures.get_or_load_icon(ctx, assets, &frame) {
                    painter.image(tex.id(), rect, FULL_UV, tint);
                }
                if let Some(tex) = textures.subject_icon(ctx, assets, &foreground) {
                    painter.image(tex.id(), icon, FULL_UV, tint);
                }
            }
        }
        BubbleKind::ChatPositive | BubbleKind::ChatNeutral | BubbleKind::ChatNegative => {
            let path = match kind {
                BubbleKind::ChatPositive => SPEECH_POS,
                BubbleKind::ChatNeutral => SPEECH_NEU,
                _ => SPEECH_NEG,
            };
            //对话气泡尖角位于底部 x=0.56 处，令尖角准确指向居民头顶
            let rect = Rect::from_min_size(
                Pos2::new(tail_anchor.x - side * 0.56, tail_anchor.y - side),
                EguiVec2::splat(side),
            );
            if let Some(tex) = textures.get_or_load_icon(ctx, assets, path) {
                painter.image(tex.id(), rect, FULL_UV, tint);
            }
        }
        BubbleKind::Hungry | BubbleKind::Sleepy | BubbleKind::Admire { .. } => {
            let (background, fg_path, fg_ratio) = match kind {
                BubbleKind::Admire { item, loved } => {
                    let def = assets.resources.get(item);
                    let icon = def.icon_path.as_deref().unwrap_or(&def.qb_path);
                    (if loved { THOUGHT_LOVE } else { THOUGHT_LIKE }, icon, 0.56_f32)
                }
                BubbleKind::Hungry => (THOUGHT_BG, ICON_HUNGRY, 0.46_f32),
                _ => (THOUGHT_BG, ICON_SLEEPY, 0.44_f32),
            };
            //thought_empty_512.png 底部云点位于 x=0.56，云框居中于 (0.46, 0.34)
            let rect = Rect::from_min_size(
                Pos2::new(tail_anchor.x - side * 0.56, tail_anchor.y - side),
                EguiVec2::splat(side),
            );
            if let Some(bg) = textures.get_or_load_icon(ctx, assets, background) {
                painter.image(bg.id(), rect, FULL_UV, tint);
            }
            if let Some(fg) = textures.subject_icon(ctx, assets, fg_path) {
                let icon_center = Pos2::new(rect.left() + side * 0.46, rect.top() + side * 0.34);
                let icon_rect = Rect::from_center_size(icon_center, EguiVec2::splat(side * fg_ratio));
                painter.image(fg.id(), icon_rect, FULL_UV, tint);
            }
        }
    }
}

//已呼救的伤员显示请求图标，其他阶段用颜色区分。
fn draw_rescue_badge(
    painter: &egui::Painter,
    center: Pos2,
    label: &str,
    cross_col: Color32,
    bg: Color32,
    request: Option<egui::TextureId>,
) {
    let galley = painter.layout_no_wrap(label.to_owned(), FontId::proportional(10.5), Color32::WHITE);
    let cross_w = if request.is_some() { 15.0 } else { 10.0 };
    let total = EguiVec2::new(galley.size().x + cross_w + 10.0, galley.size().y + 4.0);
    let rect = Rect::from_center_size(center, total);
    painter.rect_filled(rect, 4.0, bg);
    painter.rect_stroke(
        rect,
        4.0,
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 224, 180, 180)),
        egui::StrokeKind::Outside,
    );
    let cc = Pos2::new(rect.left() + 3.0 + cross_w * 0.5, rect.center().y);
    if let Some(icon) = request {
        painter.image(icon, Rect::from_center_size(cc, EguiVec2::splat(cross_w)),
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
    } else {
        painter.rect_filled(Rect::from_center_size(cc, EguiVec2::new(7.0, 2.2)), 0.5, cross_col);
        painter.rect_filled(Rect::from_center_size(cc, EguiVec2::new(2.2, 7.0)), 0.5, cross_col);
    }
    painter.galley(Pos2::new(rect.left() + cross_w + 5.0, rect.top() + 2.0), galley, Color32::WHITE);
}

fn draw_mini_bar(
    painter: &egui::Painter,
    center: Pos2,
    width: f32,
    height: f32,
    ratio: f32,
    fill: Color32,
    bg: Color32,
) {
    let rect = Rect::from_center_size(center, EguiVec2::new(width, height));
    painter.rect_filled(rect, 2.0, bg);
    let fill_w = (width * ratio.clamp(0.0, 1.0)).max(0.0);
    if fill_w > 0.5 {
        let fill_rect = Rect::from_min_size(rect.min, EguiVec2::new(fill_w, height));
        painter.rect_filled(fill_rect, 2.0, fill);
    }
    painter.rect_stroke(
        rect,
        2.0,
        Stroke::new(0.9_f32, Color32::from_rgba_unmultiplied(12, 14, 18, 210)),
        egui::StrokeKind::Outside,
    );
}

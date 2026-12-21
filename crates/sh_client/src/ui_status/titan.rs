use std::collections::VecDeque;
use egui::{Align2, Color32, Context, Painter, Pos2, Rect, Vec2};
use sh_assets::{AssetDatabase, i18n as lang};
use sh_sim::{GameWorld, MonsterKind};

use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{border_image, control_font};
use crate::ui_shell_kit::paint_outlined_text;

//用现实时间补间血条。伤害立刻生效，黄色残条排队回落。
#[derive(Default)]
pub(crate) struct StormMeter {
    start: Option<f64>,
    health: f32,
    yellow: f32,
    changes: VecDeque<(f64, f32)>,
}

impl StormMeter {
    //读档遇到非满血时直接使用当前进度，不重播出场动画。
    fn sample(&mut self, now: f64, health: f32) -> (f32, f32) {
        let start = self.start.get_or_insert_with(|| {
            self.health = health;
            self.yellow = health;
            now
        });
        if health == 1.0 {
            self.yellow = ((now - *start) / 12.1).min(1.0) as f32;
            return (((now - *start) / 12.0).min(1.0) as f32, self.yellow);
        }
        if health < self.health {
            let begin = self.changes.back().map_or(now + 2.5, |(prev, _)| (now + 2.5).max(prev + 0.7));
            self.changes.push_back((begin, health));
        } else if health > self.health {
            self.changes.clear();
            self.yellow = health;
        }
        self.health = health;
        while let Some(&(at, target)) = self.changes.front() {
            if now < at + 0.7 {
                let t = ((now - at) / 0.7).max(0.0) as f32;
                return (health, self.yellow + (target - self.yellow) * t);
            }
            self.yellow = target;
            self.changes.pop_front();
        }
        (health, self.yellow)
    }

    //使用日月钟的绘制层，不创建覆盖地图输入的窗口。
    pub(super) fn draw(&mut self, ctx: &Context, painter: &Painter, tex: &mut UiTextures, assets: &AssetDatabase,
                       world: &GameWorld, top: f32) -> Rect {
        let screen = ctx.screen_rect();
        let painter = ctx.layer_painter(painter.layer_id());
        let corner = screen.right_top() + Vec2::new(0.0, (top + 4.0 - 31.0).max(0.0));
        let crisis = &world.campaigns.titan;
        let hp = world.hostiles.iter().find(|m| m.kind == MonsterKind::TitanGary)
            .map_or_else(|| if crisis.arriving() { 1.0 } else { 0.0 }, |m| (m.hp / m.max_hp).clamp(0.0, 1.0));
        let (purple, yellow) = self.sample(ctx.input(|i| i.time), hp);
        let width = 560.0_f32.min((screen.width() - 164.0).max(40.0));
        let outer = Rect::from_min_size(corner + Vec2::new(-148.0 - width, 31.0), Vec2::new(width + 24.0, 51.0));
        if let Some(frame) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/game/unit_frame/images/frame.png") {
            border_image(&painter, outer, &frame, [10.0, 10.0, 10.0, 9.0], [12.0; 4], 10.0, Color32::WHITE);
        }
        let bar = outer.shrink(12.0);
        for (fraction, color) in [(yellow, Color32::from_rgb(255, 241, 122)), (purple, Color32::from_rgb(152, 80, 181))] {
            let left = bar.right() - fraction * bar.width();
            let fill = Rect::from_min_max(Pos2::new(left, bar.top()), bar.right_bottom());
            if !fill.is_positive() { continue; }
            painter.rect_filled(fill, 2.0, color);
            for edge in 0..5 {
                let inner = fill.shrink(edge as f32);
                if !inner.is_positive() { break; }
                painter.rect_stroke(inner, 2.0, (1.0, Color32::from_black_alpha(102 - 20 * edge)), egui::StrokeKind::Inside);
            }
        }
        //称号和本名是嵌套词条，先按客户端语言展开，再测量丝带宽度。
        let label = lang::resolve_text(&crisis.name);
        let base_size = painter.layout_no_wrap(label.clone(), control_font(24.0), Color32::WHITE).size().x;
        let name_w = (base_size + 64.0).min(width);
        let name = Rect::from_min_size(corner + Vec2::new(-137.0 - name_w, 56.0), Vec2::new(name_w, 40.0));
        if let Some(bg) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/game/unit_frame/images/name-bg.png") {
            let cuts = [32.0, 4.0, 32.0, 4.0];
            border_image(&painter, name, &bg, cuts, cuts, 10.0, Color32::WHITE);
        }
        //长称号或窄屏时缩字并留出左右丝带边，避免压边和裁断。
        let pad = (name_w * 0.25).min(24.0);
        let avail = (name_w - pad * 2.0).max(16.0);
        let font_px = if base_size > avail {
            (24.0 * (avail / base_size.max(1.0))).clamp(12.0, 24.0)
        } else {
            24.0
        };
        let text_clip = name.shrink2(Vec2::new(pad, 2.0)).intersect(screen);
        paint_outlined_text(
            &painter.with_clip_rect(text_clip),
            name.center(),
            Align2::CENTER_CENTER,
            &label,
            control_font(font_px),
            Color32::from_gray(235),
            1.6,
        );
        outer.union(name)
    }
}

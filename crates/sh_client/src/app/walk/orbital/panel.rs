use super::{Align2, Color32, Console, DT, GOLD, GameWorld, INK, Kind, Painter, RED, Rect, control_font, vec2};
use egui::{Pos2, Shape, Stroke, Vec2};

//矢量箭头避免中文字体缺字，当前输入的最后一位稍微放大。
pub(super) fn arrow(p: &Painter, at: Pos2, key: u8, size: f32, color: Color32) {
    let up = match key { b'w' => -Vec2::Y, b'a' => -Vec2::X, b's' => Vec2::Y, _ => Vec2::X };
    let side = vec2(-up.y, up.x);
    let point = |x, y| at + (up * y + side * x) * size;
    p.add(Shape::convex_polygon(vec![point(0.0, 1.0), point(-1.0, -0.1), point(1.0, -0.1)], color, Stroke::NONE));
    p.line_segment([point(0.0, 0.0), point(0.0, -1.0)], (size * 0.72, color));
}

//用落弹、光束、云团和电弧区分用途，重炮以炮管数量与口径区分。
fn symbol(p: &Painter, k: Kind, c: Pos2, s: f32, color: Color32) {
    let pt = |x,y| c + vec2(x,y) * s;
    let line = |a,b,width| { p.line_segment([a,b], (width * s, color)); };
    match k {
        Kind::Gas | Kind::Smoke => {
            for (x,y) in [(-6.0,2.0),(0.0,-3.0),(6.0,2.0)] {
                p.circle_stroke(pt(x,y), s * 4.4, (1.7*s,color));
            }
            if k == Kind::Gas { line(pt(-4.0,8.5),pt(4.0,8.5),2.0); }
        }
        Kind::Ems => {
            for i in [-4.0, 4.0] {
                p.add(Shape::line(vec![pt(i+3.0,-10.0),pt(i-2.0,0.0),pt(i+2.0,0.0),pt(i-3.0,10.0)],(2.4*s,color)));
            }
        }
        Kind::Airburst | Kind::Confetti => {
            for i in 0..8 {
                let v = Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_4) * s;
                line(c+v*3.5,c+v*10.0,2.2);
            }
            if k == Kind::Confetti { p.circle_filled(c, 2.0*s, color); }
        }
        Kind::Laser | Kind::Rail | Kind::Precision => {
            let width = match k { Kind::Laser => 4.5, Kind::Rail => 1.5, _ => 3.0 };
            line(pt(6.0,-10.0),pt(-2.0,4.0),width);
            p.circle_stroke(pt(-2.0,4.0),4.1*s,(1.5*s,color));
            if k == Kind::Rail { line(pt(2.0,-10.0),pt(-3.0,-1.0),1.4); }
            if k == Kind::Precision { line(pt(-11.0,4.0),pt(7.0,4.0),1.4); }
        }
        Kind::Walking => {
            for y in [-6.0,0.0,6.0] {
                p.add(Shape::line(vec![pt(-8.0,y+2.0),pt(0.0,y-2.0),pt(8.0,y+2.0)],(2.1*s,color)));
            }
        }
        _ => {
            let width = match k { Kind::Heavy => 4.0, Kind::Gatling => 1.35, _ => 2.55 };
            for x in [-6.0,0.0,6.0] {
                line(pt(x+3.5,-9.0),pt(x-2.0,3.0),width);
                if k == Kind::Napalm { line(pt(x-2.0,7.0),pt(x,3.5),2.3); }
                else { p.circle_filled(pt(x-3.5,7.0),1.8*s,color); }
            }
        }
    }
}

impl Console {
    //固定名称与冷却列，方向码独占第二行。筛选时第一条始终留在原位。
    pub(super) fn panel(&self, p: &Painter, world: &GameWorld, screen: Rect, s: f32, now: f64) {
        let at = screen.left_top() + vec2(22.0, 26.0) * s;
        let pos = |x,y| at + vec2(x,y) * s;
        let rect = |x,y,w,h| Rect::from_min_size(pos(x,y),vec2(w,h)*s);
        let title = |x, text: &str, tint| {
            p.text(pos(x,17.0),Align2::LEFT_CENTER,text, control_font(15.0*s),tint);
        };
        if !self.open {
            p.rect_filled(rect(0.0,0.0,159.0,34.0),1,INK);
            title(11.0,"左 Ctrl", GOLD);
            title(68.0,"轨道战备",Color32::WHITE);
            return;
        }
        let strikes = &world.resources.orbit.as_ref().unwrap().strikes;
        let rows = strikes.iter().filter(|(_,d)| d.code.starts_with(&self.code));
        let h = 40.0 + 44.0 * rows.clone().count() as f32;
        p.rect_filled(rect(0.0,0.0,273.0,h),1,INK);
        p.rect_filled(rect(0.0,0.0,273.0,2.0),0,GOLD);
        title(12.0,"轨道战备", GOLD);
        if let Some((_,msg)) = self.error.as_ref().filter(|(until,_)| *until > now) {
            title(110.0,msg, RED);
        } else {
            title(121.0,"W  A  S  D   输入方向", Color32::WHITE);
        }
        for (i, (&kind, d)) in rows.enumerate() {
            let y = 36.0 + i as f32 * 44.0;
            let wait = world.orbit.remaining(world.viewer, kind, world.tick_count);
            let muted = Color32::from_rgb(153,166,179);
            let tint = if wait > 0 { muted } else if kind == Kind::Confetti { GOLD } else { RED };
            let color = if wait > 0 { muted } else { Color32::WHITE };
            p.line_segment([pos(10.0,y),pos(263.0,y)],(1.0,Color32::from_white_alpha(37)));
            symbol(p, kind, pos(24.0,y+22.0), s, tint);
            p.text(pos(48.0,y+12.0),Align2::LEFT_CENTER,&d.name,control_font(15.0*s),color);
            if wait > 0 {
                let sec = (wait as f32 * DT).ceil() as u32;
                p.text(pos(260.0,y+22.0),Align2::RIGHT_CENTER,format!("{}:{:02}",sec/60,sec%60),
                    control_font(15.0*s),muted);
            }
            for (j, key) in d.code.bytes().enumerate() {
                let pulse = if self.code.len() == j+1 { (1.0 - (now-self.pulse) as f32*6.0).max(0.0) } else { 0.0 };
                arrow(p,pos(54.0+j as f32*19.0,y+31.0),key,(6.0+1.8*pulse)*s,if j<self.code.len() { GOLD } else { color });
            }
        }
    }
}

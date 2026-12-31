use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, vec2};

//用棱角护腕、分节手套和环形发光带组成第一人称持球姿势，举球时避开准星。
pub(super) fn draw(p: &Painter, screen: Rect, scale: f32, raise: f32, equip: f32) {
    let s = scale * (1.0 + 0.14 * raise);
    let center = screen.right_bottom() - vec2(186.0 - 47.0 * raise, 164.0 + raise * 89.0 - 260.0 * (1.0-equip).powi(2)) * scale;
    let at = |x: f32,y: f32| center + vec2(x - 0.22*y, y + 0.22*x) * s;
    let rgb = Color32::from_rgb;
    let edge = rgb(12,18,24);
    let shell = rgb(49,61,72);
    let plate = rgb(87,99,106);
    let poly = |pts: &[(f32,f32)], tint| {
        p.add(Shape::convex_polygon(pts.iter().map(|&(x,y)| at(x,y)).collect(),tint,(1.5*s,edge)));
    };
    poly(&[(7.0,69.0),(83.0,8.0),(397.0,225.0),(188.0,310.0)],edge);
    poly(&[(47.0,118.0),(124.0,55.0),(382.0,246.0),(203.0,294.0)],shell);
    poly(&[(83.0,95.0),(121.0,56.0),(344.0,222.0),(224.0,245.0)],plate);
    poly(&[(50.0,110.0),(112.0,50.0),(131.0,63.0),(61.0,126.0)],rgb(224,156,38));
    poly(&[(-48.0,40.0),(29.0,-34.0),(86.0,-18.0),(108.0,49.0),(38.0,107.0),(-12.0,85.0)],shell);
    let finger = |a: Pos2,b: Pos2,w: f32,tint| {
        p.line_segment([a,b],(w*s,edge));
        p.line_segment([a,b],((w-4.0)*s,tint));
        p.line_segment([a-vec2(4.0,4.0)*s,b-vec2(4.0,4.0)*s],(2.0*s,plate));
    };
    for i in 0..3 {
        let x = i as f32*15.0;
        finger(at(48.0+x,6.0),at(26.0+x,-54.0+x*0.48),23.0,shell);
    }
    p.circle_filled(center,61.0*s,edge);
    let ring = |i: f32, r: f32| at(r*(i*0.523599).cos(),r*(i*0.523599).sin());
    for i in 0..12 {
        let a = i as f32;
        let c = [38,30,47,65,73,83,118,147,116,94,78,50][i];
        p.add(Shape::convex_polygon(vec![ring(a,58.0),ring(a+1.0,58.0),ring(a+1.0,37.0),ring(a,37.0)],
            rgb(c,c+7,c+11),Stroke::new(1.0*s,edge)));
    }
    p.circle_filled(center,37.0*s,shell);
    p.circle_filled(center,26.0*s,edge);
    p.circle_stroke(center,20.0*s,(3.0*s,plate));
    poly(&[(-58.0,-11.0),(58.0,-11.0),(59.0,10.0),(-59.0,10.0)],edge);
    for (w,alpha) in [(32.0,28),(18.0,48),(9.0,215)] {
        p.line_segment([at(-56.0,0.0),at(56.0,0.0)],(w*s,Color32::from_rgba_unmultiplied(255,31,10,alpha)));
    }
    p.line_segment([at(-53.0,-1.0),at(53.0,-1.0)],(2.5*s,rgb(255,215,176)));
    p.circle_filled(center,12.0*s,edge);
    p.circle_filled(center,8.0*s,rgb(255,58,24));
    p.circle_filled(center,4.2*s,rgb(255,240,205));
    finger(at(-36.0,55.0),at(-61.0,23.0),29.0,shell);
    finger(at(-61.0,23.0),at(-59.0,-7.0),27.0,plate);
    for i in 0..3 {
        let y = i as f32*22.0;
        finger(at(78.0,-22.0+y),at(48.0,-16.0+y),21.0,shell);
    }
}

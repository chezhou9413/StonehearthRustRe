@group(0) @binding(0) var selections: texture_2d<f32>;

//全屏三角形覆盖本帧场景。
@vertex fn screen_vs(@builtin(vertex_index) vertex: u32) -> @builtin(position) vec4<f32> {
    let x = f32((vertex << 1u) & 2u);
    let y = f32(vertex & 2u);
    return vec4(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
}

//原版先补上同色形体中横向夹在两像素间的窄缝。
fn repaired(p: vec2<i32>, largest: vec2<i32>) -> vec4<f32> {
    let at = clamp(p, vec2(0), largest);
    let center = textureLoad(selections, at, 0);
    if center.a > 0.0 { return center; }
    let left = textureLoad(selections, max(at - vec2(1, 0), vec2(0)), 0);
    let right = textureLoad(selections, min(at + vec2(1, 0), largest), 0);
    return select(center, left, left.a > 0.0 && right.a > 0.0);
}

//取四方向两像素外的蒙版差，只画实体内部贴边的像素。
@fragment fn outline_fs(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(position.xy);
    let largest = vec2<i32>(textureDimensions(selections)) - vec2(1);
    let center = repaired(p, largest);
    if center.a == 0.0 { discard; }
    if all(repaired(p+vec2( 2, 0), largest).rgb == center.rgb)
        && all(repaired(p+vec2(-2, 0), largest).rgb == center.rgb)
        && all(repaired(p+vec2( 0, 2), largest).rgb == center.rgb)
        && all(repaired(p+vec2( 0,-2), largest).rgb == center.rgb) { discard; }
    return center;
}

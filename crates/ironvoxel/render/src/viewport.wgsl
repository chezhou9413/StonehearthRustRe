//顶面更亮，侧面冷暖分离，保留实例给出的材质色。
struct Output {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec3<f32>,
    @location(1) uv: vec2<f32>,
}

@group(0) @binding(0) var<uniform> camera: mat4x4<f32>;

@vertex
fn vs(@builtin(vertex_index) index: u32,
      @location(0) center: vec3<f32>, @location(1) size: vec3<f32>,
      @location(2) tint: vec4<f32>) -> Output {
    let face = index / 6u;
    let corners = array<vec2<f32>,6>(
        vec2(-1.,-1.), vec2(1.,-1.), vec2(1.,1.),
        vec2(-1.,-1.), vec2(1.,1.), vec2(-1.,1.));
    let uv = corners[index % 6u];
    let sign = select(-1., 1., face % 2u == 0u);
    var local = vec3(sign, uv.x, uv.y);
    var shade = vec3(.72, .73, .83);
    if face >= 4u {
        local = vec3(uv.x, uv.y, sign);
        shade = vec3(.90, .84, .83);
    } else if face >= 2u {
        local = vec3(uv.x, sign, uv.y);
        shade = vec3(1.08, 1.06, 1.02);
    }
    let world = center + local * size * .5;
    return Output(camera * vec4(world, 1.), tint.rgb * shade, uv);
}

@fragment
fn fs(input: Output) -> @location(0) vec4<f32> {
    let border = (vec2(1.) - abs(input.uv)) / max(fwidth(input.uv), vec2(.0001));
    let light = mix(.78, 1., smoothstep(0., .85, min(border.x, border.y)));
    return vec4(light * input.color, 1.);
}

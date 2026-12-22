//几何场景和界面分层，最后一次输出才转换交换链色彩空间。
@group(0) @binding(0) var scene: texture_2d<f32>;
@group(0) @binding(1) var scene_z: texture_depth_2d;
@group(0) @binding(2) var glow_tex: texture_2d<f32>;
@group(0) @binding(3) var edges: texture_2d<f32>;
@group(0) @binding(4) var areas: texture_2d<f32>;
@group(0) @binding(5) var lengths: texture_2d<f32>;
@group(0) @binding(6) var bilinear: sampler;
@group(0) @binding(7) var weights: texture_2d<f32>;
struct Options {
    flags: vec4<u32>,
    projection: vec4<f32>,
    output: vec4<f32>,
}
@group(0) @binding(8) var<uniform> options: Options;

struct Screen {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

//用单个三角形覆盖整张纹理。
@vertex
fn screen_vs(@builtin(vertex_index) i: u32) -> Screen {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return Screen(vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}

//在亮度截断前提取灯火、法术和高光。
fn bright(uv: vec2<f32>) -> vec3<f32> {
    let c = textureSampleLevel(scene, bilinear, uv, 0.0).rgb;
    let peak = max(max(c.r, c.g), c.b);
    //火焰和闪电即使低于场景亮度阈值也保留材质泛光，同一高光只计算一次。
    let particle = textureSampleLevel(glow_tex, bilinear, uv, 0.0).rgb;
    //灯芯和夕照比同亮度的白墙更容易散出柔光，避免雪地和天空整片发白。
    let warmth = smoothstep(0.08, 0.62, c.r - c.b);
    let energy = smoothstep(0.86 - 0.21 * warmth, 1.42 - 0.20 * warmth, peak);
    return min(max(particle, c * energy), vec3<f32>(4.0));
}

@fragment
fn bright_fs(screen: Screen) -> @location(0) vec4<f32> {
    let d = 1.0 / vec2<f32>(textureDimensions(scene));
    let cross_d = vec2<f32>(d.x, -d.y);
    let sum = bright(screen.uv + d) + bright(screen.uv - d)
        + bright(screen.uv + cross_d) + bright(screen.uv - cross_d);
    return vec4<f32>(sum * 0.25, 1.0);
}

//高斯模糊分两个方向。双线性插值可合并相邻抽样。
fn blur(tex: texture_2d<f32>, uv: vec2<f32>, d: vec2<f32>) -> vec3<f32> {
    var c = textureSampleLevel(tex, bilinear, uv, 0.0).rgb * 0.204;
    c += (textureSampleLevel(tex, bilinear, uv - d * 1.46, 0.0).rgb
        + textureSampleLevel(tex, bilinear, uv + d * 1.46, 0.0).rgb) * 0.294;
    c += (textureSampleLevel(tex, bilinear, uv - d * 3.38, 0.0).rgb
        + textureSampleLevel(tex, bilinear, uv + d * 3.38, 0.0).rgb) * 0.104;
    return c;
}

@fragment
fn blur_fs(screen: Screen) -> @location(0) vec4<f32> {
    let d = vec2<f32>(1.0 / f32(textureDimensions(scene).x), 0.0);
    return vec4<f32>(blur(scene, screen.uv, d), 1.0);
}

//用当前相机的透视投影反算深度和像素对应的观察空间距离。
fn view_point(coord: vec2<i32>, size: vec2<i32>) -> vec3<f32> {
    let p = clamp(coord, vec2<i32>(0), size - vec2<i32>(1));
    let depth = textureLoad(scene_z, p, 0);
    let z = options.projection.x / (depth + options.projection.y);
    let xy = vec2<f32>(p) + vec2<f32>(0.5) - vec2<f32>(size) * 0.5;
    return vec3<f32>(xy * (options.projection.z * z / f32(size.y)), -z);
}

//用较短的深度差估算法线，防止建筑轮廓的背景深度拉出黑边。
fn occlusion(p: vec2<i32>) -> f32 {
    let size = vec2<i32>(textureDimensions(scene_z));
    let center = view_point(p, size);
    if center.z < -320.0 { return 1.0; }
    let dx = vec2<i32>(1, 0);
    let dy = vec2<i32>(0, 1);
    let left = center - view_point(p - dx, size);
    let right = view_point(p + dx, size) - center;
    let up = center - view_point(p - dy, size);
    let down = view_point(p + dy, size) - center;
    let n = cross(select(left, right, abs(right.z) < abs(left.z)), select(up, down, abs(down.z) < abs(up.z)));
    let normal = n / max(length(n), 0.000001);
    let radius = clamp(1.5 * f32(size.y) / (-center.z * options.projection.z), 3.0, 34.0);
    var dir = vec2<f32>(1.0, 0.0);
    var blocked = 0.0;
    for (var i = 0; i < 12; i++) {
        let offset = vec2<i32>(round(dir * (radius * (f32(i) + 1.0) / 12.0)));
        let delta = view_point(p + offset, size) - center;
        let dist = length(delta);
        let angle = max(dot(normal, delta) / max(dist, 0.001) - 0.08, 0.0);
        blocked += angle * (1.0 - smoothstep(0.25, 2.0, dist));
        dir = vec2<f32>(-0.73737 * dir.x - 0.67549 * dir.y, 0.67549 * dir.x - 0.73737 * dir.y);
    }
    return max(0.58, 1.0 - blocked * 0.105);
}

@fragment
fn compose_fs(screen: Screen) -> @location(0) vec4<f32> {
    let p = vec2<i32>(screen.pos.xy);
    var c = textureLoad(scene, p, 0).rgb;
    if options.flags.x != 0u { c *= occlusion(p); }
    if options.flags.y != 0u {
        let d = vec2<f32>(0.0, 1.0 / f32(textureDimensions(glow_tex).y));
        c += blur(glow_tex, screen.uv, d) * 0.30;
    }
    //仅压缩高光，避免半浮点颜色转入显示缓冲时直接截平灯罩与明亮窗框。
    let excess = max(c - 0.82, vec3<f32>(0.0));
    return vec4<f32>(c - excess + excess / (1.0 + excess / 0.18), 1.0);
}

//在感知亮度上检测左侧与上侧边缘，去掉相邻强边附近的细碎变化。
fn luma(p: vec2<i32>) -> f32 {
    let last = vec2<i32>(textureDimensions(scene)) - vec2<i32>(1);
    let c = textureLoad(scene, clamp(p, vec2<i32>(0), last), 0).rgb;
    return dot(sqrt(c), vec3<f32>(0.2126, 0.7152, 0.0722));
}

@fragment
fn edge_fs(screen: Screen) -> @location(0) vec2<f32> {
    let p = vec2<i32>(screen.pos.xy);
    let dx = vec2<i32>(1, 0);
    let dy = vec2<i32>(0, 1);
    let c = vec2<f32>(luma(p));
    let a = vec2<f32>(luma(p - dx), luma(p - dy));
    let d = abs(c - a);
    if max(d.x, d.y) < 0.05 { return vec2<f32>(0.0); }
    let forward = abs(c - vec2<f32>(luma(p + dx), luma(p + dy)));
    let backward = abs(a - vec2<f32>(luma(p - dx * 2), luma(p - dy * 2)));
    let local = max(d, max(forward, backward));
    return step(vec2<f32>(max(0.05, 0.5 * max(local.x, local.y))), d);
}

//每次跨两个像素，按末端的交叉形态从搜索表恢复实际距离。
fn search_line(uv: vec2<f32>, axis: vec2<f32>, side: vec2<f32>, positive: bool, vertical: bool) -> f32 {
    let direction = select(-1.0, 1.0, positive);
    var distance_px = select(-0.25, 1.25, positive);
    var e = vec2<f32>(0.0, 1.0);
    for (var i = 0; i < 16; i++) {
        let at = uv + axis * distance_px - side * 0.125;
        let pair = textureSampleLevel(edges, bilinear, at, 0.0).rg;
        e = select(pair, pair.yx, vertical);
        distance_px += 2.0 * direction;
        if e.y <= 0.8281 || e.x > 0.0 { break; }
    }
    //原表的两组 33×33 数据并排存放，首行对应连续边。
    let lookup = vec2<i32>(round(vec2<f32>(e.x, 1.0 - e.y) * 32.0));
    let extra = textureLoad(lengths, lookup + vec2<i32>(select(0, 33, positive), 0), 0).r * 255.0;
    return round(distance_px + direction * (extra - 3.25));
}

//按水平或竖直线段两端的距离和交叉边组合查询面积表。
fn area_pair(uv: vec2<f32>, axis: vec2<f32>, side: vec2<f32>, vertical: bool) -> vec2<f32> {
    let a = search_line(uv, axis, side, false, vertical);
    let b = search_line(uv, axis, side, true, vertical);
    let base = uv - side * 0.25;
    let first = textureSampleLevel(edges, bilinear, base + axis * a, 0.0).rg;
    let last = textureSampleLevel(edges, bilinear, base + axis * (b + 1.0), 0.0).rg;
    let ends = select(vec2<f32>(first.x, last.x), vec2<f32>(first.y, last.y), vertical);
    let coords = round(ends * 4.0) * 16.0 + sqrt(abs(vec2<f32>(a, b))) + vec2<f32>(0.5);
    let pair = textureSampleLevel(areas, bilinear, coords / vec2<f32>(160.0, 560.0), 0.0).rg;
    //离转角较近的一端只保留四分之一权重，防止锐角被磨圆。
    let end = uv + axis * select(b + 1.0, a, abs(a) < abs(b));
    let plus = textureSampleLevel(edges, bilinear, end + side, 0.0).rg;
    let minus = textureSampleLevel(edges, bilinear, end - 2.0 * side, 0.0).rg;
    let corners = select(vec2<f32>(plus.x, minus.x), vec2<f32>(plus.y, minus.y), vertical);
    return pair * clamp(vec2<f32>(1.25) - corners, vec2<f32>(0.0), vec2<f32>(1.0));
}

//斜向搜索保持在当前帧的有效边界内。
fn load_edge(p: vec2<i32>) -> vec2<f32> {
    let last = vec2<i32>(textureDimensions(edges)) - vec2<i32>(1);
    return textureLoad(edges, clamp(p, vec2<i32>(0), last), 0).rg;
}

//斜线的两种阶梯方向分别在本格和右邻格取竖边。
fn search_diag(p: vec2<i32>, delta: vec2<i32>, shifted: bool, include_end: bool) -> i32 {
    var n = 0;
    var top = 0.0;
    for (; n < 8; n++) {
        let at = p + (n + 1) * delta;
        let edge = load_edge(at);
        top = edge.y;
        var cross_edge = edge.x;
        if shifted { cross_edge = load_edge(at + vec2<i32>(1, 0)).x; }
        if cross_edge + top < 1.9 { break; }
    }
    return n + select(0, 1, include_end && top > 0.9);
}

//面积表右半部保存斜线组合。超出搜索距离时不计末端的交叉边。
fn diag_area(d: vec2<i32>, ends: vec2<f32>) -> vec2<f32> {
    let shape = select(ends, vec2<f32>(0.0), d > vec2<i32>(7));
    let coords = vec2<f32>(80.5, 0.5) + vec2<f32>(d) + 20.0 * shape;
    return textureSampleLevel(areas, bilinear, coords / vec2<f32>(160.0, 560.0), 0.0).rg;
}

//按两条对角线分别收集端点，短于四格时交给水平和竖直搜索。
fn diagonal_weights(p: vec2<i32>, e: vec2<f32>) -> vec2<f32> {
    let x = vec2<i32>(1, 0);
    let y = vec2<i32>(0, 1);
    var w = vec2<f32>(0.0);
    var a = 0;
    if e.x > 0.0 { a = search_diag(p, y - x, false, true); }
    var b = search_diag(p, x - y, false, false);
    if a + b > 2 {
        let lo = p + (y - x) * a;
        let hi = p + (x - y) * b;
        let left = 2.0 * load_edge(lo - x).y + load_edge(lo).x;
        let right = 2.0 * load_edge(hi + x).y + load_edge(hi + x - y).x;
        w += diag_area(vec2<i32>(a, b), vec2<f32>(left, right));
    }
    a = search_diag(p, -x - y, true, false);
    b = 0;
    if load_edge(p + x).x > 0.0 { b = search_diag(p, x + y, true, true); }
    if a + b > 2 {
        let lo = p - (x + y) * a;
        let hi = p + (x + y) * b;
        let left = 2.0 * load_edge(lo - x).y + load_edge(lo - y).x;
        let end = load_edge(hi + x);
        let right = 2.0 * end.y + end.x;
        w += diag_area(vec2<i32>(a, b), vec2<f32>(left, right)).gr;
    }
    return w;
}

@fragment
fn weight_fs(screen: Screen) -> @location(0) vec4<f32> {
    let e = textureLoad(edges, vec2<i32>(screen.pos.xy), 0).rg;
    let step_px = 1.0 / vec2<f32>(textureDimensions(edges));
    let dx = vec2<f32>(step_px.x, 0.0);
    let dy = vec2<f32>(0.0, step_px.y);
    var h = vec2<f32>(0.0);
    var v = vec2<f32>(0.0);
    if e.y > 0.0 {
        h = diagonal_weights(vec2<i32>(screen.pos.xy), e);
        if dot(h, h) > 0.0 { return vec4<f32>(h, 0.0, 0.0); }
        h = area_pair(screen.uv, dx, dy, false);
    }
    if e.x > 0.0 { v = area_pair(screen.uv, dy, dx, true); }
    return vec4<f32>(h, v);
}

//只加强局部细节，在高反差边缘收窄幅度，避免亮墙与树枝外侧出现光圈。
fn sharpen(uv: vec2<f32>, step_uv: vec2<f32>, color: vec3<f32>) -> vec3<f32> {
    let x = vec2<f32>(step_uv.x, 0.0);
    let y = vec2<f32>(0.0, step_uv.y);
    let a = textureSampleLevel(scene, bilinear, uv - x, 0.0).rgb;
    let b = textureSampleLevel(scene, bilinear, uv + x, 0.0).rgb;
    let c = textureSampleLevel(scene, bilinear, uv - y, 0.0).rgb;
    let d = textureSampleLevel(scene, bilinear, uv + y, 0.0).rgb;
    let lo = min(min(a, b), min(c, d));
    let hi = max(max(a, b), max(c, d));
    let contrast = dot(hi - lo, vec3<f32>(0.2126, 0.7152, 0.0722));
    let strength = options.output.z * (1.0 - 0.82 * smoothstep(0.10, 0.52, contrast));
    let detail = (color - (a + b + c + d) * 0.25) * strength;
    let bound = max(color * 0.14, vec3<f32>(0.004));
    return saturate(color + clamp(detail, -bound, bound));
}

//抗锯齿的权重按场景纹素定位，原生分辨率下没有混合的像素直接读取。
@fragment
fn present_fs(screen: Screen) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(scene));
    let last = vec2<i32>(size) - vec2<i32>(1);
    let native = all(size == options.output.xy);
    let p = min(vec2<i32>(screen.uv * size), last);
    var offset = vec2<f32>(0.0);
    if options.flags.z != 0u {
        let here = textureLoad(weights, p, 0);
        let right = textureLoad(weights, min(p + vec2<i32>(1, 0), last), 0).a;
        let down = textureLoad(weights, min(p + vec2<i32>(0, 1), last), 0).g;
        let x = select(-here.b, right, right > here.b);
        let y = select(-here.r, down, down > here.r);
        let axis = select(vec2<f32>(0.0, y), vec2<f32>(x, 0.0), abs(x) > abs(y));
        offset = axis * (1.0 - 0.28 * smoothstep(1200.0, 2160.0, size.y));
    }
    let uv = screen.uv + offset / size;
    var color: vec3<f32>;
    if native && all(offset == vec2<f32>(0.0)) {
        color = textureLoad(scene, p, 0).rgb;
    } else if size.y > options.output.y * 1.1 {
        //高于窗口分辨率时覆盖整个输出像素，降低远处细线缩小时的闪烁。
        let d = vec2<f32>(0.25) / options.output.xy;
        let cross_d = vec2<f32>(d.x, -d.y);
        color = (textureSampleLevel(scene, bilinear, uv - d, 0.0).rgb
            + textureSampleLevel(scene, bilinear, uv + d, 0.0).rgb
            + textureSampleLevel(scene, bilinear, uv - cross_d, 0.0).rgb
            + textureSampleLevel(scene, bilinear, uv + cross_d, 0.0).rgb) * 0.25;
    } else {
        color = textureSampleLevel(scene, bilinear, uv, 0.0).rgb;
    }
    if options.output.z > 0.0 {
        color = sharpen(uv, 1.0 / min(size, options.output.xy), color);
    }
    if options.flags.w != 0u {
        let encoded = 1.055 * pow(color, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
        color = select(12.92 * color, encoded, color > vec3<f32>(0.0031308));
    }
    return vec4<f32>(color, 1.0);
}

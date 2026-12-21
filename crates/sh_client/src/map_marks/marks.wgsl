//与主场景共用帧参数的前两项，逐格标记和合并地面使用相同的投影原点。
struct Camera {
    relative_vp: mat4x4<f32>,
    camera_pos: vec4<f32>,
}
@group(0) @binding(0) var<uniform> frame: Camera;

struct MarkOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) world: vec3<f32>,
    @location(2) @interpolate(flat) dimensions: vec2<f32>,
    @location(3) @interpolate(flat) edges: u32,
    @location(4) @interpolate(flat) striped: u32,
    @location(5) @interpolate(flat) width: f32,
    @location(6) @interpolate(flat) fill: vec4<f32>,
    @location(7) @interpolate(flat) line_color: vec4<f32>,
}

//同一面用两个三角形绘制，角点在顶点阶段生成。
@vertex fn mark_vs(@builtin(vertex_index) idx: u32,
    @location(0) origin: vec3<f32>, @location(1) striped: u32,
    @location(2) u: vec3<f32>, @location(3) edges: u32,
    @location(4) v: vec3<f32>, @location(5) width: f32,
    @location(6) fill: vec4<f32>, @location(7) line_color: vec4<f32>) -> MarkOut {
    var corners = array<vec2<f32>, 6>(vec2(0.0, 0.0), vec2(0.0, 1.0), vec2(1.0, 1.0),
                                     vec2(0.0, 0.0), vec2(1.0, 1.0), vec2(1.0, 0.0));
    var out: MarkOut;
    out.uv = corners[idx];
    //朝向箭头的远端两个顶点合到尖端，沿用同一批标记面绘制。
    if ((edges & 16u) != 0u && out.uv.y == 1.0) { out.uv.x = 0.5; }
    out.world = origin + u * out.uv.x + v * out.uv.y;
    out.position = frame.relative_vp * vec4(out.world - frame.camera_pos.xyz, 1.0);
    out.dimensions = vec2(length(u), length(v));
    out.striped = striped;
    out.edges = edges;
    out.width = width;
    out.fill = fill;
    out.line_color = line_color;
    return out;
}

struct MarkPixel {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

//程序条纹锁在世界格线上，只在实际轮廓绘制边线。
@fragment fn mark_fs(in: MarkOut) -> MarkPixel {
    let dist = vec4(in.uv.x, 1.0 - in.uv.x, in.uv.y, 1.0 - in.uv.y) * in.dimensions.xxyy;
    let pixel = max(fwidth(in.uv) * in.dimensions, vec2(0.0001));
    let widths = select(pixel.xxyy * 1.25, max(vec4(in.width), pixel.xxyy * 0.75), in.width > 0.0);
    let edges = vec4<bool>((in.edges & 1u) != 0u, (in.edges & 2u) != 0u,
                           (in.edges & 4u) != 0u, (in.edges & 8u) != 0u);
    let weights = select(vec4(0.0), vec4(1.0) - smoothstep(widths - pixel.xxyy * 0.5,
                                                          widths + pixel.xxyy * 0.5, dist), edges);
    let edge = max(max(weights.x, weights.y), max(weights.z, weights.w));
    let phase = in.world.x + in.world.z;
    let aa = min(fwidth(phase), 0.5);
    let band = 1.0 - smoothstep(0.25 - aa * 0.5, 0.25 + max(aa, 0.0001) * 0.5, abs(fract(phase) - 0.5));
    let fill = vec4(in.fill.rgb, in.fill.a * select(1.0, band, in.striped != 0u));
    let color = mix(fill, in.line_color, edge);
    let linear = select(pow((color.rgb + vec3(0.055)) / 1.055, vec3(2.4)),
                        color.rgb / 12.92, color.rgb <= vec3(0.04045));
    //片元的 w 是视距倒数。近处按约 0.006 格分离共面像素，远处留四个深度精度单位。
    //沿视线调整深度，不让掠射角下的斜率偏移把后方选框拉到墙前。
    let bias = max((1.0 - in.position.z) * in.position.w * 0.006, 4.0 / 16777216.0);
    return MarkPixel(vec4(linear, color.a), max(in.position.z - bias, 0.0));
}

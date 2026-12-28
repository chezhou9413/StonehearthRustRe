//读取场景相机参数的前两项，和地形共用浮动原点。
struct Camera {
    relative_vp: mat4x4<f32>,
    camera_pos: vec4<f32>,
}
@group(0) @binding(0) var<uniform> frame: Camera;

struct Arrow {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
}

//保留屏幕边缘的箭头，排除相机背面和深度范围以外的端点。
fn visible(p: vec4<f32>) -> bool {
    return p.w > 0.05 && p.z >= 0.0 && p.z <= p.w && all(abs(p.xy) <= vec2(1.08 * p.w));
}

//按界面逻辑尺寸确定三角形，远处和低视角保留宽度，近处限制长度。
@vertex fn path_vs(@location(0) a: vec3<f32>, @location(1) b: vec3<f32>, @location(2) color: vec4<f32>,
    @location(3) half_screen: vec2<f32>, @location(4) corner: vec2<f32>) -> Arrow {
    var out: Arrow;
    out.color = color;
    out.position = vec4(2.0, 2.0, 0.0, 1.0);
    //两名居民之间或剖面切断处的相邻点不相连。
    if (color.a == 0.0) { return out; }
    let p = frame.relative_vp * vec4(a - frame.camera_pos.xyz, 1.0);
    let q = frame.relative_vp * vec4(b - frame.camera_pos.xyz, 1.0);
    if (!visible(p) || !visible(q)) { return out; }
    let start = p.xy / p.w;
    let end = q.xy / q.w;
    let delta = (end - start) * half_screen;
    let len = length(delta);
    if (len < 1.0) { return out; }
    let dir = delta / len;
    let size = min(len, 48.0);
    let tip = dir * (size * 0.325);
    let side = vec2(-dir.y, dir.x) * max(size * 0.17, 1.25);
    let offset = tip * corner.x + side * corner.y;
    out.position = vec4((start + end) * 0.5 + offset / half_screen, 0.0, 1.0);
    return out;
}

//路线颜色与界面一样使用预乘透明度。
@fragment fn path_fs(input: Arrow) -> @location(0) vec4<f32> {
    return input.color;
}

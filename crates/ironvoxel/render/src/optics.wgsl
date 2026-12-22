//离屏阶段读取主场景，合成时这个槽位改绑散射结果或水面反射源。
@group(1) @binding(1) var optical_color: texture_2d<f32>;
@group(1) @binding(2) var mirror_color: texture_2d<f32>;

//围绕水面翻转顶点，原始世界坐标保留给光照和水下裁剪。
@vertex
fn vs_mirror(in: VertexIn, inst: InstanceIn, @builtin(instance_index) instance: u32) -> MainVsOut {
    var out = scene_vertex(in, inst, instance);
    //水中的角色与装备紧贴水线，排除自身镜像。
    if instance >= frame.static_instances && inst.tint.a == 2.0 {
        out.clip_pos = vec4<f32>(0.0, 0.0, -1.0, 1.0);
        return out;
    }
    var pos = out.world_pos;
    pos.y = 2.0 * frame.camera_pos.w - pos.y;
    out.clip_pos = project_world(pos);
    return out;
}

//仅保留水面以上的岸边实体，桥墩和树干可正确穿过水线。
@fragment
fn fs_mirror(in: MainVsOut) -> @location(0) vec4<f32> {
    if in.world_pos.y <= frame.camera_pos.w { discard; }
    return shade_voxel(in, true);
}

//透视投影下齐次坐标的倒数是观察空间深度。
fn view_depth(z: f32) -> f32 {
    return 1.0 / (frame.inv_relative_vp[2].w * z + frame.inv_relative_vp[3].w);
}

fn screen_uv(ndc: vec2<f32>) -> vec2<f32> {
    return ndc * vec2<f32>(0.5, -0.5) + 0.5;
}

//光束只需要一次硬件深度比较，投影边缘平滑隐去。
fn sunlight_at(pos: vec3<f32>) -> f32 {
    let p = (frame.light_view_proj * vec4<f32>(pos, 1.0)).xyz;
    let edge = max(abs(p.x), abs(p.y));
    if edge >= 1.0 || p.z <= 0.0 || p.z >= 1.0 { return 0.0; }
    let sun = textureSampleCompareLevel(shadow_map, shadow_sampler, screen_uv(p.xy), p.z - 0.0002);
    return sun * (1.0 - smoothstep(0.84, 1.0, edge));
}

//从可见表面向镜头积分。在树冠和屋檐附近加密采样，雾的起伏固定在世界坐标。
@fragment
fn fs_volume(in: SkyVsOut) -> @location(0) vec4<f32> {
    let uv = screen_uv(in.ndc);
    let size = vec2<f32>(textureDimensions(opaque_depth));
    let pixel = min(vec2<i32>(uv * size), vec2<i32>(size) - vec2<i32>(1));
    let z = textureLoad(opaque_depth, pixel, 0);
    let depth = view_depth(z);
    if z >= 1.0 || depth < 2.0 { return vec4<f32>(0.0, 0.0, 0.0, depth); }
    let hit = frame.inv_relative_vp * vec4<f32>(in.ndc, z, 1.0);
    let eye = -hit.xyz / hit.w;
    let ground = frame.camera_pos.xyz - eye;
    let distance = length(eye);
    let ray = eye / distance;
    let span = min(distance, select(48.0, 150.0, frame.effects.x != 0u));
    let wind = vec2<f32>(0.009, -0.005) * frame.fog_params.z;
    var density = 0.0;
    var light = 0.0;
    for (var i = 0; i < 12; i++) {
        let t = (f32(i) + 0.5) / 12.0;
        let travel = span * t * t;
        let step_len = span * t / 6.0;
        let pos = ground + ray * travel;
        let low = exp2(-max(pos.y - frame.sky_color.w, 0.0) * 0.071);
        let mist = step_len * low * smoothstep(1.0, 10.0, distance - travel);
        if frame.effects.x != 0u {
            let drift = field_noise(pos.xz * 0.054 + wind);
            density += mist * (1.0 + 0.52 * drift.x + 0.21 * drift.y);
        }
        if frame.effects.y != 0u && travel < 48.0 {
            light += mist * sunlight_at(pos) * (1.0 - smoothstep(20.0, 48.0, travel));
        }
    }
    let transmission = 1.0 - exploration_mist(ground.xz);
    let opacity = min(0.56, 1.0 - exp(-density * (0.00085 + frame.weather_extra.y * 1.65)));
    let facing = saturate(dot(-ray, frame.sun_dir.xyz));
    let phase = 0.42 + 1.85 * pow(facing, 4.0) + 0.55 * (1.0 - frame.sun_dir.y);
    let daylight = smoothstep(0.13, 0.92, frame.weather_extra.w) * (1.0 - frame.weather_extra.z);
    let beam = min(light * 0.0048, 0.14) * phase * daylight * transmission;
    return vec4<f32>(opacity * transmission, beam, 0.0, depth);
}

//按深度重建半透明雾层，前景人物与后方山坡之间不互相泄色。
@fragment
fn fs_volume_resolve(in: SkyVsOut) -> @location(0) vec4<f32> {
    let z = textureLoad(opaque_depth, vec2<i32>(in.clip_pos.xy), 0);
    if z >= 1.0 { return vec4<f32>(0.0); }
    let depth = view_depth(z);
    let size = vec2<f32>(textureDimensions(optical_color));
    let p = screen_uv(in.ndc) * size - 0.5;
    let f = fract(p);
    var sum = vec2<f32>(0.0);
    var total = 0.0;
    for (var i = 0; i < 4; i++) {
        let d = vec2<i32>(i & 1, i >> 1);
        let tap = clamp(vec2<i32>(floor(p)) + d, vec2<i32>(0), vec2<i32>(size) - vec2<i32>(1));
        let s = textureLoad(optical_color, tap, 0);
        let w = 1.0 - abs(f - vec2<f32>(d));
        let dz = (s.w - depth) / (0.42 + 0.011 * depth);
        let weight = w.x * w.y / (1.0 + dz * dz);
        sum += s.xy * weight;
        total += weight;
    }
    let fog = sum / max(total, 0.05);
    let air = mix(frame.sky_color.rgb, frame.sun_color.rgb, 0.19);
    let sun = frame.sun_color.rgb * vec3<f32>(1.12, 1.01, 0.84);
    return vec4<f32>(air * fog.x + sun * fog.y, fog.x);
}

//只保留水面绘制前的场景，避免倒映光标、界面或水面自身。
@fragment
fn fs_reflection_source(in: SkyVsOut) -> @location(0) vec4<f32> {
    return textureSampleLevel(optical_color, sight_sampler, screen_uv(in.ndc), 0.0);
}

//沿水纹反射方向查找岸上物体，主水位变更时经由屏幕空间反射过渡。
fn river_reflection(pos: vec3<f32>, ndc: vec2<f32>, ray: vec3<f32>, shadow: f32, slope: vec2<f32>, thickness: f32) -> vec3<f32> {
    let sun = saturate(dot(ray, frame.sun_dir.xyz));
    let horizon = mix(frame.sky_color.rgb, frame.sun_color.rgb, 0.20);
    var sky = mix(horizon, frame.sky_color.rgb * 0.66, sqrt(saturate(ray.y)));
    let sparkle = (pow(sun, 80.0) * 0.51 + pow(sun, 430.0) * 2.4) * frame.weather_extra.w * shadow;
    sky += frame.sun_color.rgb * sparkle;
    if frame.ground_color.w > 0.0 { sky = vec3<f32>(0.062, 0.10, 0.17); }
    let origin = project_world(pos);
    if frame.reflection_mix <= 0.0 || abs(pos.y - frame.camera_pos.w) >= 0.005 {
        return screen_reflection(origin, ray, sky);
    }
    //从当前像素中心偏移，预乘透明度和颜色一起过滤，减轻岸线和细枝的亚像素闪烁。
    let wave = frame.relative_vp * vec4<f32>(slope.x, 0.0, slope.y, 0.0);
    let distortion = smoothstep(0.0, 1.7, thickness) * min(1.0, 26.0 / origin.w);
    let uv = screen_uv(ndc + wave.xy * (0.19 * distortion));
    let d = vec2<f32>(0.5) / vec2<f32>(textureDimensions(mirror_color));
    let cross = vec2<f32>(d.x, -d.y);
    let color = 0.25 * (textureSampleLevel(mirror_color, sight_sampler, uv + d, 0.0)
        + textureSampleLevel(mirror_color, sight_sampler, uv - d, 0.0)
        + textureSampleLevel(mirror_color, sight_sampler, uv + cross, 0.0)
        + textureSampleLevel(mirror_color, sight_sampler, uv - cross, 0.0));
    let planar = color.rgb + sky * (1.0 - color.a);
    if frame.reflection_mix >= 1.0 { return planar; }
    return mix(screen_reflection(origin, ray, sky), planar, smoothstep(0.0, 1.0, frame.reflection_mix));
}

//在屏幕内追踪反射射线。离屏、掠射或被前景遮住时逐渐转为天空色。
fn screen_reflection(origin: vec4<f32>, ray: vec3<f32>, sky: vec3<f32>) -> vec3<f32> {
    if ray.y < 0.015 { return sky; }
    let delta = frame.relative_vp * vec4<f32>(ray, 0.0);
    let size = vec2<f32>(textureDimensions(opaque_depth));
    var start = 0.0;
    for (var i = 1; i <= 16; i++) {
        let t = f32(i);
        var end = t * (0.12 + 0.105 * t);
        let clip = origin + end * delta;
        if clip.w <= 0.5 { break; }
        let uv = screen_uv(clip.xy / clip.w);
        if any(uv <= vec2<f32>(0.0)) || any(uv >= vec2<f32>(1.0)) { break; }
        let scene = view_depth(textureLoad(opaque_depth, vec2<i32>(uv * size), 0));
        if clip.w >= scene {
            //在第一次深度相交处细分，拒绝与反射射线相距过远的前景遮挡物。
            var sample_uv = uv;
            for (var j = 0; j < 4; j++) {
                let mid = (start + end) * 0.5;
                let point = origin + mid * delta;
                let q = screen_uv(point.xy / point.w);
                let diff = point.w - view_depth(textureLoad(opaque_depth, vec2<i32>(q * size), 0));
                if diff >= 0.0 {
                    end = mid;
                    sample_uv = q;
                } else { start = mid; }
            }
            let margin = min(sample_uv, 1.0 - sample_uv);
            let edge = smoothstep(0.0, 0.065, min(margin.x, margin.y));
            //分别比较相邻像素的深度再混合覆盖率，避免前后景交界处一个采样点决定整片反光。
            let p = sample_uv * size - 0.5;
            let depth = origin.w + end * delta.w;
            var coverage = 0.0;
            for (var k = 0; k < 4; k++) {
                let offset = vec2<i32>(k & 1, k >> 1);
                let tap = clamp(vec2<i32>(floor(p)) + offset, vec2<i32>(0), vec2<i32>(size) - vec2<i32>(1));
                let gap = abs(depth - view_depth(textureLoad(opaque_depth, tap, 0)));
                let w = 1.0 - abs(fract(p) - vec2<f32>(offset));
                coverage += w.x * w.y * (1.0 - smoothstep(0.15, 0.65 + end * 0.045, gap));
            }
            let hit = coverage * smoothstep(0.015, 0.08, ray.y) * (1.0 - smoothstep(18.0, 28.0, end));
            let reflected = textureSampleLevel(optical_color, sight_sampler, sample_uv, 0.0).rgb;
            return mix(sky, reflected, hit * edge * smoothstep(0.04, 0.22, end));
        }
        start = end;
    }
    return sky;
}

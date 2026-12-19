// 全局帧、大气天空、雪景覆盖与最多 48 盏彩色动态点光源参数
struct FrameUniforms {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    light_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    sun_dir: vec4<f32>,
    sun_color: vec4<f32>,
    sky_color: vec4<f32>,
    ground_color: vec4<f32>,
    fog_params: vec4<f32>,       // x=雾起点, y=雾终点, z=世界时间, w=魅力视图
    point_light_meta: vec4<f32>, // x=点光源数(0..48), y=夜间暖光强度, z=雷电闪光强度, w=地表云影强度
    grass_colors: array<vec4<f32>, 6>, //平地、山坡和两层边缘的季节色板
    weather_extra: vec4<f32>,    // x=冬季积雪覆盖(0..1), y=高度雾浓度, z=夜晚系数(0..1), w=晴朗太阳可见度(0..1)
    point_lights_pos: array<vec4<f32>, 48>, // xyz=世界坐标, w=照明半径
    point_lights_col: array<vec4<f32>, 48>, // rgb=光源颜色, w=光照强度
    terrain_sight: vec4<u32>, // 视野步长、每行字数、地图宽度和深度
    static_instances: u32,
}

@group(0) @binding(0)
var<uniform> frame: FrameUniforms;

@group(0) @binding(1)
var shadow_map: texture_depth_2d;

@group(0) @binding(2)
var shadow_sampler: sampler_comparison;

@group(0) @binding(3)
var<storage, read> sight_words: array<vec2<u32>>;

@group(0) @binding(4)
var<storage, read> skyline: array<u32>;

//视野只调节地图内的光照，场外泰坦和远距离大气雾保持独立。
fn terrain_light(pos: vec3<f32>) -> f32 {
    let grid = frame.terrain_sight;
    if grid.x == 0u || any(pos.xz < vec2<f32>(0.0)) || any(pos.xz >= vec2<f32>(grid.zw)) {
        return 1.0;
    }
    let tile = vec2<u32>(pos.xz) / vec2<u32>(grid.x);
    let bits = sight_words[tile.y * grid.y + tile.x / 32u];
    let mask = 1u << (tile.x % 32u);
    if (bits.x & mask) != 0u { return 1.0; }
    return select(0.43, 0.75, (bits.y & mask) != 0u);
}

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) ao_spec: vec2<f32>,
}

// 硬件实例化输入（每个实例的模型矩阵列向量与染色/高亮）
struct InstanceIn {
    @location(4) m0: vec4<f32>,
    @location(5) m1: vec4<f32>,
    @location(6) m2: vec4<f32>,
    @location(7) m3: vec4<f32>,
    @location(8) tint: vec4<f32>,
}

struct SkyVsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) ndc: vec2<f32>,
}

// 全屏大气天空穹顶顶点（零顶点缓冲，直接绘制覆盖屏幕的大三角形）
@vertex
fn vs_sky(@builtin(vertex_index) vid: u32) -> SkyVsOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    var out: SkyVsOut;
    let p = pos[vid];
    out.clip_pos = vec4<f32>(p, 0.99999, 1.0);
    out.ndc = p;
    return out;
}

fn hash31(p: vec3<f32>) -> f32 {
    let h = dot(p, vec3<f32>(127.1, 311.7, 74.7));
    return fract(sin(h) * 43758.5453123);
}

// 大气渐变天空、太阳圆盘与日晕、月亮圆盘及夜间闪烁星空
@fragment
fn fs_sky(in: SkyVsOut) -> @location(0) vec4<f32> {
    let far_world = frame.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let dir = normalize(far_world.xyz / far_world.w - frame.camera_pos.xyz);

    let elev = clamp(dir.y, -0.25, 1.0);
    let night = clamp(frame.weather_extra.z, 0.0, 1.0);
    let sun_vis = clamp(frame.weather_extra.w, 0.0, 1.0);

    // 天顶与地平线大气梯度
    let zenith = frame.sky_color.rgb * mix(0.68, 0.36, night);
    let horizon = mix(frame.sky_color.rgb * 1.24, frame.sun_color.rgb * 0.92, 0.22 * (1.0 - night));
    let grad = pow(clamp(elev, 0.0, 1.0), 0.58);
    var rgb = mix(horizon, zenith, grad);
    if elev < 0.0 {
        rgb = mix(horizon, frame.ground_color.rgb * 0.72, clamp(-elev * 4.0, 0.0, 1.0));
    }

    // 太阳光盘与柔和太阳光晕
    let l = normalize(frame.sun_dir.xyz);
    let sun_dot = dot(dir, l);
    if sun_dot > 0.0 && l.y > -0.15 {
        let halo = pow(max(sun_dot, 0.0), 18.0) * 0.32 * sun_vis * (1.0 - night * 0.85);
        let disc = smoothstep(0.9982, 0.9994, sun_dot) * sun_vis * (1.0 - night * 0.9);
        rgb += frame.sun_color.rgb * halo + vec3<f32>(1.45, 1.32, 0.95) * disc;
    }

    // 夜间明月与程序化闪烁星点
    if night > 0.12 && elev > 0.02 {
        let moon_dir = normalize(vec3<f32>(-l.x, max(abs(l.y), 0.38), -l.z));
        let m_dot = dot(dir, moon_dir);
        let moon_halo = pow(max(m_dot, 0.0), 32.0) * 0.18 * night * sun_vis;
        let moon_disc = smoothstep(0.9986, 0.9995, m_dot) * night * sun_vis;
        rgb += vec3<f32>(0.76, 0.84, 1.0) * (moon_halo + moon_disc * 0.95);

        let grid = floor(dir * 165.0);
        let rnd = hash31(grid);
        if rnd > 0.9945 {
            let twinkle = 0.55 + 0.45 * sin(frame.fog_params.z * 2.4 + rnd * 90.0);
            let star_fade = smoothstep(0.06, 0.32, elev) * night * sun_vis;
            rgb += vec3<f32>(0.90, 0.94, 1.0) * (twinkle * star_fade * 0.85);
        }
    }

    // 雷暴天际微弱闪光
    if frame.point_light_meta.z > 0.01 {
        rgb += vec3<f32>(0.42, 0.50, 0.72) * frame.point_light_meta.z;
    }

    if frame.fog_params.w > 0.0 {
        let gray = vec3<f32>(dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722)));
        return vec4<f32>(gray, 1.0);
    }
    return vec4<f32>(rgb, 1.0);
}

struct ShadowVsOut {
    @builtin(position) clip_pos: vec4<f32>,
}

struct SelectionOut {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) color: vec4<f32>,
}

//蒙版复用当前帧的同一套几何、动画和相机矩阵。
@vertex fn vs_selection(in: VertexIn, inst: InstanceIn) -> SelectionOut {
    let model = mat4x4<f32>(inst.m0, inst.m1, inst.m2, inst.m3);
    var out: SelectionOut;
    let world_pos = model * vec4<f32>(in.position, 1.0);
    out.position = frame.view_proj * world_pos;
    out.color = inst.tint;
    return out;
}

//平色只进入离屏蒙版，实体表面的材质与光照继续独立绘制。
@fragment fn fs_selection(in: SelectionOut) -> @location(0) vec4<f32> {
    return in.color;
}

struct MainVsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) ao_spec: vec2<f32>,
    @location(4) light_space_pos: vec4<f32>,
    @location(5) tint: vec4<f32>,
}

@vertex
fn vs_shadow(in: VertexIn, inst: InstanceIn) -> ShadowVsOut {
    let model = mat4x4<f32>(inst.m0, inst.m1, inst.m2, inst.m3);
    var out: ShadowVsOut;
    let world_pos = model * vec4<f32>(in.position, 1.0);
    out.clip_pos = frame.light_view_proj * world_pos;
    return out;
}

@vertex
fn vs_main(in: VertexIn, inst: InstanceIn, @builtin(instance_index) instance: u32) -> MainVsOut {
    let model = mat4x4<f32>(inst.m0, inst.m1, inst.m2, inst.m3);
    var out: MainVsOut;
    let world_pos = model * vec4<f32>(in.position, 1.0);
    let world_normal = normalize((model * vec4<f32>(in.normal, 0.0)).xyz);
    out.clip_pos = frame.view_proj * world_pos;
    out.world_pos = world_pos.xyz;
    out.world_normal = world_normal;
    out.color = in.color;
    if in.ao_spec.y < -0.5 {
        out.color = frame.grass_colors[u32(-in.ao_spec.y) - 1u].rgb;
    }
    out.ao_spec = vec2<f32>(in.ao_spec.x, select(1.0, in.ao_spec.y, instance < frame.static_instances));
    out.light_space_pos = frame.light_view_proj * world_pos;
    out.tint = inst.tint;
    return out;
}

// 3x3 PCF 软阴影采样（当 shadows_enabled 关闭即 sun_dir.w < 0.5 时立即跳过采样）
fn sample_shadow(light_pos: vec4<f32>, ndotl: f32) -> f32 {
    if frame.sun_dir.w < 0.5 {
        return 1.0;
    }
    let proj = light_pos.xyz / light_pos.w;
    let uv = vec2<f32>(proj.x * 0.5 + 0.5, 0.5 - proj.y * 0.5);
    let in_bounds = uv.x >= 0.0 && uv.x <= 1.0 && uv.y >= 0.0 && uv.y <= 1.0
        && proj.z >= 0.0 && proj.z <= 1.0;

    let bias = max(0.0020 * (1.0 - ndotl), 0.0008);
    let depth = clamp(proj.z - bias, 0.0, 1.0);
    let clamped_uv = clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0));
    let texel = 1.0 / 2048.0;

    var sum = 0.0;
    for (var y = -1; y <= 1; y = y + 1) {
        for (var x = -1; x <= 1; x = x + 1) {
            let offset = vec2<f32>(f32(x), f32(y)) * texel;
            sum += textureSampleCompareLevel(shadow_map, shadow_sampler, clamped_uv + offset, depth);
        }
    }
    return select(1.0, sum / 9.0, in_bounds);
}

// 累加场景中距离最近的最多 48 盏彩色动态点光源（火光/灯笼/锻炉/魔法水晶）
fn accumulate_point_lights(world_pos: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let pl_count = u32(frame.point_light_meta.x);
    let night_glow = frame.point_light_meta.y;
    if pl_count == 0u || night_glow <= 0.01 {
        return vec3<f32>(0.0);
    }
    var accum = vec3<f32>(0.0);
    for (var i = 0u; i < pl_count; i = i + 1u) {
        let pl = frame.point_lights_pos[i];
        let to_light = pl.xyz - world_pos;
        let d2 = dot(to_light, to_light);
        let r2 = pl.w * pl.w;
        if d2 < r2 {
            let d = sqrt(d2);
            let atten = 1.0 - (d / pl.w);
            let ldir = to_light / max(d, 0.001);
            let ndl = 0.35 + 0.65 * max(dot(n, ldir), 0.0);
            let col = frame.point_lights_col[i];
            accum += col.rgb * (atten * atten * ndl * col.w);
        }
    }
    return accum * night_glow;
}

// 计算距离雾与指数高度雾混合系数
fn compute_fog(world_pos: vec3<f32>) -> f32 {
    let dist = length(frame.camera_pos.xyz - world_pos);
    let lin = clamp((dist - frame.fog_params.x) / max(frame.fog_params.y - frame.fog_params.x, 1.0), 0.0, 1.0);
    let base_fog = lin * lin * 0.68;
    let h_density = frame.weather_extra.y;
    if h_density <= 0.001 {
        return base_fog;
    }
    let height_factor = exp(-max(world_pos.y - 10.0, 0.0) * 0.045);
    let exp_fog = 1.0 - exp(-dist * h_density * height_factor);
    return clamp(max(base_fog, exp_fog * 0.82), 0.0, 0.88);
}

// 实体表面使用材质色、冬季积雪、面法线与顶点环境遮蔽着色
@fragment
fn fs_main(in: MainVsOut) -> @location(0) vec4<f32> {
    let n = normalize(in.world_normal);
    let l = normalize(frame.sun_dir.xyz);

    let ndotl = max(dot(n, l), 0.0);
    let shadow = sample_shadow(in.light_space_pos, ndotl);
    let ao = in.ao_spec.x;
    let spec = in.ao_spec.y;

    var base_color = in.color * in.tint.rgb;

    //高度表的高十六位包含已砌屋顶，蓝图和脚手架不挡雪。
    let snow_amt = frame.weather_extra.x;
    if snow_amt > 0.0 && n.y > 0.0 && spec <= 0.5 {
        let dims = frame.terrain_sight.zw;
        let cell = min(vec2<u32>(max(in.world_pos.xz, vec2<f32>(0.0))), dims - vec2<u32>(1u));
        let height = f32(skyline[cell.y * dims.x + cell.x] >> 16u) + 1.0;
        if abs(in.world_pos.y - height) < 2.0 {
            base_color = mix(base_color, vec3<f32>(1.0), n.y * snow_amt);
        }
    }

    // 晴朗/大风白昼地表缓慢流动的体素块状云影
    var cloud_shadow = 1.0;
    let cs_strength = frame.point_light_meta.w;
    if cs_strength > 0.005 {
        let t = frame.fog_params.z * 0.014;
        let p1 = in.world_pos.xz * 0.018 + vec2<f32>(t * 1.15, t * 0.28);
        let p2 = in.world_pos.xz * 0.0095 - vec2<f32>(t * 0.32, t * 0.65);
        let c1 = sin(p1.x) * cos(p1.y) + sin(p1.x * 0.57 + p1.y * 0.83) * 0.6;
        let c2 = cos(p2.x + p2.y * 0.5) * 0.7;
        let cloud_mask = smoothstep(0.18, 0.78, (c1 + c2) * 0.5 + 0.35);
        cloud_shadow = 1.0 - cloud_mask * cs_strength;
    }

    let hemi_factor = n.y * 0.5 + 0.5;
    let ambient = mix(frame.ground_color.rgb, frame.sky_color.rgb, hemi_factor) * 0.62 * ao;
    let direct = frame.sun_color.rgb * ndotl * mix(0.34, 1.0, shadow) * cloud_shadow * 0.92;

    var lit = base_color * (ambient + direct);
    lit += base_color * accumulate_point_lights(in.world_pos, n);

    if frame.point_light_meta.z > 0.01 {
        lit += base_color * vec3<f32>(0.62, 0.74, 0.96) * frame.point_light_meta.z;
    }

    lit = mix(lit, lit + vec3<f32>(0.22, 0.24, 0.12), in.tint.a);

    let fog = compute_fog(in.world_pos);
    let final_rgb = mix(lit * terrain_light(in.world_pos), frame.sky_color.rgb * 1.08, fog);

    if frame.fog_params.w > 0.0 {
        let gray = vec3<f32>(dot(final_rgb, vec3<f32>(0.2126, 0.7152, 0.0722)));
        if in.tint.a < 0.0 {
            return vec4<f32>(mix(gray, in.tint.rgb, 0.70), 1.0);
        }
        return vec4<f32>(gray, 1.0);
    }
    return vec4<f32>(final_rgb, 1.0);
}

@group(1) @binding(0) var opaque_depth: texture_depth_2d;

// 半透明动态波纹水体着色（双波法线扰动、菲涅耳天空反射、太阳镜面闪光与河床透视）
@fragment
fn fs_water(in: MainVsOut) -> @location(0) vec4<f32> {
    let t = frame.fog_params.z;
    let w1 = sin(in.world_pos.x * 1.45 + t * 2.1) * cos(in.world_pos.z * 1.25 - t * 1.6);
    let w2 = cos(in.world_pos.x * 0.85 - in.world_pos.z * 1.15 + t * 1.4);
    let ripple = vec3<f32>(w1 * 0.07, 0.0, w2 * 0.07);
    let n = normalize(in.world_normal + ripple);
    let l = normalize(frame.sun_dir.xyz);
    let v = normalize(frame.camera_pos.xyz - in.world_pos);

    let ndotl = max(dot(n, l), 0.0);
    let shadow = sample_shadow(in.light_space_pos, ndotl);
    let hemi = n.y * 0.5 + 0.5;
    let ambient = mix(frame.ground_color.rgb, frame.sky_color.rgb, hemi) * 0.65;
    let direct = frame.sun_color.rgb * ndotl * mix(0.42, 1.0, shadow) * 0.88;

    let fresnel = pow(1.0 - max(dot(n, v), 0.0), 3.0);
    let water_base = in.color * (1.0 + (w1 + w2) * 0.045);
    let h = normalize(l + v);
    let spec_pow = pow(max(dot(n, h), 0.0), 64.0);
    let specular = frame.sun_color.rgb * spec_pow * 0.72 * shadow;

    var lit = water_base * (ambient + direct) + specular;
    lit = mix(lit, frame.sky_color.rgb * 1.12, fresnel * 0.42);
    lit += water_base * accumulate_point_lights(in.world_pos, n) * 0.8;

    let fog = compute_fog(in.world_pos);
    let final_rgb = mix(lit * terrain_light(in.world_pos), frame.sky_color.rgb * 1.08, fog);
    //还原同一视线上河床的位置，浅滩、深水和半浸没的物体各自使用实际光程。
    let pixel = in.clip_pos.xy;
    let bed_z = textureLoad(opaque_depth, vec2<i32>(pixel), 0);
    let ndc = pixel / vec2<f32>(textureDimensions(opaque_depth)) * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    let bed = frame.inv_view_proj * vec4<f32>(ndc, bed_z, 1.0);
    let thickness = distance(bed.xyz / max(bed.w, 0.00001), in.world_pos);
    let absorption = 1.0 - exp(-0.37 * thickness);
    let alpha = clamp(0.18 + 0.62 * absorption + fresnel * 0.22, 0.18, 0.93);

    if frame.fog_params.w > 0.0 {
        let gray = vec3<f32>(dot(final_rgb, vec3<f32>(0.2126, 0.7152, 0.0722)));
        return vec4<f32>(gray, alpha);
    }
    return vec4<f32>(final_rgb, alpha);
}

@fragment
fn fs_overlay(in: MainVsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(in.color * in.tint.rgb, in.tint.a);
}

//场景颜色和原版粒子泛光在同一深度测试下输出。
struct ParticleOut {
    @location(0) color: vec4<f32>,
    @location(1) glow: vec4<f32>,
}

//云层与建筑碎块沿用表面光照。
@fragment
fn fs_particle_shaded(in: MainVsOut) -> ParticleOut {
    let n = normalize(in.world_normal);
    let l = normalize(frame.sun_dir.xyz);
    let ndotl = max(dot(n, l), 0.0);
    let shade = 0.62 + 0.38 * ndotl;
    let rgb = in.tint.rgb * shade;
    return ParticleOut(vec4<f32>(rgb, in.tint.a), vec4<f32>(0.0));
}

//原版发射器用粒子颜色曲线着色，体素模型只提供形状。
@fragment
fn fs_particle(in: MainVsOut) -> ParticleOut {
    let gray = dot(in.tint.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    let color = vec4<f32>(select(in.tint.rgb, vec3<f32>(gray), frame.fog_params.w > 0.0), in.tint.a);
    return ParticleOut(color, color);
}

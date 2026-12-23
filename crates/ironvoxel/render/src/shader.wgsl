//壁灯的安装面和局部墙段，普通光源的尺寸为零。
struct WallShadow {
    plane: vec4<f32>,
    bounds: vec4<f32>,
}

//全局帧、大气天空、雪景覆盖与最多 48 盏彩色动态点光源参数
struct FrameUniforms {
    relative_vp: mat4x4<f32>,
    camera_pos: vec4<f32>,       //第四分量是镜面高度，负值关闭平面反射
    inv_relative_vp: mat4x4<f32>,
    light_view_proj: mat4x4<f32>,
    sun_dir: vec4<f32>,
    sun_color: vec4<f32>,
    sky_color: vec4<f32>,         //第四分量为当前生态平原高度
    ground_color: vec4<f32>,
    fog_params: vec4<f32>,       // x=雾起点, y=雾终点, z=世界时间, w=魅力视图
    point_light_meta: vec4<f32>, // x=点光源数(0..48), y=夜间暖光强度, z=雷电闪光强度, w=地表云影强度
    grass_colors: array<vec4<f32>, 6>, //平地、山坡和两层边缘的季节色板
    weather_extra: vec4<f32>,    // x=冬季积雪覆盖(0..1), y=高度雾浓度, z=夜晚系数(0..1), w=晴朗太阳可见度(0..1)
    point_lights_pos: array<vec4<f32>, 48>, // xyz=世界坐标, w=照明半径
    point_lights_col: array<vec4<f32>, 48>, // rgb=光源颜色, w=光照强度
    light_walls: array<WallShadow, 48>,
    terrain_size: vec2<u32>,
    sight_step: f32,
    sight_blend: f32,
    static_instances: u32,
    grid_instance: u32,
    tile_scale: vec2<f32>,
    light_tiles: array<vec4<u32>, 64>, // 前两项为列掩码，后两项为行掩码
    effects: vec3<u32>,          //体积雾、光束、增强光照
    reflection_mix: f32,         //负值关闭水反，零到一为平面倒影权重
    preview_start: u32,          //首个预览实例，零表示没有预览
    fog_top: f32,
    fog_depth: f32,
    fog_extinction: f32,
}

@group(0) @binding(0)
var<uniform> frame: FrameUniforms;

@group(0) @binding(1)
var shadow_map: texture_depth_2d;

@group(0) @binding(2)
var shadow_sampler: sampler_comparison;

@group(0) @binding(3)
var sight: texture_2d<f32>;

@group(0) @binding(4)
var<storage, read> skyline: array<u32>;

@group(0) @binding(5)
var sight_sampler: sampler;

//主场景、选中蒙版和倒影都在相机附近计算裁剪坐标，光照仍用世界坐标。
fn project_world(pos: vec3<f32>) -> vec4<f32> {
    return frame.relative_vp * vec4<f32>(pos - frame.camera_pos.xyz, 1.0);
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

//同一条视线的天空和远处岩壁使用相同的雾色，换区时高度相对雾顶保持不变。
fn depth_color(dir_y: f32) -> vec3<f32> {
    let height = frame.camera_pos.y - frame.fog_top + dir_y * frame.fog_params.y;
    let opening = smoothstep(-frame.fog_depth, 0.0, height);
    return mix(frame.ground_color.rgb, frame.sky_color.rgb, opening);
}

//大气渐变天空、太阳圆盘与日晕、月亮圆盘及夜间闪烁星空
@fragment
fn fs_sky(in: SkyVsOut) -> @location(0) vec4<f32> {
    let far_ray = frame.inv_relative_vp * vec4<f32>(in.ndc, 1.0, 1.0);
    let dir = normalize(far_ray.xyz);
    if frame.fog_extinction > 0.0 {
        return vec4<f32>(depth_color(dir.y), 1.0);
    }

    //视线越过岩脊时看见晶层和岩顶，不再显示日月和云。
    if frame.ground_color.w > 0.0 {
        let tile = floor(dir * 74.0);
        let facet = hash31(tile);
        let seam = smoothstep(0.71, 1.0, sin(dir.x * 12.0 + dir.z * 21.0 + dir.y * 8.0));
        let glass = vec3<f32>(0.08, 0.41, 0.48) * seam * pow(facet, 9.0);
        return vec4<f32>(vec3<f32>(0.046, 0.055, 0.115) * (1.0 + facet * 0.55) + glass, 1.0);
    }
    let elev = clamp(dir.y, -0.25, 1.0);
    let night = clamp(frame.weather_extra.z, 0.0, 1.0);
    let sun_vis = clamp(frame.weather_extra.w, 0.0, 1.0);

    // 天顶与地平线大气梯度
    let dusk = 4.0 * night * (1.0 - night) * sun_vis;
    let zenith = frame.sky_color.rgb * mix(0.68, 0.36, night) + vec3<f32>(0.035, 0.012, 0.085) * dusk;
    let horizon = mix(frame.sky_color.rgb * 1.19, frame.sun_color.rgb, 0.24 * (1.0 - night))
        + vec3<f32>(0.17, 0.064, 0.055) * dusk;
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

//贴地蓝图与描边蒙版共用深度，避免路面和地形交错裁出零碎的内部轮廓。
fn project_surface(pos: vec3<f32>, preview: bool) -> vec4<f32> {
    var clip = project_world(pos);
    if preview && clip.w > 0.0 {
        let bias = max((clip.w - clip.z) * 0.008 / clip.w, clip.w * (4.0 / 16777216.0));
        clip.z -= bias;
    }
    return clip;
}

//蒙版实例用透明度的符号区分施工预览和实体，输出时恢复实际描边颜色。
@vertex fn vs_selection(in: VertexIn, inst: InstanceIn) -> SelectionOut {
    let model = mat4x4<f32>(inst.m0, inst.m1, inst.m2, inst.m3);
    var out: SelectionOut;
    let world_pos = model * vec4<f32>(in.position, 1.0);
    out.position = project_surface(world_pos.xyz, inst.tint.a < 0.0);
    out.color = vec4<f32>(inst.tint.rgb, abs(inst.tint.a));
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
    @location(6) @interpolate(flat) grid_surface: u32,
}

@vertex
fn vs_shadow(in: VertexIn, inst: InstanceIn) -> ShadowVsOut {
    let model = mat4x4<f32>(inst.m0, inst.m1, inst.m2, inst.m3);
    var out: ShadowVsOut;
    let world_pos = model * vec4<f32>(in.position, 1.0);
    out.clip_pos = frame.light_view_proj * world_pos;
    return out;
}

//主场景和水中倒影共用世界坐标、材质与光源投影。
fn scene_vertex(in: VertexIn, inst: InstanceIn, instance: u32) -> MainVsOut {
    let model = mat4x4<f32>(inst.m0, inst.m1, inst.m2, inst.m3);
    var out: MainVsOut;
    let world_pos = model * vec4<f32>(in.position, 1.0);
    let world_normal = normalize((model * vec4<f32>(in.normal, 0.0)).xyz);
    out.clip_pos = project_surface(world_pos.xyz, frame.preview_start != 0u && instance >= frame.preview_start);
    out.world_pos = world_pos.xyz;
    out.world_normal = world_normal;
    out.color = in.color;
    if in.ao_spec.y < -0.5 {
        out.color = frame.grass_colors[u32(-in.ao_spec.y) - 1u].rgb;
    }
    out.ao_spec = vec2<f32>(in.ao_spec.x, select(1.0, in.ao_spec.y, instance < frame.static_instances));
    out.light_space_pos = frame.light_view_proj * world_pos;
    out.tint = inst.tint;
    out.grid_surface = select(0u, 1u, instance == 0u || instance == frame.grid_instance);
    return out;
}

@vertex
fn vs_main(in: VertexIn, inst: InstanceIn, @builtin(instance_index) instance: u32) -> MainVsOut {
    return scene_vertex(in, inst, instance);
}

//背光面没有直射光，投影范围外也无需采样阴影图。
fn sample_shadow(light_pos: vec4<f32>, ndotl: f32) -> f32 {
    if frame.sun_dir.w < 0.5 || ndotl <= 0.0 {
        return 1.0;
    }
    let proj = light_pos.xyz / light_pos.w;
    let uv = vec2<f32>(proj.x * 0.5 + 0.5, 0.5 - proj.y * 0.5);
    let edge = max(abs(uv.x - 0.5), abs(uv.y - 0.5));
    if edge >= 0.5 || proj.z < 0.0 || proj.z > 1.0 { return 1.0; }

    let texel = 1.0 / f32(textureDimensions(shadow_map).x);
    let bias = max(1.2 * (1.0 - ndotl), 0.36) * texel;
    let depth = max(proj.z - bias, 0.0);

    var sum = 0.0;
    for (var y = -1; y <= 1; y = y + 1) {
        for (var x = -1; x <= 1; x = x + 1) {
            let offset = vec2<f32>(f32(x), f32(y)) * texel;
            sum += textureSampleCompareLevel(shadow_map, shadow_sampler, uv + offset, depth);
        }
    }
    //在阴影图最外圈逐渐减弱阴影，镜头平移时不露出投影边框。
    return mix(sum / 9.0, 1.0, smoothstep(0.435, 0.5, edge));
}

//将灯芯到受光点的连线投到有限墙面上。墙角外的光可以绕过墙沿，半影随离墙距离展开。
fn wall_visibility(wall: WallShadow, to_light: vec3<f32>) -> f32 {
    let behind = dot(wall.plane.xyz, to_light) - wall.plane.w;
    if wall.bounds.z == 0.0 || behind <= 0.0 { return 1.0; }
    let gap = max(wall.plane.w, 0.08);
    let scale = gap / (gap + behind);
    let side = to_light.x * wall.plane.z - to_light.z * wall.plane.x;
    let local = vec2<f32>(side, -to_light.y);
    let edge = abs(local * scale - wall.bounds.xy) - wall.bounds.zw;
    let softness = 0.08 + 0.36 * (1.0 - scale);
    let cover = 1.0 - smoothstep(-softness, softness, max(edge.x, edge.y));
    //实墙内一格衰减到零，延伸到空地的两侧逐渐放宽过渡。
    let outside = max(abs(side - wall.bounds.x) - wall.bounds.z, 0.0);
    return 1.0 - cover * smoothstep(0.0, 0.85 + 0.48 * outside, behind);
}

//只遍历当前分区内的光源，按原顺序累加，球体和壁灯遮挡仍逐像素判断。
fn accumulate_point_lights(pixel: vec2<f32>, world_pos: vec3<f32>, n: vec3<f32>, exposure: f32) -> vec3<f32> {
    if frame.point_light_meta.x == 0.0 {
        return vec3<f32>(0.0);
    }
    let tile = min(vec2<u32>(pixel * frame.tile_scale), vec2<u32>(63u));
    let bits = frame.light_tiles[tile.x].xy & frame.light_tiles[tile.y].zw;
    if (bits.x | bits.y) == 0u { return vec3<f32>(0.0); }
    var accum = vec3<f32>(0.0);
    for (var word = 0u; word < 2u; word++) {
        var mask = bits[word];
        while mask != 0u {
            let i = word * 32u + firstTrailingBit(mask);
            mask &= mask - 1u;
            let pl = frame.point_lights_pos[i];
            let to_light = pl.xyz - world_pos;
            let d2 = dot(to_light, to_light);
            let r2 = pl.w * pl.w;
            if d2 >= r2 { continue; }
            let visibility = wall_visibility(frame.light_walls[i], to_light);
            let d = sqrt(d2);
            let u = d2 / r2;
            let atten = (1.0 - u) * (1.0 - u) / (1.0 + 4.0 * u);
            let ldir = to_light / max(d, 0.001);
            var ndl = 0.12 + 0.88 * max((dot(n, ldir) + 0.20) / 1.20, 0.0);
            if frame.effects.z != 0u && dot(n, ldir) > 0.0 {
                let h = normalize(ldir + normalize(frame.camera_pos.xyz - world_pos));
                ndl += 0.23 * pow(saturate(dot(n, h)), 16.0);
            }
            let col = frame.point_lights_col[i];
            accum += col.rgb * (atten * ndl * col.w * visibility);
        }
    }
    //多盏灯重叠处渐缓增亮，保留桌面和木纹的层次。
    let peak = max(accum.r, max(accum.g, accum.b)) * exposure;
    return accum * (exposure / (1.0 + 0.24 * max(peak - 1.0, 0.0)));
}

//地图外壁恰好位于边界，插值会落在边界两侧。统一取最外圈视野格，避免雾色逐像素跳变。
fn exploration_mist(pos: vec2<f32>) -> f32 {
    if frame.sight_step == 0.0 { return 0.0; }
    let size = vec2<f32>(frame.terrain_size);
    let last = ceil(size / frame.sight_step) - 0.5;
    let tile = clamp(pos / frame.sight_step, vec2<f32>(0.5), last);
    let levels = textureSampleLevel(sight, sight_sampler, tile / vec2<f32>(textureDimensions(sight)), 0.0).rg;
    let light = mix(levels.r, levels.g, frame.sight_blend);
    var mist = 1.0 - smoothstep(0.0, 1.0, light);
    //只在明暗交界处打散笔直的网格线，已探索区域的亮度保持稳定。
    let edge = abs(light - 0.58) * light * (1.0 - light);
    if edge > 0.003 {
        mist += field_noise(pos * 0.115 + vec2<f32>(frame.fog_params.z * 0.018, 0.0)).x * edge * 1.25;
    }
    return clamp(mist, 0.0, 1.0);
}

//探索雾保留地形，远景叠加随昼夜变色的薄雾，近景不被雾色冲淡。
//将视线投到晶隙的斜光轴上。限制投影长度，避免平视和跨格时光束突然跳位。
fn cave_shaft(pos: vec3<f32>) -> vec3<f32> {
    let altitude = pos.y - frame.ground_color.w;
    if altitude <= -5.0 || altitude >= 42.0 { return vec3<f32>(0.0); }
    let axis = frame.sun_dir.xz / frame.sun_dir.y;
    let start = pos.xz - axis * altitude;
    let ray = frame.camera_pos.xyz - pos;
    let slope = ray.xz - axis * ray.y;
    let span = min(1.0, min((42.0 - altitude) / max(0.1, ray.y), 34.0 / max(0.1, length(slope))));
    let segment = slope * span;
    let cell = floor((start + segment * 0.5) / 112.0);
    let jitter = cell_noise(cell);
    let center = (cell + 0.5) * 112.0 + jitter * 22.0;
    let t = clamp(dot(center - start, segment) / max(dot(segment, segment), 0.001), 0.0, 1.0);
    let offset = start + segment * t - center;
    let d2 = dot(offset, offset);
    if d2 >= 225.0 { return vec3<f32>(0.0); }

    //屋顶和实心岩层遮住天光。柔和的外晕和中心亮度分别衰减。
    let dims = frame.terrain_size;
    let tile = min(vec2<u32>(max(pos.xz, vec2<f32>(0.0))), dims - vec2<u32>(1u));
    let roof = f32(skyline[tile.y * dims.x + tile.x] >> 16u);
    if roof > pos.y + 0.5 { return vec3<f32>(0.0); }
    let radial = exp2(-d2 / (30.0 + 10.0 * jitter.y)) * (1.0 - smoothstep(90.0, 225.0, d2));
    let air = radial * smoothstep(0.0, 25.0, length(ray) * span);
    let pool = exp2(-dot(start - center, start - center) * 0.028);
    let fade = smoothstep(-5.0, 0.5, altitude) * (1.0 - smoothstep(20.0, 42.0, altitude));
    return (vec3<f32>(0.031, 0.068, 0.088) * air + vec3<f32>(0.035, 0.077, 0.092) * pool)
        * fade * (0.84 + 0.16 * jitter.x) * (1.0 - 0.25 * frame.weather_extra.z);
}

//探索薄雾按真实可见度衰减，不让光柱提前揭示未探索区域。
fn atmosphere(lit: vec3<f32>, world_pos: vec3<f32>) -> vec3<f32> {
    let veil = exploration_mist(world_pos.xz);
    let night = frame.weather_extra.z;
    let horizon = mix(frame.sky_color.rgb, frame.sun_color.rgb, 0.16 * (1.0 - night));
    let luma = dot(lit, vec3<f32>(0.2126, 0.7152, 0.0722));
    let faded = mix(lit, vec3<f32>(luma), 0.40 * veil) * (1.0 - 0.60 * veil);
    let haze = horizon * vec3<f32>(0.074, 0.063, 0.092) * veil;
    let dist = length(frame.camera_pos.xyz - world_pos);
    if frame.fog_extinction > 0.0 {
        //沿视线积分线性增密的雾层，跨过井口时保留上部清晰轮廓。
        let start = (frame.fog_top - frame.camera_pos.y) / frame.fog_depth;
        let end = (frame.fog_top - world_pos.y) / frame.fog_depth;
        let lo = min(start, end);
        let hi = max(start, end);
        let a = clamp(lo, 0.0, 1.0);
        let b = clamp(hi, 0.0, 1.0);
        let area = 0.5 * (b * b - a * a) + max(hi - max(lo, 1.0), 0.0);
        let density = select(a, area / max(hi - lo, 0.0001), hi - lo > 0.0001);
        let trans = exp(-dist * frame.fog_extinction * density);
        let fade = smoothstep(frame.fog_params.x, frame.fog_params.y, dist);
        let color = depth_color((world_pos.y - frame.camera_pos.y) / max(dist, 0.001));
        return mix(color, faded + haze, trans * (1.0 - fade));
    }
    let far_fog = smoothstep(frame.fog_params.x, frame.fog_params.y, dist) * 0.68;
    let height_factor = exp(-max(world_pos.y - 10.0, 0.0) * 0.038);
    let low_fog = (1.0 - exp(-max(dist - 8.0, 0.0) * frame.weather_extra.y * height_factor)) * 0.78;
    //体积雾自行累积沿途密度，避免在近景重复叠加高度雾。
    let fog = far_fog + (1.0 - far_fog) * select(low_fog, 0.0, frame.effects.x != 0u);
    if frame.ground_color.w > 0.0 {
        let glow = cave_shaft(world_pos) * (1.0 - veil);
        return mix(faded + haze + glow, vec3<f32>(0.086, 0.12, 0.23), min(0.72, fog + dist * 0.00065));
    }
    return mix(faded + haze, horizon * 1.05, min(fog, 0.88));
}

//沿表面的两个坐标轴绘制世界格线。掠射角和远景下在相邻线挤到一起之前渐隐。
fn voxel_grid(in: MainVsOut) -> f32 {
    let pixel = max(fwidth(in.world_pos), vec3<f32>(0.0001));
    let edge = abs(fract(in.world_pos + 0.5) - 0.5) / pixel;
    let lines = (vec3<f32>(1.0) - smoothstep(vec3<f32>(0.12), vec3<f32>(1.0), edge))
        * (vec3<f32>(1.0) - abs(normalize(in.world_normal)))
        * (vec3<f32>(1.0) - smoothstep(vec3<f32>(0.12), vec3<f32>(0.25), pixel));
    return max(lines.x, max(lines.y, lines.z)) * f32(in.grid_surface);
}

//镜像保留真实表面法线和世界光照，反转观察方向，不绘制建造辅助线。
fn shade_voxel(in: MainVsOut, mirrored: bool) -> vec4<f32> {
    let n = normalize(in.world_normal);
    let l = normalize(frame.sun_dir.xyz);

    let ndotl = max(dot(n, l), 0.0);
    let shadow = sample_shadow(in.light_space_pos, ndotl);
    let ao = in.ao_spec.x;
    let spec = in.ao_spec.y;

    var base_color = in.color * in.tint.rgb;

    //在表面外侧取天际线，墙的内外两面分别判断屋顶，蓝图和脚手架不遮光。
    let dims = frame.terrain_size;
    let column = in.world_pos.xz + n.xz * 0.015;
    let cell = min(vec2<u32>(max(column, vec2<f32>(0.0))), dims - vec2<u32>(1u));
    let height = f32(skyline[cell.y * dims.x + cell.x] >> 16u) + 1.0;
    let cover = smoothstep(0.35, 1.65, height - in.world_pos.y);
    let sky_access = 1.0 - 0.55 * cover;
    let snow_amt = frame.weather_extra.x;
    if snow_amt > 0.0 && n.y > 0.0 && spec <= 0.5 {
        if abs(in.world_pos.y - height) < 2.0 {
            base_color = mix(base_color, vec3<f32>(1.0), n.y * snow_amt);
        }
    }

    // 晴朗/大风白昼地表缓慢流动的体素块状云影
    var cloud_shadow = 1.0;
    let cs_strength = frame.point_light_meta.w;
    if ndotl > 0.0 && cs_strength > 0.005 {
        let t = frame.fog_params.z * 0.014;
        let p1 = in.world_pos.xz * 0.018 + vec2<f32>(t * 1.15, t * 0.28);
        let p2 = in.world_pos.xz * 0.0095 - vec2<f32>(t * 0.32, t * 0.65);
        let c1 = sin(p1.x) * cos(p1.y) + sin(p1.x * 0.57 + p1.y * 0.83) * 0.6;
        let c2 = cos(p2.x + p2.y * 0.5) * 0.7;
        let cloud_mask = smoothstep(0.18, 0.78, (c1 + c2) * 0.5 + 0.35);
        cloud_shadow = 1.0 - cloud_mask * cs_strength;
    }

    let hemi_factor = n.y * 0.5 + 0.5;
    //斜阳照到的面偏蜜色，背光面保留天光和地面反射，夜里用淡蓝紫衬托灯火。
    let night = frame.weather_extra.z;
    let amber = (1.0 - night) * frame.weather_extra.w * (1.0 - 0.68 * l.y);
    let sky_fill = frame.sky_color.rgb + vec3<f32>(0.03, 0.008, 0.046) * night;
    let bounce = frame.ground_color.rgb + frame.sun_color.rgb * vec3<f32>(0.102, 0.058, 0.037);
    let ambient = mix(bounce, sky_fill, hemi_factor) * 0.64 * ao * sky_access;
    let sunlight = frame.sun_color.rgb * mix(vec3<f32>(1.0), vec3<f32>(1.15, 1.01, 0.86), amber);
    let sun_visibility = mix(0.14 * sky_access, 1.0, shadow) * cloud_shadow;
    let direct = sunlight * ndotl * sun_visibility * 0.92;

    var lit = base_color * (ambient + direct);
    if frame.effects.z != 0u {
        //背光面接收偏冷的天光和地面的暖色反射，掠射处用柔和高光勾出轮廓。
        var eye = frame.camera_pos.xyz;
        if mirrored { eye.y = 2.0 * frame.camera_pos.w - eye.y; }
        let v = normalize(eye - in.world_pos);
        let angle = 1.0 - saturate(dot(n, v));
        let rim = angle * angle * angle;
        let half_dir = normalize(v + l);
        let sky_light = mix(bounce * vec3<f32>(1.15, 0.93, 0.78), sky_fill, smoothstep(-0.75, 0.95, n.y));
        let indirect = sky_light * (0.56 + 0.09 * n.y) * ao * sky_access;
        let wrap = saturate((dot(n, l) + 0.13) / 1.13);
        let sun = sunlight * sun_visibility;
        let facing = saturate(dot(n, half_dir));
        let glint = pow(facing, 22.0) * (0.036 + 0.072 * rim);
        lit = base_color * (indirect + sun * wrap + bounce * (0.13 * ao * (1.0 - ndotl)));
        lit += (sun * (glint * ndotl + rim * wrap * 0.11) + sky_fill * rim * 0.038) * ao;
    }
    var pixel = in.clip_pos.xy;
    if mirrored && frame.point_light_meta.x > 0.0 {
        let original = project_world(in.world_pos);
        pixel = screen_uv(original.xy / max(original.w, 0.001)) * 64.0 / frame.tile_scale;
    }
    //日照只压低直射阳光下的灯效。屋内和投影中的灯仍能独立照亮受光面。
    let shade = max(cover, 1.0 - shadow * smoothstep(0.0, 0.45, ndotl));
    let exposure = max(frame.point_light_meta.y, mix(0.28, 1.15, shade));
    lit += base_color * accumulate_point_lights(pixel, in.world_pos, n, exposure);

    if frame.point_light_meta.z > 0.01 {
        lit += base_color * vec3<f32>(0.62, 0.74, 0.96) * frame.point_light_meta.z;
    }

    //只有点亮灯具的玻璃发光。灯架仍按表面法线受光，泛光使用场景自身的亮区。
    let emission = max(in.tint.a, 0.0) * max(spec - 1.0, 0.0);
    lit += base_color * vec3<f32>(1.0, 0.82, 0.58) * emission;
    //菌褶和晶尖采用高亮色，深色的柄和岩石保持漫反射。
    if in.tint.a < -1.5 && frame.ground_color.w > 0.0 {
        let glow = smoothstep(0.50, 0.91, max(base_color.g, base_color.b));
        lit += base_color * glow * (1.12 + 0.11 * sin(frame.fog_params.z * 1.6 + in.world_pos.y));
    }

    if !mirrored && frame.grid_instance != 0u {
        //跨越阴影时平滑过渡，避免同一条格线突然黑白反转。
        let brightness = dot(lit, vec3<f32>(0.2126, 0.7152, 0.0722));
        let grid_color = mix(vec3<f32>(0.32, 0.48, 0.58), lit * 0.19, smoothstep(0.08, 0.22, brightness));
        lit = mix(lit, grid_color, voxel_grid(in) * 0.76);
    }

    let final_rgb = atmosphere(lit, in.world_pos);

    if frame.fog_params.w > 0.0 {
        let gray = vec3<f32>(dot(final_rgb, vec3<f32>(0.2126, 0.7152, 0.0722)));
        if in.tint.a < 0.0 {
            return vec4<f32>(mix(gray, in.tint.rgb, 0.70), 1.0);
        }
        return vec4<f32>(gray, 1.0);
    }
    return vec4<f32>(final_rgb, 1.0);
}

@fragment
fn fs_main(in: MainVsOut) -> @location(0) vec4<f32> {
    return shade_voxel(in, false);
}

@group(1) @binding(0) var opaque_depth: texture_depth_2d;

//一次整数散列得到两条独立的水纹斜率，格点跨区块连续。
fn cell_noise(cell: vec2<f32>) -> vec2<f32> {
    let p = bitcast<vec2<u32>>(vec2<i32>(cell));
    var h = p.x * 0x8da6b343u ^ p.y * 0xd8163841u;
    h = (h ^ (h >> 16u)) * 0x7feb352du;
    h = h ^ (h >> 15u);
    return vec2<f32>(f32(h & 65535u), f32(h >> 16u)) * (2.0 / 65535.0) - 1.0;
}

//在格点之间缓慢流动，采样位置固定在世界坐标，镜头移动不会拖着水纹走。
fn field_noise(p: vec2<f32>) -> vec2<f32> {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(cell_noise(i), cell_noise(i + vec2<f32>(1.0, 0.0)), u.x);
    let b = mix(cell_noise(i + vec2<f32>(0.0, 1.0)), cell_noise(i + vec2<f32>(1.0)), u.x);
    return mix(a, b, u.y);
}

//河床深度决定水色，视线穿过的水量决定透明度，岸边和半浸物体都有浅色水线。
@fragment
fn fs_water(in: MainVsOut) -> @location(0) vec4<f32> {
    let pixel = in.clip_pos.xy;
    let bed_z = textureLoad(opaque_depth, vec2<i32>(pixel), 0);
    let ndc = pixel / vec2<f32>(textureDimensions(opaque_depth)) * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    let bed = frame.inv_relative_vp * vec4<f32>(ndc, bed_z, 1.0);
    let eye = frame.camera_pos.xyz - in.world_pos;
    let column = -eye - bed.xyz / max(bed.w, 0.00001);
    let thickness = length(column);
    let top = max(in.world_normal.y, 0.0);
    let depth = mix(thickness, max(column.y, 0.0), top);
    let deep = 1.0 - exp2(-0.62 * depth);

    //反射沿连续波面取样，避免倒影在相邻水纹格子之间跳变。
    let detail = (1.0 - smoothstep(32.0, 105.0, length(eye))) * top;
    let tile = (floor(in.world_pos.xz * 4.0) + 0.5) * 0.25;
    let reflect_water = frame.reflection_mix >= 0.0;
    let p = mix(in.world_pos.xz, tile, select(detail, 0.0, reflect_water));
    let t = frame.fog_params.z;
    let large = field_noise(p * 0.38 + t * vec2<f32>(0.085, -0.06));
    var fine = vec2<f32>(0.0);
    if detail > 0.0 {
        fine = field_noise(p.yx * vec2<f32>(1.35, 1.72) + t * vec2<f32>(0.24, 0.31)) * detail;
    }
    let slope = select(0.052 * large + 0.032 * fine, 0.027 * large + 0.009 * fine, reflect_water) * top;
    let n = normalize(in.world_normal + vec3<f32>(slope.x, 0.0, slope.y));
    let l = normalize(frame.sun_dir.xyz);
    let v = normalize(eye);

    let ndotl = max(dot(n, l), 0.0);
    let shadow = sample_shadow(in.light_space_pos, ndotl);
    let hemi = n.y * 0.5 + 0.5;
    let ambient = mix(frame.ground_color.rgb, frame.sky_color.rgb, hemi) * 0.65;
    let direct = frame.sun_color.rgb * ndotl * mix(0.42, 1.0, shadow) * 0.88;

    let skim = 1.0 - clamp(dot(n, v), 0.0, 1.0);
    let shallow = in.color * vec3<f32>(1.08, 1.12, 0.90) + vec3<f32>(0.048, 0.095, 0.026);
    let basin = in.color * vec3<f32>(0.36, 0.53, 0.73);
    let base = mix(shallow, basin, deep) * (1.0 + 0.074 * large.x + 0.055 * fine.y);
    let shore = (1.0 - smoothstep(0.04, 0.38, thickness)) * (0.76 + fine.x * 0.24) * top;
    let water = mix(base, vec3<f32>(0.49, 0.82, 0.83), shore * 0.63);
    var lit = water * (ambient + direct + 0.72 * accumulate_point_lights(pixel, in.world_pos, n, max(frame.point_light_meta.y, 1.0 - shadow)));
    let absorption = 1.0 - exp2(-0.58 * thickness);
    var alpha = min(0.94, 0.20 + 0.72 * absorption + 0.21 * shore + 0.08 * skim * skim);
    //编辑时透出河床上的格线、放置预览和工作目标。
    if frame.grid_instance != 0u {
        alpha = min(alpha, 0.36);
    } else if reflect_water && top > 0.9 {
        let ray = reflect(-v, n);
        let reflected = river_reflection(in.world_pos, ndc, ray, shadow, slope, thickness);
        let fresnel = (0.16 + 0.67 * pow(skim, 2.5) + 0.12 * deep) * smoothstep(0.02, 0.42, thickness);
        //反射只衰减一次，透明河床仍能透过未反射的部分。
        alpha += (1.0 - alpha) * fresnel;
        lit = mix(lit, reflected, fresnel / alpha);
    } else {
        lit = mix(lit, frame.sky_color.rgb, skim * skim * 0.15 * top);
    }
    let fleck = smoothstep(0.56, 0.88, fine.x) * smoothstep(0.08, 0.55, large.y);
    lit += frame.sun_color.rgb * (fleck * shadow * ndotl * 0.16);
    if frame.ground_color.w > 0.0 {
        let caustic = pow(max(0.0, 1.0 - abs(large.x + fine.y * 0.34) * 3.0), 4.0);
        lit += vec3<f32>(0.012, 0.21, 0.25) * (0.24 + caustic * 0.44 + shore);
    }

    let final_rgb = atmosphere(lit, in.world_pos);

    if frame.fog_params.w > 0.0 {
        let gray = vec3<f32>(dot(final_rgb, vec3<f32>(0.2126, 0.7152, 0.0722)));
        return vec4<f32>(gray, alpha);
    }
    return vec4<f32>(final_rgb, alpha);
}

@fragment
fn fs_overlay(in: MainVsOut) -> @location(0) vec4<f32> {
    let shaded = shade_voxel(in, false).rgb;
    //负透明度标识漫步幽灵。保留发色与衣物明暗，轮廓泛光，迎面相遇时淡出。
    if in.tint.a < 0.0 {
        let eye = frame.camera_pos.xyz - in.world_pos;
        let rim = 1.0 - abs(dot(normalize(in.world_normal), normalize(eye)));
        let light = 0.42 + dot(in.color, vec3<f32>(0.24, 0.54, 0.22));
        let glow = mix(in.tint.rgb, vec3<f32>(0.74, 0.96, 1.0), 0.24 + 0.46 * rim * rim);
        let opacity = (-in.tint.a + rim * 0.24) * smoothstep(0.25, 1.1, length(eye));
        return vec4<f32>(glow * light, opacity);
    }
    //施工预览接收场景阴影和灯光，同时保留用于辨认工序的提示色。
    let color = mix(shaded, in.color * in.tint.rgb, 0.24);
    return vec4<f32>(color, in.tint.a);
}

//场景颜色和粒子泛光在同一深度测试下输出。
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

//发射器用粒子颜色曲线着色，体素模型只提供形状。
@fragment
fn fs_particle(in: MainVsOut) -> ParticleOut {
    let gray = dot(in.tint.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    let color = vec4<f32>(select(in.tint.rgb, vec3<f32>(gray), frame.fog_params.w > 0.0), in.tint.a);
    return ParticleOut(color, color);
}

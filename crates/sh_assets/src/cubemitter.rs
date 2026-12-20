use crate::i18n as lang;
use serde_json::Value;

use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;

//标量曲线的时间与取值。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CurvePoint {
    pub t: f32,
    pub v: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct RgbCurvePoint {
    pub t: f32,
    pub rgb: [f32; 3],
}

#[derive(Debug, Clone)]
pub enum ScalarCurve {
    Constant(f32),
    RandomBetween(f32, f32),
    Curve(Vec<CurvePoint>),
    RandomBetweenCurves(Vec<CurvePoint>, Vec<CurvePoint>),
}

impl ScalarCurve {
    //按生命周期和粒子出生时的随机数取值。
    #[inline]
    pub fn sample(&self, t: f32, r: f32) -> f32 {
        match self {
            ScalarCurve::Constant(v) => *v,
            ScalarCurve::RandomBetween(a, b) => a + (b - a) * r,
            ScalarCurve::Curve(pts) => eval_curve(pts, t),
            ScalarCurve::RandomBetweenCurves(c0, c1) => {
                let v0 = eval_curve(c0, t);
                let v1 = eval_curve(c1, t);
                v0 + (v1 - v0) * r
            }
        }
    }
}

//爆发轨道可以指定多个毫秒时点，每一段独立抽取发射数量。
#[derive(Debug, Clone, Copy)]
pub struct Burst {
    pub time: f32,
    pub min: u32,
    pub max: u32,
}

//持续发射和定时爆发可以共用一条轨道。
#[derive(Debug, Clone)]
pub struct EmissionRate {
    pub continuous: Option<ScalarCurve>,
    pub bursts: Vec<Burst>,
}

#[derive(Debug, Clone, Copy)]
pub enum OriginShape {
    Point,
    Rectangle { width: f32, height: f32, inner: [f32; 2] },
    Cuboid { size: [f32; 3], inner: [f32; 3] },
    Cylinder { height: f32, radius: f32, inner: f32, arc: f32 },
    Sphere { radius: f32, inner: f32, arc: f32 },
    Cone { radius: f32, inner: f32, angle: f32, height: f32 },
}

#[derive(Debug, Clone)]
pub enum ColorStart {
    Constant([f32; 4]),
    RandomBetween([f32; 4], [f32; 4]),
}

impl ColorStart {
    pub fn sample(&self, r: f32) -> [f32; 4] {
        match self {
            ColorStart::Constant(c) => *c,
            ColorStart::RandomBetween(a, b) => [
                a[0] + (b[0] - a[0]) * r,
                a[1] + (b[1] - a[1]) * r,
                a[2] + (b[2] - a[2]) * r,
                a[3] + (b[3] - a[3]) * r,
            ],
        }
    }
}

//同一体素文件可按矩阵名选取不同形状，偏移由各发射器单独指定。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ParticleMesh {
    pub file: String,
    pub matrix: String,
}

//发射器的形状、混合方式和生命周期曲线在加载时解析。
#[derive(Debug, Clone)]
pub struct CubemitterDef {
    pub name: String,
    pub mesh: Option<ParticleMesh>,
    pub mesh_offset: [f32; 3],
    pub bloom: bool,
    pub duration_sec: f32,
    pub loops: bool,
    pub additive: bool,
    pub rate: EmissionRate,
    pub angle_deg: ScalarCurve,
    pub origin: OriginShape,
    pub translation: [Option<ScalarCurve>; 3],
    pub rotation: [Option<ScalarCurve>; 3],
    pub height_shadowed: bool,
    pub lifetime_sec: ScalarCurve,
    pub speed_start: ScalarCurve,
    pub speed_over_life: Option<ScalarCurve>,
    pub accel_x: Option<ScalarCurve>,
    pub accel_z: Option<ScalarCurve>,
    pub accel_y: Option<ScalarCurve>,
    pub vel_x: Option<ScalarCurve>,
    pub vel_y: Option<ScalarCurve>,
    pub vel_z: Option<ScalarCurve>,
    pub rot_x: Option<ScalarCurve>,
    pub rot_y: Option<ScalarCurve>,
    pub rot_z: Option<ScalarCurve>,
    pub axis_start: [Option<ScalarCurve>; 3],
    pub axis_scale: [Option<ScalarCurve>; 3],
    pub scale_start: ScalarCurve,
    pub scale_over_life: Option<ScalarCurve>,
    pub color_start: ColorStart,
    pub color_rgb_curve: Option<Vec<RgbCurvePoint>>,
    pub color_r: Option<ScalarCurve>,
    pub color_g: Option<ScalarCurve>,
    pub color_b: Option<ScalarCurve>,
    pub color_a: Option<ScalarCurve>,
}

impl CubemitterDef {
    //采样粒子在归一化生命周期 t 下的颜色。
    #[inline]
    pub fn sample_color_srgb(&self, t: f32, rand_r: f32, base: [f32; 4]) -> [f32; 4] {
        let mut rgb = if let Some(curve) = &self.color_rgb_curve {
            eval_rgb_curve(curve, t)
        } else {
            [base[0], base[1], base[2]]
        };
        if let Some(cr) = &self.color_r {
            rgb[0] = cr.sample(t, rand_r);
        }
        if let Some(cg) = &self.color_g {
            rgb[1] = cg.sample(t, rand_r);
        }
        if let Some(cb) = &self.color_b {
            rgb[2] = cb.sample(t, rand_r);
        }
        let a = self
            .color_a
            .as_ref()
            .map(|ca| ca.sample(t, rand_r))
            .unwrap_or(base[3]);
        [
            rgb[0].clamp(0.0, 1.0),
            rgb[1].clamp(0.0, 1.0),
            rgb[2].clamp(0.0, 1.0),
            a.clamp(0.0, 1.0),
        ]
    }
}

//按轨道的时间单位加载发射、运动与尺寸曲线。
pub fn load_cubemitter(vfs: &ModVfs, registry: &ModRegistry, uri: &str) -> Result<CubemitterDef> {
    let doc = registry.load_merged_json(vfs, uri)?;
    let shape = &doc["mesh"];
    let mesh = shape["file"].as_str().filter(|s| !s.is_empty()).map(|file| ParticleMesh {
        file: file.to_owned(),
        matrix: shape["matrix"].as_str().unwrap_or_default().to_owned(),
    });
    //雪花和少数方块轨道将部分偏移量保存成字符串。
    let mut mesh_offset = [0.0; 3];
    for (index, axis) in ["x", "y", "z"].into_iter().enumerate() {
        let Some(v) = shape["offset"].get(axis) else { continue };
        mesh_offset[index] = v.as_f64().or_else(|| v.as_str()?.parse().ok()).filter(|n| n.is_finite())
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.cubemitter.particle_model_offset_invalid", &[format_args!("{uri}"), format_args!("{axis}")])))? as f32;
    }

    let name = doc
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("cubemitter")
        .to_string();
    let duration_sec =
        (doc.get("duration").and_then(Value::as_f64).unwrap_or(1000.0) as f32 / 1000.0).max(0.001);
    let loops = doc.get("loops").and_then(Value::as_bool).unwrap_or(false);
    //泛光和加法混合是材质中两条独立的渲染通道。
    let material = doc["material"].as_str().ok_or_else(|| AssetError::Definition(lang::trf("assets.cubemitter.particle_lack_material", &[format_args!("{uri}")])))?;
    let path = if material.starts_with("materials/") { format!("stonehearth/data/horde/{material}") }
        else { material.to_owned() };
    let material = registry.load_merged_json(vfs, &path)?;
    let shaders = &material["shaders"];
    let additive = shaders.get("TRANSLUCENT_ADD").is_some();
    let bloom = shaders.get("BLOOM").is_some();
    let height_shadowed = shaders.get("TRANSLUCENT_HEIGHT_SHADOWED").is_some();
    if !additive && !height_shadowed && shaders.get("TRANSLUCENT").is_none() {
        return Err(AssetError::Definition(lang::trf("assets.cubemitter.particle_material_lack_transparent_rendering", &[format_args!("{uri}"), format_args!("{path}")])));
    }

    let em = doc.get("emission");
    let rate = parse_rate(&doc["emission"]);
    if rate.continuous.is_none() && rate.bursts.is_empty() {
        log::warn!("{}", lang::trf("assets.cubemitter.particle_orbital_lack_launch_rate", &[format_args!("{uri}")]));
    }
    let angle_deg = em
        .and_then(|e| e.get("angle"))
        .map(parse_scalar)
        .unwrap_or(ScalarCurve::RandomBetween(0.0, 45.0));
    let origin = em
        .and_then(|e| e.get("origin"))
        .map(parse_origin)
        .unwrap_or(OriginShape::Point);
    let curves = |node: Option<&Value>, key: &str| {
        ["x", "y", "z"].map(|axis| node.and_then(|v| v.get(format!("{key}_{axis}"))).map(parse_scalar))
    };
    let translation = curves(em, "translation");
    let rotation = curves(em, "rotation");

    let pt = doc.get("particle");
    let lifetime_ms = pt
        .and_then(|p| p.get("lifetime"))
        .and_then(|l| l.get("start"))
        .map(parse_scalar)
        .unwrap_or(ScalarCurve::Constant(1000.0));
    let lifetime_sec = scale_scalar(lifetime_ms, 0.001);

    let speed_start = pt
        .and_then(|p| p.get("speed"))
        .and_then(|s| s.get("start"))
        .map(parse_scalar)
        .unwrap_or(ScalarCurve::Constant(2.0));
    let speed_over_life = pt
        .and_then(|p| p.get("speed"))
        .and_then(|s| s.get("over_lifetime"))
        .map(parse_scalar);

    let accel_y = pt
        .and_then(|p| p.get("acceleration"))
        .and_then(|a| a.get("over_lifetime_y"))
        .map(parse_scalar);
    let vel_x = pt
        .and_then(|p| p.get("velocity"))
        .and_then(|v| v.get("over_lifetime_x"))
        .map(parse_scalar);
    let vel_y = pt
        .and_then(|p| p.get("velocity"))
        .and_then(|v| v.get("over_lifetime_y"))
        .map(parse_scalar);
    let vel_z = pt
        .and_then(|p| p.get("velocity"))
        .and_then(|v| v.get("over_lifetime_z"))
        .map(parse_scalar);
    let rot_x = pt
        .and_then(|p| p.get("rotation"))
        .and_then(|r| r.get("over_lifetime_x"))
        .map(parse_scalar);
    let rot_y = pt
        .and_then(|p| p.get("rotation"))
        .and_then(|r| r.get("over_lifetime_y"))
        .map(parse_scalar);

    let scale_start = pt
        .and_then(|p| p.get("scale"))
        .and_then(|s| s.get("start"))
        .map(parse_scalar)
        .unwrap_or(ScalarCurve::Constant(0.25));
    let scale_over_life = pt
        .and_then(|p| p.get("scale"))
        .and_then(|s| s.get("over_lifetime"))
        .map(parse_scalar);

    let color_node = pt.and_then(|p| p.get("color"));
    let color_start = color_node
        .and_then(|c| c.get("start"))
        .map(parse_color_start)
        .unwrap_or(ColorStart::Constant([0.85, 0.82, 0.76, 1.0]));
    let color_rgb_curve = color_node
        .and_then(|c| c.get("over_lifetime"))
        .and_then(parse_rgb_curve);
    let color_r = color_node.and_then(|c| c.get("over_lifetime_r")).map(parse_scalar);
    let color_g = color_node.and_then(|c| c.get("over_lifetime_g")).map(parse_scalar);
    let color_b = color_node.and_then(|c| c.get("over_lifetime_b")).map(parse_scalar);
    let color_a = color_node.and_then(|c| c.get("over_lifetime_a")).map(parse_scalar);

    Ok(CubemitterDef {
        name,
        mesh,
        mesh_offset,
        bloom,
        duration_sec,
        loops,
        additive,
        rate,
        angle_deg,
        origin,
        translation,
        rotation,
        height_shadowed,
        lifetime_sec,
        speed_start,
        speed_over_life,
        accel_x: doc.pointer("/particle/acceleration/over_lifetime_x").map(parse_scalar),
        accel_y,
        accel_z: doc.pointer("/particle/acceleration/over_lifetime_z").map(parse_scalar),
        vel_x,
        vel_y,
        vel_z,
        rot_x,
        rot_y,
        rot_z: doc.pointer("/particle/rotation/over_lifetime_z").map(parse_scalar),
        axis_start: curves(doc.pointer("/particle/scale"), "start"),
        axis_scale: curves(doc.pointer("/particle/scale"), "over_lifetime"),
        scale_start,
        scale_over_life,
        color_start,
        color_rgb_curve,
        color_r,
        color_g,
        color_b,
        color_a,
    })
}

fn eval_curve(pts: &[CurvePoint], t: f32) -> f32 {
    if pts.is_empty() {
        return 1.0;
    }
    if t <= pts[0].t {
        return pts[0].v;
    }
    if let [a, b] = pts && a.t == 0.0 && b.t == 1.0 {
        return if t <= 1.0 { a.v + (b.v - a.v) * t } else { b.v };
    }
    for w in pts.windows(2) {
        if t <= w[1].t {
            let span = (w[1].t - w[0].t).max(1e-5);
            let frac = (t - w[0].t) / span;
            return w[0].v + (w[1].v - w[0].v) * frac;
        }
    }
    pts[pts.len() - 1].v
}

//粒子和动态光源使用相同的颜色关键帧插值。
pub fn eval_rgb_curve(pts: &[RgbCurvePoint], t: f32) -> [f32; 3] {
    if pts.is_empty() {
        return [1.0, 1.0, 1.0];
    }
    if t <= pts[0].t {
        return pts[0].rgb;
    }
    for w in pts.windows(2) {
        if t <= w[1].t {
            let span = (w[1].t - w[0].t).max(1e-5);
            let frac = (t - w[0].t) / span;
            return [
                w[0].rgb[0] + (w[1].rgb[0] - w[0].rgb[0]) * frac,
                w[0].rgb[1] + (w[1].rgb[1] - w[0].rgb[1]) * frac,
                w[0].rgb[2] + (w[1].rgb[2] - w[0].rgb[2]) * frac,
            ];
        }
    }
    pts[pts.len() - 1].rgb
}

//单条粒子颜色曲线从属性的值数组读取。
fn parse_rgb_curve(node: &Value) -> Option<Vec<RgbCurvePoint>> {
    rgb_points(node.get("values")?)
}

//提取时间和三个颜色分量，供两条曲线间的随机取样复用。
pub fn rgb_points(values: &Value) -> Option<Vec<RgbCurvePoint>> {
    let vals = values.as_array()?;
    let mut pts = Vec::new();
    for item in vals {
        let arr = item.as_array()?;
        if arr.len() >= 4 {
            pts.push(RgbCurvePoint {
                t: arr[0].as_f64()? as f32,
                rgb: [
                    arr[1].as_f64()? as f32,
                    arr[2].as_f64()? as f32,
                    arr[3].as_f64()? as f32,
                ],
            });
        }
    }
    if pts.is_empty() { None } else { Some(pts) }
}

//显式爆发轨道以自身的时点和数量为准，持续轨道另取同级的爆发列表。
fn parse_rate(emission: &Value) -> EmissionRate {
    let rate = &emission["rate"];
    let burst_only = rate["kind"] == "BURST";
    let continuous = emission.get("rate").filter(|_| !burst_only).map(parse_scalar);
    let rows = if burst_only { &rate["values"] } else { &emission["bursts"] };
    let mut keys = Vec::new();
    for row in rows.as_array().into_iter().flatten() {
        let (Some(ms), Some(count)) = (row[0].as_f64(), row[1].as_f64()) else {
            log::warn!("{}", lang::trf("assets.cubemitter.point_quantity_particles_when_they", &[format_args!("{row}")]));
            continue;
        };
        let a = count as u32;
        let b = row[2].as_f64().unwrap_or(count) as u32;
        keys.push(Burst { time: ms as f32 / 1000.0, min: a.min(b), max: a.max(b) });
    }
    keys.sort_by(|a, b| a.time.total_cmp(&b.time));
    EmissionRate { continuous, bursts: keys }
}

fn parse_origin(node: &Value) -> OriginShape {
    let surface = node.get("surface").and_then(Value::as_str).unwrap_or("POINT");
    let vals = node.get("values").and_then(Value::as_array);
    let num = |i: usize, def: f32| -> f32 {
        vals.and_then(|a| a.get(i))
            .and_then(Value::as_f64)
            .map(|v| v as f32)
            .unwrap_or(def)
    };
    match surface {
        "RECTANGLE" => OriginShape::Rectangle {
            width: num(0, 1.0), height: num(1, 1.0), inner: [num(2, 0.0), num(3, 0.0)],
        },
        "CUBOID" | "BOX" => OriginShape::Cuboid {
            size: [num(0, 1.0), num(1, 1.0), num(2, 1.0)],
            inner: [num(3, 0.0), num(4, 0.0), num(5, 0.0)],
        },
        "CYLINDER" => OriginShape::Cylinder {
            height: num(0, 0.0), radius: num(1, 0.0), inner: num(2, 0.0), arc: num(3, 360.0).to_radians(),
        },
        "SPHERE" => OriginShape::Sphere {
            radius: num(0, 0.0), inner: num(1, 0.0), arc: num(2, 360.0).to_radians(),
        },
        "CONE" => OriginShape::Cone {
            radius: num(0, 0.0), inner: num(1, 0.0), angle: num(2, 0.0).to_radians(), height: num(3, 0.0),
        },
        _ => OriginShape::Point,
    }
}

//读取发射器和灯光共用的标量曲线。
pub fn parse_scalar(node: &Value) -> ScalarCurve {
    let kind = node.get("kind").and_then(Value::as_str).unwrap_or("CONSTANT");
    let vals = node.get("values").and_then(Value::as_array);
    match kind {
        "RANDOM_BETWEEN" => {
            let a = vals.and_then(|v| v.first()).and_then(Value::as_f64).unwrap_or(0.0) as f32;
            let b = vals.and_then(|v| v.get(1)).and_then(Value::as_f64).unwrap_or(a as f64) as f32;
            if a == b { ScalarCurve::Constant(a) } else { ScalarCurve::RandomBetween(a, b) }
        }
        "CURVE" => ScalarCurve::Curve(parse_points(vals)),
        "RANDOM_BETWEEN_CURVES" => {
            let c0 = vals.and_then(|v| v.first()).and_then(Value::as_array);
            let c1 = vals.and_then(|v| v.get(1)).and_then(Value::as_array);
            //上下界重合时直接使用一条曲线，避免每帧重复插值。
            let (a, b) = (parse_points(c0), parse_points(c1));
            if a == b { ScalarCurve::Curve(a) } else { ScalarCurve::RandomBetweenCurves(a, b) }
        }
        _ => {
            let v = vals.and_then(|a| a.first()).and_then(Value::as_f64).unwrap_or(0.0) as f32;
            ScalarCurve::Constant(v)
        }
    }
}

fn parse_points(arr: Option<&Vec<Value>>) -> Vec<CurvePoint> {
    let Some(items) = arr else { return Vec::new(); };
    items
        .iter()
        .filter_map(|p| {
            let pair = p.as_array()?;
            Some(CurvePoint {
                t: pair.first()?.as_f64()? as f32,
                v: pair.get(1)?.as_f64()? as f32,
            })
        })
        .collect()
}

fn parse_color_start(node: &Value) -> ColorStart {
    let kind = node.get("kind").and_then(Value::as_str).unwrap_or("CONSTANT");
    let Some(vals) = node.get("values").and_then(Value::as_array) else {
        return ColorStart::Constant([1.0, 1.0, 1.0, 1.0]);
    };
    if kind == "RANDOM_BETWEEN" {
        ColorStart::RandomBetween(parse_rgba(vals.first()), parse_rgba(vals.get(1)))
    } else {
        ColorStart::Constant(parse_rgba(node.get("values")))
    }
}

fn parse_rgba(val: Option<&Value>) -> [f32; 4] {
    let Some(arr) = val.and_then(Value::as_array) else {
        return [1.0, 1.0, 1.0, 1.0];
    };
    [
        arr.first().and_then(Value::as_f64).unwrap_or(1.0) as f32,
        arr.get(1).and_then(Value::as_f64).unwrap_or(1.0) as f32,
        arr.get(2).and_then(Value::as_f64).unwrap_or(1.0) as f32,
        arr.get(3).and_then(Value::as_f64).unwrap_or(1.0) as f32,
    ]
}

fn scale_scalar(sc: ScalarCurve, factor: f32) -> ScalarCurve {
    match sc {
        ScalarCurve::Constant(v) => ScalarCurve::Constant(v * factor),
        ScalarCurve::RandomBetween(a, b) => ScalarCurve::RandomBetween(a * factor, b * factor),
        ScalarCurve::Curve(mut pts) => {
            for p in &mut pts { p.v *= factor; }
            ScalarCurve::Curve(pts)
        }
        ScalarCurve::RandomBetweenCurves(mut c0, mut c1) => {
            for p in &mut c0 { p.v *= factor; }
            for p in &mut c1 { p.v *= factor; }
            ScalarCurve::RandomBetweenCurves(c0, c1)
        }
    }
}

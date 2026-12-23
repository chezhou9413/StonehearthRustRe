use glam::{EulerRot, Mat4, Quat, Vec3};
use sh_assets::{AssetDatabase, biomes::Mount};
use sh_sim::walk::mount::MountPose;
use crate::{mesh::build_qb_matrix_mesh, renderer::GpuMesh};

//各动作给出关节在对应极值时的欧拉角，单位为度。
#[derive(serde::Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Joint {
    name: String,
    parent: Option<String>,
    pivot: Vec3,
    absolute: bool,
    delay: f32,
    compress: f32,
    rest: Vec3,
    air: Vec3,
    beat: Vec3,
    turn: Vec3,
    brake: Vec3,
    tuck: Vec3,
    breath: Vec3,
    sway: Vec3,
    pet: Vec3,
    blink: Vec3,
    fire: Option<Vec3>,
    aim: bool,
    rider_only: bool,
}

//矩阵与枢轴在载入时配对，采样时只读取父级下标。
struct Part {
    joint: Joint,
    parent: Option<usize>,
    mesh: GpuMesh,
    fire_mesh: Option<GpuMesh>,
}

pub(crate) struct MountRig(Vec<Part>);

impl MountRig {
    //按模组声明的父子顺序上传网格，拒绝断开的骨架和重复矩阵。
    pub fn load(device: &wgpu::Device, assets: &AssetDatabase, spec: &Mount) -> Result<Self, String> {
        let joints: Vec<Joint> = assets.registry.definition(&assets.vfs, &spec.rig).map_err(|e| e.to_string())?;
        let mut model = assets.load_qb(&spec.model).map_err(|e| e.to_string())?;
        let mut drake = spec.fire_drake.as_ref().map(|d| assets.load_qb(&d.model))
            .transpose().map_err(|e| e.to_string())?;
        if joints.is_empty() || joints.len() > 64 || joints.len() != model.matrices.len()
            || drake.as_ref().is_some_and(|d| d.matrices.len() != joints.len()) {
            return Err(format!("{} · {} / {}", spec.rig, joints.len(), model.matrices.len()));
        }
        let mut parts: Vec<Part> = Vec::with_capacity(joints.len());
        for joint in joints {
            let invalid = || format!("{} · {}", spec.rig, joint.name);
            let find = |name: &str| parts.iter().position(|p| p.joint.name == name);
            if find(&joint.name).is_some() || !(0.0..1.0).contains(&joint.compress) { return Err(invalid()); }
            let parent = joint.parent.as_ref().map(|p| find(p).ok_or_else(invalid)).transpose()?;
            let upload = |model: &mut sh_assets::qb::QbModel| {
                let i = model.matrices.iter().position(|m| m.name == joint.name).ok_or_else(invalid)?;
                let data = build_qb_matrix_mesh(&model.matrices.swap_remove(i), Vec3::ZERO);
                Ok::<_, String>(GpuMesh::upload(device, &data, &joint.name))
            };
            let mesh = upload(&mut model)?;
            let fire_mesh = drake.as_mut().map(upload).transpose()?;
            parts.push(Part { joint, parent, mesh, fire_mesh });
        }
        Ok(Self(parts))
    }

    //翼腕跟随上臂端点，绝对角度避免把父骨的拍打幅度叠加到翼尖。
    pub fn sample<'a>(&'a self, m: MountPose, scale: f32, time: f32, feet: Option<Vec3>, first_person: bool,
                      mut draw: impl FnMut(&'a GpuMesh, Mat4)) {
        //拾取和绘制使用同一套侧头动作，靠近时头部跟随主人。
        let attention = feet.filter(|_| !m.ridden).map_or(0.0, |feet| {
            let delta = feet - m.pos;
            let side = (Quat::from_rotation_y(-m.yaw) * delta).x;
            (side * 0.35).clamp(-1.0, 1.0) * ((12.0 - delta.length()) * 0.2).clamp(0.0, 1.0)
        });
        let root = Mat4::from_rotation_translation(m.rotation(), m.center())
            * Mat4::from_translation(Vec3::NEG_Y * 1.8) * Mat4::from_scale(Vec3::splat(scale));
        let mut local = [Mat4::IDENTITY; 64];
        let breath = (time * 2.0).sin();
        let closed = time.rem_euclid(4.3) < 0.14 || m.pet > 0.8;
        for (i, part) in self.0.iter().enumerate() {
            let j = &part.joint;
            if j.rider_only && !first_person { continue; }
            if j.blink != Vec3::ZERO && !closed { continue; }
            let parent = part.parent.map_or(Mat4::IDENTITY, |p| local[p]);
            let rotation = j.rest.lerp(j.air, m.spread) + j.breath * breath
                + j.sway * (time * 2.7 - j.delay).sin()
                + j.beat * ((m.phase - j.delay).sin() * m.flap)
                + j.pet * m.pet + j.turn * (attention-m.bank) + j.brake * m.brake + j.tuck * m.tuck;
            //喷火时稳住颈部，头和下颚跟随实际射线，翅膀和长尾继续飞行动作。
            let r = if let (Some(pitch), Some(fire)) = (m.breath_pitch, j.fire) {
                fire * (std::f32::consts::PI / 180.0) - if j.aim { Vec3::X * pitch } else { Vec3::ZERO }
            } else { rotation * (std::f32::consts::PI / 180.0) };
            let pivot = j.pivot + j.blink;
            let at = if j.absolute { Mat4::from_translation(parent.transform_point3(pivot)) }
                else { parent * Mat4::from_translation(pivot) };
            let fold = 1.0 - j.compress * (1.0 - m.spread);
            local[i] = at * Mat4::from_quat(Quat::from_euler(EulerRot::ZYX, r.z, r.y, r.x))
                * Mat4::from_scale(Vec3::new(1.0, 1.0, fold)) * Mat4::from_translation(-j.pivot);
            let mesh = if m.fire_drake { part.fire_mesh.as_ref().unwrap() } else { &part.mesh };
            draw(mesh, root * local[i]);
        }
    }
}

use std::collections::HashMap;
use glam::{IVec3, Mat4, Quat, Vec3};
use sh_sim::AnimState;
use crate::motion::Pose;

use sh_assets::qb::QbMatrix;
use sh_assets::rig::RigSkeleton;

use super::{GpuMesh, MeshData, append_mesh, build_qb_matrix_mesh};

//每个外观保留自己的骨名，相同的局部模型共享显存和绘制批次。
pub(crate) struct BodyPart {
    pub bone_name: String,
    pub mesh: usize,
    joint: Option<Joint>,
}

//附属部件只在建模时确定转轴，沿用头部和骨盆的完整姿态。
enum Joint {
    Ear { base: Vec3, side: f32 },
    Tail { base: Vec3, tip: Option<Vec3> },
}

impl Joint {
    //动作切换时插值局部旋转，移动中的尾尖比尾根稍晚转向。
    fn transform(&self, pose: &Pose, id: u32) -> Mat4 {
        let seed = (id % 101) as f32 * 2.39996;
        let angle = |state, t: f32| {
            use AnimState::*;
            let (rate, swing, alert): (f32, f32, f32) = match state {
                Sleep | SleepFlat | KnockoutFall | Incapacitated | Carried => (1.4, 0.018, -0.23),
                Walk | CarryWalk | ClimbUp | ClimbDown => (8.6, 0.22, 0.07),
                Run | Panic | Dodge | Swim => (12.0, 0.34, 0.20),
                MeleeSwing | MeleeBackhand | CombatIdle | BowShot | CombatHit => (9.0, 0.19, 0.24),
                Hoe | Chop | Work | Fiddle | Saw | Chisel => (5.8, 0.14, 0.10),
                _ => (2.7, 0.10, 0.0),
            };
            let p: f32 = t * rate + seed;
            match *self {
                Self::Ear { side, .. } => {
                    let phase = (t * 2.0 + seed + side * 0.31).sin().max(0.0);
                    let flick = phase.powi(32) * (t * 24.0 + side).sin() * swing.min(0.12) * 2.3;
                    Vec3::new(alert + swing * 0.36 * p.sin(), 0.0, side * (0.04 * p.cos() + flick))
                }
                Self::Tail { .. } => Vec3::new(swing * p.sin(), alert + 0.4 * swing * p.cos(),
                    (swing + 0.04) * (p - 0.85).sin()),
            }
        };
        let mut a = angle(pose.anim_state, pose.anim_time);
        if pose.anim_blend < 0.999 {
            let t = pose.anim_blend.clamp(0.0, 1.0);
            a = angle(pose.prev_anim_state, pose.prev_anim_time).lerp(a, t*t*(3.0-2.0*t));
        }
        let rotate = |origin: Vec3, q: Quat| Mat4::from_rotation_translation(q, origin - q * origin);
        match *self {
            Self::Ear { base, .. } => rotate(base, Quat::from_rotation_x(a.x) * Quat::from_rotation_z(a.z)),
            Self::Tail { base, tip } => {
                let root = rotate(base, Quat::from_rotation_y(a.x) * Quat::from_rotation_x(a.y));
                if let Some(p) = tip { root * rotate(p, Quat::from_rotation_y(a.z)) } else { root }
            }
        }
    }
}

impl BodyPart {
    //普通部件直接取动画骨骼，不参与耳尾摆动计算。
    pub fn sample(&self, local: &impl Fn(&str) -> Mat4, pose: &Pose, id: u32) -> Mat4 {
        let bone = local(&self.bone_name);
        if let Some(joint) = &self.joint { bone * joint.transform(pose, id) } else { bone }
    }
}

//阴影只读取顶点位置。与网格生成一致，透明体素为空，其余体素都投影。
#[derive(PartialEq, Eq, Hash)]
struct ShadowLayer {
    pos: IVec3,
    size: [u32; 3],
    filled: Vec<bool>,
}

//主画面按完整模型合批，阴影按轴心和各层实际占格合批。
#[derive(Default)]
pub(crate) struct BodyMeshes {
    indices: HashMap<([u32; 3], Vec<QbMatrix>), usize>,
    silhouettes: HashMap<([u32; 3], Vec<ShadowLayer>), usize>,
    pub shadow_mesh: Vec<usize>,
    pub distant: Vec<usize>,
    pub meshes: Vec<GpuMesh>,
}

impl BodyMeshes {
    //居民、旅商和魔像在外观首次出现时逐骨绑定，已存在的部件无需重新建网格。
    pub fn bind(&mut self, device: &wgpu::Device, rig: &RigSkeleton, grouped: HashMap<String, Vec<QbMatrix>>) -> Vec<BodyPart> {
        let mut parts = Vec::with_capacity(grouped.len());
        //耳朵以底边为轴，分段尾巴以每段靠近身体的一端为轴。
        let joint_base = |m: &QbMatrix, ear: bool| {
            let size = Vec3::from_array(m.size.map(|n| n as f32));
            let p = m.pos.as_vec3() + size * if ear { Vec3::new(0.5, 0.0, 0.5) } else { Vec3::new(0.5, 0.5, 0.0) };
            Vec3::new(p.x, p.y, -p.z)
        };
        let tail = grouped.get("tail").map(|ms| joint_base(&ms[0], false));
        for (name, matrices) in grouped {
            let parent = match name.as_str() {
                "leftEar" | "rightEar" => "head", "tail" | "tailTip" => "pelvis", _ => &name,
            };
            let pivot = rig.bones.get(parent).copied().unwrap_or(rig.root_pivot);
            let joint = match name.as_str() {
                "leftEar" | "rightEar" => Some(Joint::Ear { base: joint_base(&matrices[0], true) - pivot,
                    side: if name == "leftEar" { 1.0 } else { -1.0 } }),
                "tail" | "tailTip" => tail.map(|p| Joint::Tail { base: p - pivot,
                    tip: (name == "tailTip").then(|| joint_base(&matrices[0], false) - pivot) }),
                _ => None,
            };
            let bone_name = parent.to_owned();
            let key = (pivot.to_array().map(f32::to_bits), matrices);
            let mesh = if let Some(&id) = self.indices.get(&key) {
                id
            } else {
                let mut data = MeshData::default();
                for matrix in &key.1 {
                    append_mesh(&mut data, &build_qb_matrix_mesh(matrix, pivot));
                }
                if data.indices.is_empty() { continue; }
                let id = self.meshes.len();
                //只在第一次绑定外观时比较一次，直接复用相同形状的现有网格。
                let layers = key.1.iter().map(|m| ShadowLayer {
                    pos: m.pos,
                    size: m.size,
                    filled: m.voxels.iter().map(|v| v[3] != 0).collect(),
                }).collect();
                let shadow = *self.silhouettes.entry((key.0, layers)).or_insert(id);
                self.shadow_mesh.push(shadow);
                self.meshes.push(GpuMesh::upload(device, &data, &bone_name));
                self.distant.push(id);
                if let Some(far) = super::distant_mesh(device, &data, data.indices.len(), &bone_name) {
                    let lod = self.meshes.len();
                    self.distant[id] = lod;
                    self.distant.push(lod);
                    self.shadow_mesh.push(self.distant[shadow]);
                    self.meshes.push(far);
                }
                self.indices.insert(key, id);
                id
            };
            parts.push(BodyPart { bone_name, mesh, joint });
        }
        parts
    }
}

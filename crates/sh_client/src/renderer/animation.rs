use glam::Mat4;
use sh_sim::AnimState;

use crate::mesh::InstanceRaw;
use crate::motion::Pose;
use super::{GpuMesh, InstancedDraw};

//同一部件的主画面和阴影实例共用中间一段，画面外的投影不占主画面绘制批次。
#[derive(Default)]
pub(super) struct BodyBatch {
    main: Vec<InstanceRaw>,
    shared: Vec<InstanceRaw>,
    shadow: Vec<InstanceRaw>,
}

impl BodyBatch {
    //只重置上一帧用过的部件，保留各自的容量。
    pub fn clear(&mut self) {
        self.main.clear();
        self.shared.clear();
        self.shadow.clear();
    }

    //首个实例加入时通知调用方登记本帧的活跃网格。
    pub fn push(&mut self, instance: InstanceRaw, main: bool, shadow: bool) -> bool {
        let first = self.main.is_empty() && self.shared.is_empty() && self.shadow.is_empty();
        if !main { self.shadow.push(instance); }
        else if !shadow { self.main.push(instance); }
        else { self.shared.push(instance); }
        first
    }

    //每个实例仅上传一次。相同形状的连续投影合并，跳过只在主画面可见的实例。
    pub fn submit<'a>(&self, staging: &mut Vec<InstanceRaw>, mesh: &'a GpuMesh, silhouette: &'a GpuMesh,
        main: &mut Vec<InstancedDraw<'a>>, shadow: &mut Vec<InstancedDraw<'a>>) {
        let start = staging.len() as u32;
        staging.extend_from_slice(&self.main);
        let shadow_start = staging.len() as u32;
        staging.extend_from_slice(&self.shared);
        let main_end = staging.len() as u32;
        staging.extend_from_slice(&self.shadow);
        let end = staging.len() as u32;
        if start < main_end { main.push(InstancedDraw::new(mesh, start..main_end)); }
        if shadow_start == end { return; }
        if let Some(last) = shadow.last_mut()
            && std::ptr::eq(last.mesh, silhouette) && last.instances.end == shadow_start {
            last.instances.end = end;
        } else {
            shadow.push(InstancedDraw::new(silhouette, shadow_start..end));
        }
    }
}

//只缓存局部骨骼，根节点的位置和朝向始终按显示帧插值。
#[derive(Default)]
pub(super) struct BodyFrame {
    pub parts: Vec<Mat4>,
    last: Option<Sample>,
}

//可见槽位会换人，外观、心情和水中待机也会改变所用剪辑。
#[derive(PartialEq)]
struct Sample {
    id: u32,
    template: usize,
    state: AnimState,
    recipe: Option<usize>,
    time: f32,
    mood: Option<u8>,
    posture: Option<usize>,
    swimming: bool,
}

impl BodyFrame {
    //只在动作时间完全相同时复用。过渡和武器动作还有其他采样条件，逐帧计算。
    pub fn reuse(&mut self, id: u32, template: usize, pose: &Pose, recipe: Option<usize>, reacting: bool) -> bool {
        if reacting || pose.anim_blend < 0.999 || pose.fighting || Pose::uses_weapon_clip(pose.anim_state) {
            self.last = None;
            return false;
        }
        let current = Sample {
            id, template, recipe, state: pose.anim_state, time: pose.anim_time,
            mood: pose.mood, posture: pose.posture, swimming: pose.swimming,
        };
        let unchanged = self.last.as_ref() == Some(&current);
        self.last = Some(current);
        unchanged
    }
}

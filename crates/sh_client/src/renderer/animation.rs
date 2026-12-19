use glam::Mat4;
use sh_sim::AnimState;

use crate::motion::Pose;

//只缓存局部骨骼。根节点的位置和朝向始终按显示帧插值，转弯和跨格不会跳动。
#[derive(Default)]
pub(super) struct BodyFrame {
    pub parts: Vec<Mat4>,
    last: Option<Sample>,
}

//同一可见槽位可能换人，外观、心情和水中待机也会改变所用剪辑。
struct Sample {
    id: u32,
    template: usize,
    pose: Pose,
}

impl BodyFrame {
    //只降低循环动作的采样频率。混合过渡、战斗、制作、抓举和选中角色逐帧采样。
    pub fn reuse(&mut self, id: u32, template: usize, pose: &mut Pose, pixels: f32, precise: bool) -> bool {
        if precise || pixels >= 80.0 || pose.anim_blend < 0.999 || pose.fighting
            || !matches!(pose.anim_state, AnimState::Idle | AnimState::Walk | AnimState::Run |
                AnimState::CarryWalk | AnimState::CarryIdle | AnimState::Sleep | AnimState::SitChair)
        {
            self.last = None;
            return false;
        }
        let rate = if pixels >= 40.0 { 30.0 } else if pixels >= 18.0 { 15.0 } else { 10.0 };
        //不同居民错开换帧时间，避免整批闲置角色同时刷新。
        let phase = (id.wrapping_mul(2654435761) >> 16) as f32 / 65536.0;
        let frame = |time: f32| (time * rate + phase).floor();
        if let Some(last) = &self.last
            && last.id == id && last.template == template
            && pose.anim_state == last.pose.anim_state && pose.mood == last.pose.mood
            && pose.swimming == last.pose.swimming && pose.anim_time >= last.pose.anim_time
            && frame(pose.anim_time) == frame(last.pose.anim_time)
        {
            //本帧的装备和手持物必须和已采样的身体处于同一时刻。
            pose.anim_time = last.pose.anim_time;
            return true;
        }
        self.last = Some(Sample { id, template, pose: *pose });
        false
    }
}

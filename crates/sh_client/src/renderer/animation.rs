use glam::Mat4;
use sh_sim::AnimState;

use crate::motion::Pose;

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

use glam::Vec3;
use sh_sim::{AnimState, ConnectedPlayer, GameWorld};

use super::{Pose, RenderMotion};

impl RenderMotion {
    //联机幽灵按真实时间追随足点。离开漫步就清除，重新落在远处时不穿过沿途房间。
    pub(crate) fn update_ghosts(&mut self, world: &GameWorld, dt: f32) {
        let t = 1.0 - (-14.0 * dt).exp();
        for (id, slot) in self.ghosts.iter_mut().enumerate() {
            let Some(walk) = world.walkers[id].filter(|_| id != world.viewer as usize) else {
                *slot = None;
                continue;
            };
            let feet = Vec3::from_array(walk.feet);
            let Some(pose) = slot.as_mut().filter(|p| p.pos.distance_squared(feet) < 16.0) else {
                let mut pose = Pose::moving(walk.feet, walk.yaw, 0.0, true);
                pose.prev_anim_state = AnimState::Idle;
                pose.anim_blend = 0.0;
                *slot = Some(pose);
                continue;
            };
            let step = (feet - pose.pos) * t;
            pose.pos += step;
            let turn = walk.yaw - pose.yaw;
            pose.yaw += turn.sin().atan2(turn.cos()) * t;
            //攀爬动作只随实际升降推进，停在梯中时保持抓梯姿势。
            if walk.climbing {
                let descending = if step.y.abs() > dt * 0.05 {
                    step.y < 0.0
                } else {
                    pose.anim_state == AnimState::ClimbDown
                };
                pose.anim_state = if descending { AnimState::ClimbDown } else { AnimState::ClimbUp };
                pose.anim_time += step.y.abs() / sh_sim::walk::CLIMB_SPEED;
                pose.anim_blend = 1.0;
                continue;
            }
            pose.anim_state = AnimState::Walk;
            //步幅只看水平距离，跳跃和台阶高度不会加快摆臂。
            let distance = step.with_y(0.0).length();
            pose.anim_time += distance / 4.2;
            pose.prev_anim_time += dt;
            let moving = if distance > dt * 0.2 { 1.0 } else { 0.0 };
            pose.anim_blend += (moving - pose.anim_blend) * t;
        }
    }

    //模型和名牌使用同一份平滑姿态与玩家身份。
    pub(crate) fn ghosts<'a>(&'a self, world: &'a GameWorld) -> impl Iterator<Item = (&'a ConnectedPlayer, &'a Pose)> {
        world.players.iter().filter(|p| p.online).filter_map(|player| {
            self.ghosts[player.player_id as usize].as_ref().map(|pose| (player, pose))
        })
    }
}

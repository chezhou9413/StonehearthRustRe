use glam::Vec3;
use sh_sim::{AnimState, ConnectedPlayer, GameWorld};

use super::{Pose, RenderMotion, rider_root, riding::Ride};
use sh_sim::walk::{WalkPose, mount::MountPose};

//步行和骑乘共用同一个人物与名牌，只有远端上鞍时需要缓存飞行采样。
pub(super) struct Ghost {
    pose: Pose,
    ride: Option<Ride>,
}

impl Ghost {
    //停在初始足点，移动后按实际步幅混入行走动作。
    fn walking(walk: &WalkPose) -> Self {
        let mut pose = Pose::moving(walk.feet, walk.yaw, 0.0, true);
        pose.prev_anim_state = AnimState::Idle;
        pose.anim_blend = 0.0;
        Self { pose, ride: None }
    }
}

impl RenderMotion {
    //联机幽灵按真实时间追随足点。离开漫步就清除，重新落在远处时不穿过沿途房间。
    pub(crate) fn update_ghosts(&mut self, world: &GameWorld, dt: f32) {
        let t = 1.0 - (-14.0 * dt).exp();
        self.ghosts.resize_with(world.towns.len(), || None);
        for (id, slot) in self.ghosts.iter_mut().enumerate() {
            let Some(walk) = world.walkers.get(&(id as u8)).filter(|_| id != world.viewer as usize) else {
                *slot = None;
                continue;
            };
            let ghost = slot.get_or_insert_with(|| Ghost::walking(walk));
            if let Some(m) = walk.mount.filter(|m| m.ridden) {
                let spec = world.mount_spec().unwrap();
                let ride = ghost.ride.get_or_insert_with(|| Ride::new(m));
                ride.advance(m, spec.dive, dt);
                let m = ride.pose;
                let seat = rider_root(m, spec).w_axis.truncate();
                ghost.pose = Pose::moving(seat.to_array(), super::mounted_yaw(m.yaw), m.ride_time, false);
                ghost.pose.anim_state = AnimState::SitChair;
                continue;
            }
            let feet = Vec3::from_array(walk.feet);
            if ghost.ride.is_some() || ghost.pose.pos.distance_squared(feet) >= 16.0 {
                *ghost = Ghost::walking(walk);
                continue;
            }
            let pose = &mut ghost.pose;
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

    //本人使用实时控制姿态，旁观端的模型、鞍座和水花读取同一份插值结果。
    pub(crate) fn walker_mount(&self, world: &GameWorld, player: u8) -> Option<MountPose> {
        let m = world.walkers.get(&player)?.mount?;
        if player == world.viewer || !m.ridden { return Some(m); }
        Some(self.ghosts.get(player as usize)?.as_ref()?.ride.as_ref()?.pose)
    }

    //模型和名牌使用同一份平滑姿态与玩家身份。
    pub(crate) fn ghosts<'a>(&'a self, world: &'a GameWorld) -> impl Iterator<Item = (&'a ConnectedPlayer, &'a Pose)> {
        world.players.iter().filter(|p| p.online).filter_map(|player| {
            self.ghosts.get(player.player_id as usize)?.as_ref().map(|ghost| (player, &ghost.pose))
        })
    }
}

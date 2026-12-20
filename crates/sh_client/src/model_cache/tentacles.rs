use sh_assets::i18n as lang;
use std::collections::HashMap;
use glam::{Mat4, Vec3};
use sh_assets::{AssetDatabase, rig::RigAnimation, vanilla::tentacles::TentacleRules};
use sh_sim::{GameWorld, MonsterKind, campaigns_titan::Tentacle};

use super::ModelCache;
use crate::creature_models::RiggedCreature;

//两种触手共用七段骨骼动画，按已解析的资源路径复用。
pub(super) fn clips(assets: &AssetDatabase) -> Result<HashMap<String, RigAnimation>, String> {
    let rules = &assets.vanilla.tentacles;
    let mut clips = HashMap::new();
    for action in [&rules.spawn, &rules.close, &rules.holding, &rules.charging, &rules.smash, &rules.idle, &rules.death] {
        let path = &action.clip.path;
        let clip = assets.load_animation("tentacle", path).map_err(|e| lang::trf("client.model_cache.touch_action_loading_failed", &[format_args!("{path}"), format_args!("{e}")]))?;
        clips.insert(path.clone(), clip);
    }
    Ok(clips)
}

//模型、被抓居民和粒子统一采样同一帧。
pub(crate) struct Frame<'a> {
    pub rig: &'a RiggedCreature,
    clip: &'a RigAnimation,
    transform: Mat4,
    pub elapsed: f32,
    speed: f32,
    pub looping: bool,
}

impl Frame<'_> {
    //计算指定挂点的世界变换。
    pub fn bone(&self, name: &str) -> Mat4 {
        self.rig.sample_clip(self.transform, name, self.clip, self.elapsed * self.speed, self.looping)
    }
}

impl ModelCache {
    //先应用实体原点，再按骨骼体素比例缩放。
    pub(crate) fn tentacle_frame(&self, t: &Tentacle, rules: &TentacleRules, time: f32) -> Option<Frame<'_>> {
        let rig = self.rigged_creature(t.kind().qb_path())?;
        let body = if t.kind() == MonsterKind::SnaringTentacle { &rules.trap } else { &rules.siege };
        let (action, elapsed, looping) = t.motion(time, rules);
        let transform = Mat4::from_translation(t.pos) * Mat4::from_rotation_y(t.yaw)
            * Mat4::from_translation(body.origin) * Mat4::from_scale(Vec3::splat(body.scale));
        Some(Frame { rig, clip: &self.tentacle_clips[&action.clip.path], transform, elapsed, speed: action.speed, looping })
    }

    //居民只继承抓取点的位置和旋转，保留自己种族的模型大小。
    pub(crate) fn captive_transform(&self, world: &GameWorld, id: u32, time: f32) -> Option<(Mat4, f32)> {
        let t = world.campaigns.titan.tentacles.iter().find(|t| t.captive() == Some(id))?;
        let rules = &world.resources.vanilla.as_ref()?.tentacles;
        let (_, age) = t.held(time, rules)?;
        let carry = self.tentacle_frame(t, rules, time)?.bone("carry");
        let (_, rotation, pos) = carry.to_scale_rotation_translation();
        Some((Mat4::from_rotation_translation(rotation, pos), age))
    }
}

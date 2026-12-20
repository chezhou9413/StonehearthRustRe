use sh_assets::i18n as lang;
use std::collections::HashMap;

use glam::{Mat4, Vec3};
use sh_assets::{AssetDatabase, rig::RigAnimation};
use sh_sim::{GameWorld, MonsterKind};

use crate::creature_models::RiggedCreature;
use crate::vfx::ParticleSystem;

//保留最后的实体变换，直到死亡动画结束才撤下模型。
#[derive(Default)]
struct State {
    observed: bool,
    hp: Option<f32>,
    transform: Mat4,
    action: Option<(&'static str, f32)>,
    firing: bool,
    casting: bool,
    wave: bool,
    cue: Option<(&'static str, Vec3)>,
}

pub(super) struct TitanScene {
    clips: HashMap<&'static str, RigAnimation>,
    state: State,
}

impl TitanScene {
    //从已经挂载的游戏包加载泰坦专用动作。
    pub fn load(assets: &AssetDatabase) -> Result<Self, String> {
        let mut clips = HashMap::new();
        for name in ["spawn", "emote_laugh", "on_hit", "on_hit_large", "on_hit_blast", "death", "cast"] {
            let path = format!("stonehearth/data/rigs/entities/titan/corrupt_squid/animations/{name}.json");
            let clip = assets.load_animation(name, &path).map_err(|e| lang::trf("client.renderer.titan_animation_reading_failed", &[format_args!("{path}"), format_args!("{e}")]))?;
            clips.insert(name, clip);
        }
        Ok(Self { clips, state: State::default() })
    }

    //切换世界时不沿用旧世界的生命值和镜头内残影。
    pub fn reset(&mut self) {
        self.state = State::default();
    }

    //按五百点生命值折算五十点重击阈值。巨弩命中优先使用专属动作。
    pub fn update(&mut self, world: &GameWorld, time: f32, rig: Option<&RiggedCreature>, particles: &mut ParticleSystem) {
        let state = &mut self.state;
        let titan = world.hostiles.iter().find(|m| m.kind == MonsterKind::TitanGary);
        let mut next = None;
        if let Some((name, start)) = state.action
            && time - start >= self.clips[name].duration_sec() {
            state.action = None;
            if name == "spawn" { next = Some("emote_laugh"); }
        }
        let firing = world.campaigns.titan.owner.is_some_and(|owner| world.town(owner).story.titan.firing > 0.0);
        let wave = world.campaigns.titan.wave.is_some();
        if let Some(m) = titan {
            state.transform = Mat4::from_translation(Vec3::from(m.pos))
                * Mat4::from_rotation_y(m.yaw)
                * Mat4::from_scale(Vec3::splat(m.kind.render_scale()));
            let casting = m.attack_anim_timer > 0.0;
            match state.hp {
                None if state.observed => next = Some("spawn"),
                Some(_) if wave && !state.wave => next = Some("emote_laugh"),
                Some(hp) if hp > m.hp && state.firing && !firing => next = Some("on_hit_blast"),
                Some(hp) if hp - m.hp >= m.max_hp * 0.1 => next = Some("on_hit_large"),
                Some(hp) if hp > m.hp && (state.action.is_none() || m.hp == 0.0) => next = Some("on_hit"),
                _ if casting && !state.casting && state.action.is_none() && next.is_none() => next = Some("cast"),
                _ => {}
            }
            state.casting = casting;
        } else if state.hp.is_some() {
            next = Some("death");
            state.casting = false;
        }
        state.observed = true;
        state.hp = titan.map(|m| m.hp);
        state.firing = firing;
        state.wave = wave;
        if let Some(name) = next {
            state.action = Some((name, time));
            if name != "death" {
                state.cue = Some((name, state.transform.transform_point3(Vec3::ZERO)));
            }
            if let Some(rig) = rig {
                particles.titan_effect(name, state.transform, rig, &self.clips[name]);
            }
        }
    }

    //音频线程只消费一次动作切换通知。
    pub fn take_cue(&mut self) -> Option<(&'static str, Vec3)> {
        self.state.cue.take()
    }

    //返回特殊演出当前帧，普通战斗和呼吸动作仍走怪物的常规采样。
    pub fn frame(&self, time: f32) -> Option<(&RigAnimation, Mat4, f32, bool)> {
        let (name, start) = self.state.action?;
        Some((&self.clips[name], self.state.transform, time - start, name == "death"))
    }
}

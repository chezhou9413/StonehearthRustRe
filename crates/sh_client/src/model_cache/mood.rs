use sh_assets::i18n as lang;
use std::{collections::HashMap, sync::Arc};

use sh_assets::{AssetDatabase, rig::RigAnimation};
use sh_sim::AnimState;

use super::CitizenRigKind;
use crate::motion::Pose;

//动作表随种族、心情和当前姿态选择。战斗奔跑可与普通跑步共用剪辑。
#[derive(Default)]
pub(super) struct Variants {
    moods: [[Option<Arc<RigAnimation>>; 5]; 2],
    swim: Option<RigAnimation>,
    postures: HashMap<(usize, AnimState), (RigAnimation, bool)>,
}

impl Variants {
    //启动时按骨架的效果表解析动画文件，渲染时直接按状态取轨道。
    pub(super) fn load(assets: &AssetDatabase) -> Result<[Self; CitizenRigKind::COUNT], String> {
        let mut banks = std::array::from_fn(|_| Self::default());
        let read = |uri: &str| assets.registry.load_merged_json(&assets.vfs, uri).map_err(|e| e.to_string());
        for (kind, rig, folder) in [
            (CitizenRigKind::HumanMale, "humans", "animations/male"),
            (CitizenRigKind::HumanFemale, "humans", "animations/female"),
            (CitizenRigKind::Rabbit, "rabbit_biped", "animations"),
        ] {
            let base = format!("stonehearth/data/rigs/entities/{rig}");
            let table = read(&format!("{base}/moods.json"))?;
            let bank = &mut banks[kind as usize];
            bank.load_postures(assets, rig, folder)?;
            let mut clips = HashMap::new();
            for (index, mood) in ["stonehearth:happy", "stonehearth:sad"].into_iter().enumerate() {
                let actions = ["idle_breathe", "run", "patrol_walk", "carry_walk", "combat_run"];
                for (slot, key) in actions.into_iter().enumerate() {
                    let Some(effect) = table[mood][key].as_str() else { continue; };
                    let path = format!("{base}/effects/{effect}.json");
                    let def = read(&path)?;
                    let file = def["tracks"]["animation"]["animation"].as_str()
                        .ok_or_else(|| lang::trf("client.model_cache.intense_action_animation_specified", &[format_args!("{path}")]))?;
                    if file == "run.json" && matches!(key, "run" | "combat_run") { continue; }
                    let clip = match clips.entry(file.to_owned()) {
                        std::collections::hash_map::Entry::Occupied(slot) => Arc::clone(slot.get()),
                        std::collections::hash_map::Entry::Vacant(slot) => {
                            let animation = assets.load_animation(file, &format!("{base}/{folder}/{file}"))
                                .map_err(|e| lang::trf("client.model_cache.cannot_load_mood_action", &[format_args!("{path}"), format_args!("{e}")]))?;
                            Arc::clone(slot.insert(Arc::new(animation)))
                        }
                    };
                    bank.moods[index][slot] = Some(clip);
                }
            }
            bank.swim = Some(assets.load_animation("idle_swim", &format!("{base}/{folder}/idle_swim.json"))
                .map_err(|e| lang::trf("client.model_cache.i_t_load_water_manoeuvre", &[format_args!("{e}")]))?);
        }
        Ok(banks)
    }

    //变身仅覆盖姿态表明确指定的动作。每种骨架在加载时就确定剪辑、速率与循环方式。
    fn load_postures(&mut self, assets: &AssetDatabase, rig: &str, folder: &str) -> Result<(), String> {
        let Some(rules) = &assets.resources.sleep_rules().health.special else { return Ok(()) };
        let read = |uri: &str| assets.registry.load_merged_json(&assets.vfs, uri).map_err(|e| e.to_string());
        let base = format!("stonehearth/data/rigs/entities/{rig}");
        for (id, def) in rules.conditions.iter().enumerate().filter(|(_, d)| d.appearance.is_some()) {
            let source = read(&def.uri)?;
            let Some(posture) = source["set_posture"].as_str() else { continue };
            let (namespace, _) = def.uri.split_once(':').ok_or_else(|| lang::trf("client.model_cache.posture_source_lacks_naming_space", &[format_args!("{}", def.uri)]))?;
            let path = format!("{namespace}/data/rigs/entities/{rig}");
            let mapping = format!("{path}/postures.json");
            if !assets.vfs.contains_file(&mapping) { continue; }
            let table = read(&mapping)?;
            for (state, key) in [
                (AnimState::Idle, "idle_breathe"), (AnimState::Run, "run"),
                (AnimState::LookAround, "idle_look_around"), (AnimState::IdleSway, "idle_sway"),
                (AnimState::MeleeSwing, "combat_1h_forehand"), (AnimState::MeleeBackhand, "combat_1h_backhand"),
                (AnimState::MeleeSpin, "combat_1h_forehand_spin"), (AnimState::MeleeTwoHanded, "combat_2h_attack"),
            ] {
                let Some(effect) = table[posture][key].as_str() else { continue };
                let local = format!("{path}/effects/{effect}.json");
                let uri = if assets.vfs.contains_file(&local) { local } else { format!("{base}/effects/{effect}.json") };
                let doc = read(&uri)?;
                let track = &doc["tracks"]["animation"];
                let file = track["animation"].as_str().ok_or_else(|| lang::trf("client.model_cache.posture_actions_animation_specified", &[format_args!("{uri}")]))?;
                let mut clip = assets.load_animation(file, &format!("{base}/{folder}/{file}")).map_err(|e| e.to_string())?;
                clip.fps *= track["speed"].as_f64().unwrap_or(1.0) as f32;
                self.postures.insert((id, state), (clip, track["loop"] == true));
            }
        }
        Ok(())
    }

    //水中动作优先，陆地变身姿态优先于心情动作。
    pub(super) fn posture(&self, pose: &Pose, state: AnimState) -> Option<(&RigAnimation, bool, bool)> {
        if pose.swimming { return None; }
        let (clip, looping) = self.postures.get(&(pose.posture?, state))?;
        Some((clip, *looping, true))
    }

    //水中待机优先于心情姿势，工具和装备也使用这条轨道。
    #[inline]
    pub(super) fn clip(&self, pose: &Pose, state: AnimState) -> Option<&RigAnimation> {
        if pose.swimming && matches!(state, AnimState::Idle | AnimState::CarryIdle) { return self.swim.as_ref(); }
        let index = pose.mood?;
        let action = match state {
            AnimState::Idle => 0,
            AnimState::Run if pose.fighting => 4,
            AnimState::Run => 1,
            AnimState::PatrolWalk => 2,
            AnimState::CarryWalk => 3,
            _ => return None,
        };
        self.moods[index as usize][action].as_deref()
    }
}

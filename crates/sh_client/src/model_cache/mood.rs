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
            let mut clips = HashMap::new();
            for (index, mood) in ["stonehearth:happy", "stonehearth:sad"].into_iter().enumerate() {
                let actions = ["idle_breathe", "run", "patrol_walk", "carry_walk", "combat_run"];
                for (slot, key) in actions.into_iter().enumerate() {
                    let Some(effect) = table[mood][key].as_str() else { continue; };
                    let path = format!("{base}/effects/{effect}.json");
                    let def = read(&path)?;
                    let file = def["tracks"]["animation"]["animation"].as_str()
                        .ok_or_else(|| format!("心情动作 {path} 未指定动画"))?;
                    if file == "run.json" && matches!(key, "run" | "combat_run") { continue; }
                    let clip = match clips.entry(file.to_owned()) {
                        std::collections::hash_map::Entry::Occupied(slot) => Arc::clone(slot.get()),
                        std::collections::hash_map::Entry::Vacant(slot) => {
                            let animation = assets.load_animation(file, &format!("{base}/{folder}/{file}"))
                                .map_err(|e| format!("无法加载心情动作 {path}，{e}"))?;
                            Arc::clone(slot.insert(Arc::new(animation)))
                        }
                    };
                    bank.moods[index][slot] = Some(clip);
                }
            }
            bank.swim = Some(assets.load_animation("idle_swim", &format!("{base}/{folder}/idle_swim.json"))
                .map_err(|e| format!("无法加载水中待机动作，{e}"))?);
        }
        Ok(banks)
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

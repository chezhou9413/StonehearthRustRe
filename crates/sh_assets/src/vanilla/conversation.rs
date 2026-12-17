use std::collections::HashMap;

use serde::{Deserialize, de::IgnoredAny};

use crate::error::{AssetError, Result};
use crate::vfs::ModVfs;

const BASE: &str = "stonehearth/data/rigs/entities";

//交谈动作与骨骼绑定，兔人和哥布林使用各自的效果表。
#[derive(Debug, Clone)]
pub struct ConversationCatalog {
    pub human: ConversationRig,
    pub rabbit: ConversationRig,
    pub goblin: ConversationRig,
}

//同一效果可同时出现在开场、接话、回应和结束动作中。
#[derive(Debug, Clone)]
pub struct ConversationRig {
    groups: HashMap<String, Vec<String>>,
    actions: HashMap<String, Speech>,
}

//实际动作文件、完整时长和允许对方提前接话的时刻。
#[derive(Debug, Clone)]
pub struct Speech {
    pub file: String,
    pub duration: [f32; 2],
    pub response: Option<f32>,
}

//原版对话表的分组以动作名数组为叶节点，空字符串代表无声回应。
#[derive(Deserialize)]
#[serde(untagged)]
enum Group {
    Branch(HashMap<String, Group>),
    Actions(Vec<String>),
}

//仅解析与交谈计时相关的轨道。
#[derive(Deserialize)]
struct Effect {
    tracks: Tracks,
}

#[derive(Deserialize)]
struct Tracks {
    animation: Animation,
}

#[derive(Deserialize)]
struct Animation {
    animation: String,
    response_frame: Option<f32>,
}

//模拟端只需要帧数，不保留各骨骼的姿态数据。
#[derive(Deserialize)]
struct Frames {
    frames: Vec<IgnoredAny>,
}

//从已挂载的原版包读取动画数据，错误中保留具体路径。
fn read<T: serde::de::DeserializeOwned>(vfs: &ModVfs, uri: String) -> Result<T> {
    serde_json::from_str(&vfs.read_string(&uri)?).map_err(|source| AssetError::Json { uri, source })
}

impl ConversationCatalog {
    //加载可参加居民对话的三套骨骼配置。
    pub(super) fn load(vfs: &ModVfs) -> Result<Self> {
        Ok(Self {
            human: ConversationRig::load(vfs, "humans")?,
            rabbit: ConversationRig::load(vfs, "rabbit_biped")?,
            goblin: ConversationRig::load(vfs, "monster/goblins/goblin")?,
        })
    }
}

impl ConversationRig {
    //同名动作只读取一次，按实际播放帧数计算首帧到末帧的间隔。
    fn load(vfs: &ModVfs, rig: &str) -> Result<Self> {
        let root = format!("{BASE}/{rig}");
        let tree: Group = read(vfs, format!("{root}/conversation_effects.json"))?;
        let mut groups = HashMap::new();
        tree.collect(String::new(), &mut groups);
        //哥布林的笑声效果指向鼓掌，原版没有为该骨架提供观看宠物的动作。
        groups.insert("jokester".to_owned(), vec!["emote_laugh".to_owned()]);
        if rig != "monster/goblins/goblin" {
            groups.insert("watch_animal".to_owned(), vec!["emote_watch_pet".to_owned()]);
            let uri = "stonehearth/data/traits/callous/callous_trait.json".to_owned();
            let doc: serde_json::Value = read(vfs, uri.clone())?;
            let names = doc["data"]["animal_conversation"]["receives"]["animation_override"].clone();
            let overrides = serde_json::from_value(names).map_err(|source| AssetError::Json { uri, source })?;
            groups.insert("callous".to_owned(), overrides);
        }
        let mut actions = HashMap::new();
        for name in groups.values().flatten() {
            if name.is_empty() || actions.contains_key(name) { continue; }
            let fx: Effect = read(vfs, format!("{root}/effects/{name}.json"))?;
            let track = fx.tracks.animation;
            let duration = |folder: &str| -> Result<f32> {
                let clip: Frames = read(vfs, format!("{root}/animations/{folder}{}", track.animation))?;
                Ok(clip.frames.len().saturating_sub(1) as f32 / 30.0)
            };
            let duration = if rig == "humans" {
                [duration("male/")?, duration("female/")?]
            } else {
                [duration("")?; 2]
            };
            actions.insert(name.clone(), Speech {
                file: track.animation, duration, response: track.response_frame.map(|frame| frame / 30.0),
            });
        }
        Ok(Self { groups, actions })
    }

    //按组内原有顺序和权重抽取动作，保留原版的空回应。
    pub fn pick(&self, group: &str, roll: u32) -> Option<&Speech> {
        let choices = &self.groups[group];
        let name = &choices[roll as usize % choices.len()];
        if name.is_empty() { return None; }
        Some(&self.actions[name])
    }
}

impl Group {
    //保留各层分类，先选态度或语气，再从该组均匀取动作。
    fn collect(self, key: String, groups: &mut HashMap<String, Vec<String>>) {
        match self {
            Self::Branch(children) => {
                for (name, group) in children {
                    let path = if key.is_empty() { name } else { format!("{key}/{name}") };
                    group.collect(path, groups);
                }
            }
            Self::Actions(names) => { groups.insert(key, names); }
        }
    }
}

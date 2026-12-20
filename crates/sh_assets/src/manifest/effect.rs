use crate::i18n as lang;
use serde::{Deserialize, Deserializer, de::{MapAccess, Visitor}};
use serde_json::{Map, Value};

//机关在 tracks 内连续声明多个 sound，先保留各段再交给常规引用展开和补丁合并。
#[derive(Deserialize)]
struct Effect {
    #[serde(default, deserialize_with = "read_tracks")]
    tracks: Option<Value>,
    #[serde(flatten)]
    fields: Map<String, Value>,
}

//同名音轨的最后一段沿用原键，保证补丁仍能定位它。
fn read_tracks<'de, D: Deserializer<'de>>(data: D) -> Result<Option<Value>, D::Error> {
    struct Tracks;
    impl<'de> Visitor<'de> for Tracks {
        type Value = Option<Value>;

        //报告效果轨道类型错误。
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str(lang::tr("assets.manifest.effect_object_orbital_name"))
        }

        //仅保留重复的声音轨道，其余键仍按 JSON 读取规则覆盖。
        fn visit_map<M: MapAccess<'de>>(self, mut input: M) -> Result<Self::Value, M::Error> {
            let mut tracks = Map::new();
            let mut sounds = Vec::new();
            while let Some((key, track)) = input.next_entry::<String, Value>()? {
                if key == "sound" && track["type"] == "sound_effect"
                    && let Some(previous) = tracks.remove(&key)
                    && previous["type"] == "sound_effect" {
                    sounds.push(previous);
                }
                tracks.insert(key, track);
            }
            let mut index = 0;
            for sound in sounds {
                while tracks.contains_key(&format!("sound#{index}")) { index += 1; }
                tracks.insert(format!("sound#{index}"), sound);
                index += 1;
            }
            Ok(Some(Value::Object(tracks)))
        }
    }
    data.deserialize_map(Tracks)
}

//恢复完整效果文档，音效、动作和粒子仍共用同一份定义。
pub(super) fn parse(raw: &str) -> serde_json::Result<Value> {
    let Effect { mut fields, tracks } = serde_json::from_str(raw)?;
    if let Some(tracks) = tracks { fields.insert("tracks".to_owned(), tracks); }
    Ok(Value::Object(fields))
}

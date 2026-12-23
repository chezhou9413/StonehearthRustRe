use super::{BTreeMap, GmArcDef, Group, Result, Role, Serialize, duration, hours, invalid, range, scene};

//窃贼派往堆场，其余小队在主城周围反复选点。
#[derive(Clone, Debug, Serialize)]
pub struct Raid {
    pub weight: u32,
    pub groups: Vec<Group>,
    pub pillage: Option<[i32; 2]>,
    #[serde(skip)]
    pub sighting: String,
}

//只在驻营首领仍在时继续生成队伍，已出发成员有各自的清理时限。
#[derive(Clone, Debug, Serialize)]
pub struct Raids {
    pub delay: [f32; 2],
    pub game_mode_tuning: bool,
    pub limit: u8,
    pub cleanup: f32,
    pub departure: [u32; 2],
    pub choices: Vec<Raid>,
}

impl Raids {
    //基础编队里有零人的空组，只有实际启用的组需要选取调校。
    pub(super) fn load(arc: &GmArcDef, key: &str, units: &BTreeMap<String, Role>) -> Result<Self> {
        let generator = &scene(arc, &format!("generate_{key}_tier_raids"))?["generator_info"];
        let edge = generator["spawn_edge"].as_str().ok_or_else(|| invalid(key))?;
        let choices = scene(arc, edge)?["out_edge"]["out_edges"].as_array().filter(|a| !a.is_empty())
            .ok_or_else(|| invalid(edge))?.iter().map(|choice| {
                let name = choice["out_edge"].as_str().ok_or_else(|| invalid(edge))?;
                let missions = scene(arc, name)?["city_raid_info"]["missions"].as_object()
                    .filter(|m| m.len() == 1).ok_or_else(|| invalid(name))?;
                let mission = missions.values().next().unwrap();
                let pillage = match mission["role"].as_str() {
                    Some("pillage") => Some(range(&mission["pillage_radius"], name)?),
                    Some("raid_stockpiles") => None,
                    _ => return Err(invalid(name)),
                };
                let mut groups = Vec::new();
                for member in mission["members"].as_object().ok_or_else(|| invalid(name))?.values() {
                    if member["from_population"]["max"] == 0 { continue; }
                    groups.push(Group::load(member, units, false)?);
                }
                if groups.is_empty() { return Err(invalid(name)); }
                Ok(Raid {
                    groups, pillage,
                    weight: choice["weight"].as_u64().and_then(|v| v.try_into().ok()).filter(|v| *v > 0)
                        .ok_or_else(|| invalid(name))?,
                    sighting: mission["sighted_bulletin"]["title"].as_str().ok_or_else(|| invalid(name))?.into(),
                })
            }).collect::<Result<Vec<_>>>()?;
        let wait = &scene(arc, &format!("wait_to_destroy_{key}_raids"))?["wait_info"]["duration"];
        let destroy = &scene(arc, &format!("destroy_{key}_raids"))?["destroy_entity_info"];
        Ok(Self {
            delay: duration(&generator["delay"], 1.0)?,
            game_mode_tuning: generator["game_mode_tuning"] == true,
            limit: generator["max_spawns"].as_u64().and_then(|v| v.try_into().ok()).filter(|v| *v > 0)
                .ok_or_else(|| invalid(key))?,
            cleanup: hours(wait, key)?, departure: range(&destroy["random_delay"], key)?, choices,
        })
    }
}

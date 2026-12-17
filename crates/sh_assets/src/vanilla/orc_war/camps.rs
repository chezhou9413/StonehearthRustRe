use super::{BTreeMap, Deserialize, Result, Serialize, TableReader, Value, duration, invalid, range};
use crate::vanilla::goblin_tribute::{CampStockpile, Piece};

//同一种骨骼可以对应不同调校和掉落，保留每名队员在战役里的身份。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Ord, PartialOrd, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Archer, Scout, Elite, Master, General, KoboldThief, KoboldWolf,
    Worker, Footman, Thief, Knight, Cleric, Warchief, Tank, Breaker,
    Guard, GoblinWorker, Wolf,
}

//调校数据在读包时编译，避免战斗时读取装备或掉落文件。
#[derive(Clone, Debug, Serialize)]
pub struct Fighter {
    pub template: String,
    pub outfit: Option<String>,
}

impl Fighter {
    //战役只保存模板和装束，战斗属性和帽子掉落共用怪物表。
    pub(super) fn load(reader: &TableReader<'_>, uri: &str) -> Result<Self> {
        let doc = reader.registry.load_merged_json(reader.vfs, uri)?;
        if doc["attributes"].get("max_health").is_none() { return Err(invalid(uri)); }
        let gear = &doc["equipment"];
        let outfit = gear["outfit"].as_str().or_else(|| gear["armor"][0].as_str()).map(|key| {
            let clothing = reader.registry.load_merged_json(reader.vfs, key)?;
            crate::vanilla::items::extract_qb_path(reader.vfs, reader.registry, &clothing, key)
                .ok_or_else(|| invalid(key))
        }).transpose()?;
        Ok(Self {
            template: crate::vanilla::monsters_gm::template_key(reader.registry, reader.vfs, uri)?,
            outfit,
        })
    }
}

//驻军和派出的袭扰队使用相同的分组布局。
#[derive(Clone, Debug, Serialize)]
pub struct Group {
    pub role: Role,
    pub offset: [i32; 2],
    pub radius: i32,
    pub counts: [u32; 2],
}

//营地布局允许负坐标，范围单独校验。
fn integer(v: &Value, key: &str) -> Result<i32> {
    v.as_i64().and_then(|n| n.try_into().ok()).ok_or_else(|| invalid(key))
}

impl Group {
    //原版首领位置有的使用平面坐标，有的使用世界坐标。
    pub(super) fn load(member: &Value, units: &BTreeMap<String, Role>, boss: bool) -> Result<Self> {
        let uri = member["tuning"].as_str().ok_or_else(|| invalid("orc_war.tuning"))?;
        let role = *units.get(uri).ok_or_else(|| invalid(uri))?;
        let source = &member["from_population"];
        let location = &source["location"];
        let offset = [integer(&location["x"], uri)?, integer(location.get("z").unwrap_or_else(|| &location["y"]), uri)?];
        let radius = if boss { 0 } else { integer(&source["range"], uri)? };
        let counts = if boss { [1, 1] } else { range(source, uri)? };
        if radius < 0 || counts[1] == 0 { return Err(invalid(uri)); }
        Ok(Self { role, offset, radius, counts })
    }
}

//首领排在队首，营地的控制权和任务只绑定这个实体。
#[derive(Clone, Debug, Serialize)]
pub struct Camp {
    pub name: String,
    pub distance: [u32; 2],
    pub radius: u32,
    pub retry: [f32; 2],
    pub leash: f32,
    pub neutral: bool,
    pub groups: Vec<Group>,
    pub props: Vec<Piece>,
    pub stores: Vec<CampStockpile>,
}

impl Camp {
    //帽子和木料使用部件中的真实物品，营帐、图腾、路障和火塘使用可破坏模型。
    pub(super) fn load(reader: &TableReader<'_>, info: &Value, name: &str, units: &BTreeMap<String, Role>) -> Result<Self> {
        let boss = &info["boss"];
        let mut groups = vec![Group::load(boss, units, true)?];
        for member in info["citizens"].as_object().ok_or_else(|| invalid(name))?.values() {
            groups.push(Group::load(member, units, false)?);
        }
        let layout = &info["pieces"];
        let mut props = Vec::new();
        let mut stores = vec![CampStockpile::read(reader, layout, "wood_stockpile")?];
        for key in ["campfire", "huts", "wood_stockpile"] {
            let part = &layout[key];
            let file = part["info"].as_str().ok_or_else(|| invalid(key))?;
            let doc = reader.registry.load_merged_json(reader.vfs, file)?;
            for entity in doc["entities"].as_object().ok_or_else(|| invalid(file))?.values() {
                if entity["lootable"] == true {
                    let uri = entity["uri"].as_str().ok_or_else(|| invalid(file))?;
                    let item = reader.resources.find(uri).ok_or_else(|| invalid(uri))?;
                    let p = &part["position"];
                    let q = &entity["location"];
                    let offset = [integer(&p["x"], file)? + integer(&q["x"], file)?, integer(&p["y"], file)? + integer(&q["z"], file)?];
                    stores.push(CampStockpile { offset, size: [1, 1], initial: Some(item), filled: [1, 1] });
                } else {
                    props.push(Piece::read(reader, part, entity)?);
                }
            }
        }
        Ok(Self {
            name: name.into(), distance: range(&info["spawn_range"], name)?,
            radius: info["radius"].as_u64().and_then(|n| n.try_into().ok()).ok_or_else(|| invalid(name))?,
            retry: duration(&info["searcher_delay"], 1.0)?,
            leash: boss["combat_leash_range"].as_f64().filter(|n| *n > 0.0).ok_or_else(|| invalid(name))? as f32,
            neutral: info["neutral_to_everyone"] == true, groups, props, stores,
        })
    }
}

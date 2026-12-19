use glam::{IVec3, Vec3};
use serde::Serialize;
use serde_json::Value;

use super::{CampStockpile, LootTable, Mission, Result, TableReader, invalid, range};
use crate::rig::RigAnimation;
use crate::vanilla::items::extract_qb_path;

//营地部件保存合并后的模型、朝向和可破坏实体的耐久。
#[derive(Clone, Debug, Serialize)]
pub struct Piece {
    pub model: String,
    pub offset: [i32; 2],
    pub yaw: f32,
    pub scale: f32,
    pub health: f32,
    pub bounds: Vec<(IVec3, IVec3)>,
}

//前锋驻地与出笼任务在读包时一起校验，三座营地共用一份布局。
#[derive(Clone, Debug, Serialize)]
pub struct Outpost {
    pub radius: u32,
    pub distance: [u32; 2],
    pub workers: [u32; 2],
    pub worker_template: String,
    pub worker_range: i32,
    pub worker_offset: [i32; 2],
    pub leash: f32,
    pub trainer_offset: [i32; 2],
    pub trainer_template: String,
    pub wolves: [u32; 2],
    pub tame_template: String,
    pub raid_templates: Vec<String>,
    pub wolf_range: i32,
    pub wolf_offset: [i32; 3],
    pub cage: Piece,
    pub tent: Piece,
    pub fire: Piece,
    pub firewood: CampStockpile,
    pub store: CampStockpile,
    pub tent_loot: LootTable,
    pub raid: Mission,
    #[serde(skip)]
    pub sleep: RigAnimation,
}

//布局使用平面 x、y 坐标，部件内部的位置使用 x、z。
fn point(v: &Value, second: &str) -> Result<[i32; 2]> {
    let axis = |k: &str| v[k].as_i64().and_then(|n| i32::try_from(n).ok()).ok_or_else(|| invalid(k));
    Ok([axis("x")?, axis(second)?])
}

//把原版的半格坐标绕构件原点旋转，再与地形格心对齐。各块保持独立，保留门洞和墙角。
fn collision(doc: &Value, uri: &str, yaw: f32) -> Result<Vec<(IVec3, IVec3)>> {
    let shape = &doc["components"]["region_collision_shape"];
    if shape.is_null() { return Ok(Vec::new()); }
    let angle = yaw.to_degrees().round() as i32;
    if angle.rem_euclid(90) != 0 { return Err(invalid(uri)); }
    let point = |v: &Value| -> Result<Vec3> {
        let n = |k: &str| v[k].as_f64().map(|n| n as f32).filter(|n| n.is_finite()).ok_or_else(|| invalid(uri));
        Ok(Vec3::new(n("x")?, n("y")?, n("z")?))
    };
    let pivot = &doc["components"]["mob"]["region_origin"];
    let origin = if pivot.is_null() { Vec3::ZERO } else { point(pivot)? };
    let vertex = |v: &Value| -> Result<Vec3> {
        Ok(crate::vanilla::fixtures::rotate(point(v)? - origin, angle) + origin)
    };
    let grid = |p: Vec3| (p + Vec3::new(0.5, 0.0, 0.5)).floor().as_ivec3();
    shape["region"].as_array().ok_or_else(|| invalid(uri))?.iter().map(|b| {
        let a = vertex(&b["min"])?;
        let b = vertex(&b["max"])?;
        let (lo, hi) = (grid(a.min(b)), grid(a.max(b)));
        if !lo.cmplt(hi).all() { return Err(invalid(uri)); }
        Ok((lo, hi))
    }).collect()
}

impl Piece {
    //同一部件中的实体可能共享位置，先读布局，再叠加实体自身的偏移。
    pub(in crate::vanilla) fn read(reader: &TableReader<'_>, layout: &Value, entity: &Value) -> Result<Self> {
        Self::read_part(reader, layout, entity, true)
    }

    //装饰与可破坏构件共用定位和模型规则，装饰只在事件要求时移除。
    pub(in crate::vanilla) fn read_part(reader: &TableReader<'_>, layout: &Value, entity: &Value, damageable: bool) -> Result<Self> {
        let uri = entity["uri"].as_str().ok_or_else(|| invalid("camp_piece.uri"))?;
        let doc = reader.registry.load_merged_json(reader.vfs, uri)?;
        let [x, z] = point(&layout["position"], "y")?;
        let [dx, dz] = point(&entity["location"], "z")?;
        let yaw = ((layout["rotation"].as_f64().unwrap_or(0.0) + entity["rotation"].as_f64().unwrap_or(0.0)) as f32).to_radians();
        Self::from_entity(reader, &doc, uri, [x + dx, z + dz], yaw, damageable)
    }

    //地图遗迹和事件营地使用相同的模型原点、耐久和碰撞盒。
    pub(in crate::vanilla) fn from_entity(reader: &TableReader<'_>, doc: &Value, uri: &str,
        offset: [i32; 2], yaw: f32, damageable: bool) -> Result<Self> {
        let components = &doc["components"];
        let health = if damageable {
            components["stonehearth:attributes"]["max_health"]["value"].as_f64()
                .filter(|v| *v > 0.0).ok_or_else(|| invalid(uri))? as f32
        } else { 1.0 };
        let scale = components["render_info"]["scale"].as_f64().unwrap_or(0.1) as f32;
        let model = extract_qb_path(reader.vfs, reader.registry, doc, uri).ok_or_else(|| invalid(uri))?;
        let bounds = collision(doc, uri, yaw)?;
        Ok(Self { model, offset, yaw, scale, health, bounds })
    }
}

impl Outpost {
    //营地存档、场景和碰撞查询使用相同的构件顺序。
    pub fn pieces(&self) -> [&Piece; 3] {
        [&self.cage, &self.tent, &self.fire]
    }

    //驻军和笼内的狼由营地指定，出击时按任务里的狼笼序号切换模板。
    pub(super) fn load(reader: &TableReader<'_>, gm: &super::MonstersAndGmCatalog, info: &Value, mission: &Value) -> Result<Self> {
        let pieces = &info["pieces"];
        let load = |key: &str| {
            let file = pieces[key]["info"].as_str().ok_or_else(|| invalid(key))?;
            reader.registry.load_merged_json(reader.vfs, file)
        };
        let cage_doc = load("wolf_cage")?;
        let tent_doc = load("goblin_tent_1")?;
        let fire_doc = load("campfire")?;
        let tent = &tent_doc["entities"]["tent"];
        let workers = &info["citizens"]["workers"];
        let work = &workers["from_population"];
        let trainer = &cage_doc["citizens"]["trainer"];
        let template = |unit: &Value, name: &str| -> Result<String> {
            let uri = unit["tuning"].as_str().ok_or_else(|| invalid(name))?;
            let key = crate::vanilla::monsters_gm::template_key(reader.registry, reader.vfs, uri)?;
            if !gm.monsters.contains_key(&key) { return Err(invalid(uri)); }
            Ok(key)
        };
        let tame = &cage_doc["citizens"]["tame_wolf"];
        let wolves = &tame["from_population"];
        let counts = range::<u32>(wolves, "tame_wolf")?;
        let members = mission["members"].as_object().ok_or_else(|| invalid("create_wolf_riders"))?;
        if counts[0] == 0 || counts[1] as usize > members.len() || mission["role"] != "raid_stockpiles" {
            return Err(invalid("create_wolf_riders.members"));
        }
        let mut raid_templates = Vec::new();
        for i in 1..=counts[1] {
            let source = format!("create_scout_camp.citizens.wolf_cage.tame_wolf[{i}]");
            let member = members.values().find(|m| m["from_ctx"] == source).ok_or_else(|| invalid(&source))?;
            raid_templates.push(template(member, &source)?);
        }
        let [wx, wz] = point(&wolves["location"], "z")?;
        let wy = wolves["location"]["y"].as_i64().ok_or_else(|| invalid("tame_wolf.location"))? as i32;
        let reach = |v: &Value| v["range"].as_i64().and_then(|n| i32::try_from(n).ok())
            .filter(|n| *n > 0).ok_or_else(|| invalid("from_population.range"));
        let fire = Piece::read(reader, &pieces["campfire"], &fire_doc["entities"]["campfire"])?;
        let wood = &fire_doc["entities"]["wood"];
        let [dx, dz] = point(&wood["location"], "z")?;
        let log = wood["uri"].as_str().and_then(|s| reader.resources.find(s)).ok_or_else(|| invalid("campfire.wood"))?;
        let root = "stonehearth/data/rigs/entities/critters/wolf";
        let effect = reader.registry.load_merged_json(reader.vfs, &format!("{root}/effects/sleep.json"))?;
        let file = effect["tracks"]["animation"]["animation"].as_str().ok_or_else(|| invalid("wolf.sleep"))?;
        let sleep = crate::rig::load_animation(reader.vfs, reader.registry, "sleep", &format!("{root}/animations/{file}"))?;
        Ok(Self {
            radius: info["radius"].as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0)
                .ok_or_else(|| invalid("create_scout_camp.radius"))?,
            distance: range(&info["spawn_range"], "create_scout_camp.spawn_range")?,
            workers: range(work, "workers")?, worker_range: reach(work)?,
            worker_template: template(workers, "workers.tuning")?,
            worker_offset: point(&work["location"], "z")?,
            leash: workers["combat_leash_range"].as_f64().filter(|n| *n > 0.0)
                .ok_or_else(|| invalid("workers.combat_leash_range"))? as f32,
            trainer_offset: point(&trainer["from_population"]["location"], "z")?,
            trainer_template: template(trainer, "trainer.tuning")?,
            tame_template: template(tame, "tame_wolf.tuning")?, raid_templates,
            wolves: counts, wolf_range: reach(wolves)?, wolf_offset: [wx, wy, wz],
            cage: Piece::read(reader, &pieces["wolf_cage"], &cage_doc["entities"]["wolf_cage"])?,
            tent: Piece::read(reader, &pieces["goblin_tent_1"], tent)?,
            firewood: CampStockpile { offset: [fire.offset[0] + dx, fire.offset[1] + dz], size: [1, 1], filled: [1, 1], initial: Some(log) },
            fire, store: CampStockpile::read(reader, pieces, "stockpile")?,
            tent_loot: reader.read("goblin_tent_1", &tent["loot_drops"])?,
            raid: Mission::read(mission)?, sleep,
        })
    }
}

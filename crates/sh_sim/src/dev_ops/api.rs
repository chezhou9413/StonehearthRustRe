use super::{Applied, DevAction, dev_creature_defaults};
use crate::{GameWorld, JobId};
use glam::IVec3;
use serde::Deserialize;

//宿主只从已选中的动作构造操作，普通召唤和调试工具各用自己的参数。
pub enum Operation {
    Create { kind: String, json: String },
    Edit { actor: u32, field: String, value: String },
    Rule { key: String, value: i64 },
    Summon { uri: String, position: String, actor: u32 },
}

//创建参数的未指定部分保留模板值。掉落为固定追加项。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    uri: String,
    cell: Option<[i32; 3]>,
    count: Option<u32>,
    yaw: Option<u16>,
    quality: Option<u8>,
    stats: Option<Attributes>,
    #[serde(default)]
    drops: Vec<(String, u8, u16)>,
}

//敌人和宠物共用攻防字段，阵营和战斗行为由目录决定。
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Attributes {
    level: Option<u8>,
    hp: Option<f32>,
    power: Option<f32>,
    armor: Option<f32>,
    speed_mult: Option<f32>,
    attack_speed: Option<f32>,
    menace: Option<f32>,
    pierce: Option<f32>,
    courage: Option<f32>,
    reward: Option<f32>,
    raiding: Option<bool>,
}

//只允许通过内容定义和白名单字段改变模拟状态。
impl GameWorld {
    //调试开关来自本机设置，客机和独立服不能自行开启。
    pub fn set_mod_debug(&mut self, enabled: bool) {
        if self.mod_debug && !enabled {
            self.dev_damage_mult = 1.0;
            self.dev_pierce_bonus = 0.0;
            self.dev_damage_numbers = false;
            if self.dev_free_craft { self.execute_dev_action(DevAction::SetFreeCraft(false)); }
        }
        self.mod_debug = enabled;
    }

    //与动作同一笔结算，调用方不能附加其它扣款或奖励。
    pub fn apply_mod_operation(&mut self, owner: u8, action: &str, request: Operation) -> Applied {
        match request {
            Operation::Summon { uri, position, actor } => {
                let mut coords = position.split(',');
                let mut next = || coords.next().and_then(|s| s.parse::<i32>().ok()).ok_or("坐标需为 x,y,z");
                let p = IVec3::new(next()?, next()?, next()?);
                if coords.next().is_some() { return Err("坐标只能有三项".into()); }
                self.summon_mod_unit(owner, action, &uri, actor, p)
            }
            _ if owner != 0 || !self.mod_debug => Err("需要房主启用开发者模式".into()),
            Operation::Create { kind, json } => self.mod_create(&kind, &json),
            Operation::Edit { actor, field, value } => {
                let cmd = self.mod_edit(actor, &field, &value)?;
                self.dev_edit(cmd).map(|message| (actor, 1, message))
            }
            Operation::Rule { key, value } => {
                let cmd = match key.as_str() {
                    "damage_pct" if (0..=10000).contains(&value) => DevAction::SetDamageMult(value as f32 / 100.0),
                    "pierce_pct" if (0..=100).contains(&value) => DevAction::SetPierceBonus(value as f32 / 100.0),
                    "free_craft" if matches!(value, 0 | 1) => DevAction::SetFreeCraft(value != 0),
                    "damage_numbers" if matches!(value, 0 | 1) => {
                        if self.dev_damage_numbers == (value != 0) { return Ok((0, 0, "飘字设置未改变".into())); }
                        DevAction::ToggleDamageNumbers
                    }
                    "finish_mining" if value == 1 => DevAction::FinishAllMining,
                    _ => return Err("未知调试规则或参数超出范围".into()),
                };
                self.dev_edit(cmd).map(|message| (0, 1, message))
            }
        }
    }

    //按目录解析引用，拒绝把未经校验的编号交给内部放置代码。
    fn mod_create(&mut self, kind: &str, json: &str) -> Applied {
        let c: Create = serde_json::from_str(json).map_err(|e| format!("创建参数错误 {e}"))?;
        let count = c.count.unwrap_or(1);
        let limit = match kind {
            "item" | "furniture" => 99, "monster" | "creature" | "fish" | "plant" => 30, _ => 1,
        };
        if !(1..=limit).contains(&count) || !matches!(c.yaw, None | Some(0 | 90 | 180 | 270))
            || !(1..=4).contains(&c.quality.unwrap_or(1)) {
            return Err("数量、角度或品质超出范围".into());
        }
        if !c.drops.is_empty() && kind != "monster" || c.stats.is_some() && !matches!(kind, "monster" | "creature") {
            return Err("该类别不接受单位属性或掉落表".into());
        }
        let uri = c.uri;
        if kind == "citizen" {
            let job = JobId::by_alias(&self.resources, &uri).ok_or("未知职业")?;
            return self.dev_resident(job);
        }
        let p = IVec3::from_array(c.cell.ok_or("缺少落点")?);
        if !self.terrain.in_bounds(p.x, p.y, p.z) { return Err("落点超出地图".into()); }
        let cell = Some(p);
        let yaw = f32::from(c.yaw.unwrap_or(0)).to_radians();
        let stats = c.stats.unwrap_or_default();
        let cmd = match kind {
            "item" | "furniture" => {
                let id = self.resources.find(&uri).ok_or("未知物品")?;
                if kind == "furniture" && self.resources.get(id).meta.furniture.is_none() {
                    return Err("物品没有可安装的家具定义".into());
                }
                DevAction::SpawnCatalogItem(uri, count, cell, c.quality.unwrap_or(1), yaw, kind == "item")
            }
            "plant" => {
                let d = self.catalog_plants().iter().find(|d| d.uri == uri || d.key == uri).ok_or("未知植株")?;
                DevAction::SpawnPlant(d.key.clone(), count, cell, yaw)
            }
            "camp_prop" => DevAction::SpawnCampProp(uri, cell, yaw),
            "landmark" => DevAction::SpawnLandmark(uri, cell, yaw),
            "monster" => {
                let index = self.catalog_monsters().iter().find(|d| d.info.key == uri).ok_or("未知怪物")?.index;
                if c.drops.len() > 32 || c.drops.iter().any(|(id, q, n)|
                    self.resources.find(id).is_none() || !(1..=4).contains(q) || !(1..=99).contains(n)) {
                    return Err("追加掉落含未知物品、无效品质或数量超限".into());
                }
                if c.drops.iter().map(|d| u32::from(d.2)).sum::<u32>() * count > 1024 {
                    return Err("单次创建的追加掉落不能超过 1024 件".into());
                }
                let mut cfg = self.dev_monster_defaults_at(index);
                cfg.count = count;
                cfg.drops = c.drops;
                cfg.hp = amount(stats.hp, cfg.hp, 1.0, 1e6)?;
                cfg.power = amount(stats.power, cfg.power, 0.0, 1e6)?;
                cfg.armor = amount(stats.armor, cfg.armor, 0.0, 1e6)?;
                cfg.menace = amount(stats.menace, cfg.menace, 0.0, 1e6)?;
                cfg.pierce = amount(stats.pierce, cfg.pierce, 0.0, 1.0)?;
                cfg.courage = amount(stats.courage, cfg.courage, 0.0, 1e6)?;
                cfg.reward = amount(stats.reward, cfg.reward, 0.0, 1e6)?;
                cfg.raiding = stats.raiding.unwrap_or(cfg.raiding);
                cfg.speed_mult = amount(stats.speed_mult, 1.0, 0.1, 5.0)?;
                cfg.attack_speed = amount(stats.attack_speed, 1.0, 0.1, 5.0)?;
                return self.dev_spawn(DevAction::SpawnMonster(index, cell, Some(cfg)));
            }
            "creature" | "fish" => {
                let d = self.catalog_creatures().iter().find(|d| (d.key == uri || d.uri == uri)
                    && (kind != "fish" || d.aquatic)).ok_or("未知生物")?;
                let cfg = if d.attack {
                    let mut cfg = dev_creature_defaults(&self.resources, &d.key);
                    cfg.level = stats.level.unwrap_or(1);
                    if cfg.level == 0 { return Err("战宠等级从 1 开始".into()); }
                    cfg.hp = amount(stats.hp, cfg.hp, 1.0, 1e6)?;
                    cfg.power = amount(stats.power, cfg.power, 0.0, 1e6)?;
                    cfg.armor = amount(stats.armor, cfg.armor, 0.0, 1e6)?;
                    cfg.speed_mult = amount(stats.speed_mult, 1.0, 0.1, 5.0)?;
                    cfg.attack_speed = amount(stats.attack_speed, 1.0, 0.1, 5.0)?;
                    Some(cfg)
                } else { None };
                return self.dev_spawn(DevAction::SpawnCreature(d.key.clone(), count, cell, cfg));
            }
            _ => return Err("未知创建类型".into()),
        };
        self.dev_place(cmd)
    }

    //字符串字段匹配到固定枚举参数，不能访问任意 Rust 成员。
    fn mod_edit(&self, id: u32, field: &str, text: &str) -> Result<DevAction, String> {
        if self.citizens.by_id(id).is_none_or(|c| c.owner != 0) { return Err("只能编辑本城居民".into()); }
        if field == "attributes" {
            let [mind, body, spirit]: [u8; 3] = serde_json::from_str(text).map_err(|e| e.to_string())?;
            if mind.min(body).min(spirit) == 0 { return Err("三围必须为正".into()); }
            return Ok(DevAction::SetCitizenAttr(id, mind, body, spirit));
        }
        let v = text.parse::<f32>().map_err(|_| "无效数值")?;
        if !(0.0..=1e6).contains(&v) { return Err("属性超出范围".into()); }
        let mut fields = ["hp", "max_hp", "job_xp", "job_level", "happiness", "morale_target",
            "guts", "food_energy", "sleepiness", "move_speed"].into_iter();
        if let Some(key) = fields.find(|&k| k == field) { return Ok(DevAction::SetCitizenStat(id, key, v)); }
        let key = ["weapon_atk", "weapon_range", "armor_def"].into_iter().find(|&k| k == field).ok_or("未知属性")?;
        Ok(DevAction::SetGearStat(id, key, v))
    }
}

//只限制脚本传来的值，原模板数据由定义加载器负责检查。
fn amount(input: Option<f32>, base: f32, min: f32, max: f32) -> Result<f32, String> {
    match input {
        Some(n) if !(min..=max).contains(&n) => Err(format!("数值 {n} 不在 {min} 到 {max} 之间")),
        Some(n) => Ok(n),
        None => Ok(base),
    }
}

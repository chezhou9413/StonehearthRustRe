use super::*;

//创造物品栏「怪物」分类的可调数值，设置后刷出的怪物直接采用这些值。
//drops 为 (物品代码, 品级1~4, 数量)，击杀时按此落地。
#[derive(Debug, Clone, Default, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct DevMonsterConfig {
    pub count: u32,
    //宠物/怪物升级次数，每级提高攻击、护甲与移速。
    pub level: u8,
    pub hp: f32,
    pub power: f32,
    pub armor: f32,
    pub menace: f32,
    pub pierce: f32,
    pub courage: f32,
    pub reward: f32,
    pub speed_mult: f32,
    pub attack_speed: f32,
    pub raiding: bool,
    pub drops: Vec<(String, u8, u16)>,
}

// 递归汇总怪物模板掉落表里所有可能掉出的实物，供创造物品栏把这些基础掉落整理成可编辑网格。
// 返回 (物品编号, 品级1~4, 数量)，同名物品合并，金币与空项不计入网格。
fn collect_base_drops(
    table: &sh_assets::vanilla::treasure::LootTable,
    out: &mut Vec<(sh_assets::defs::ResourceId, u8, u16)>,
) {
    use sh_assets::vanilla::treasure::{LootQuality, Reward};
    for group in &table.0 {
        let times = group.rolls[0].max(1) as u32;
        for item in &group.items {
            let q = match &item.quality {
                LootQuality::Fixed(n) => (*n).clamp(1, 4),
                LootQuality::Chances(_) => 1,
            };
            let n = (item.rolls[0].max(1) as u32).saturating_mul(times).min(99) as u16;
            if n == 0 { continue; }
            match &item.reward {
                Reward::Item(id) => merge_base_drop(out, *id, q, n),
                Reward::Bag(inner) => {
                    let mut sub: Vec<(sh_assets::defs::ResourceId, u8, u16)> = Vec::new();
                    collect_base_drops(inner, &mut sub);
                    for (sid, sq, sn) in sub {
                        let qty = (sn as u32 * times).min(99) as u16;
                        merge_base_drop(out, sid, sq.max(q), qty);
                    }
                }
                _ => {}
            }
        }
    }
}

fn merge_base_drop(
    out: &mut Vec<(sh_assets::defs::ResourceId, u8, u16)>,
    id: sh_assets::defs::ResourceId,
    q: u8,
    n: u16,
) {
    if let Some(entry) = out.iter_mut().find(|(eid, _, _)| *eid == id) {
        entry.1 = entry.1.max(q);
        entry.2 = entry.2.saturating_add(n).min(99);
    } else {
        out.push((id, q, n));
    }
}

impl GameWorld {
    //给客户端面板预填某类怪物的真实出厂数值与原本掉落，改动后覆盖即可。
    pub fn dev_monster_defaults(&self, kind: crate::MonsterKind) -> DevMonsterConfig {
        self.dev_monster_defaults_with(0, kind, None)
    }

    //创造栏怪物总序号：前 53 个是本体种类，后面依次是已读取的模组怪物。
    pub fn dev_monster_defaults_at(&self, index: usize) -> DevMonsterConfig {
        self.dev_monster_defaults_for(0, index)
    }

    //查询者只能取自己城镇财富对应的模板数值。
    pub fn dev_monster_defaults_for(&self, owner: u8, index: usize) -> DevMonsterConfig {
        if let Some(kind) = crate::MonsterKind::from_index(index) {
            return self.dev_monster_defaults_with(owner, kind, None);
        }
        let Some(def) = index.checked_sub(crate::MonsterKind::COUNT)
            .and_then(|i| self.resources.vanilla.as_deref()?.monsters_gm.mod_monsters.get(i))
            .cloned() else { return DevMonsterConfig::default() };
        let kind = crate::MonsterKind::from_mod_base(&def.base_kind);
        self.dev_monster_defaults_with(owner, kind, Some(def.tuning_key))
    }

    fn dev_monster_defaults_with(&self, owner: u8, kind: crate::MonsterKind, template: Option<String>) -> DevMonsterConfig {
        let worth = self.players.iter().find(|pl| pl.player_id == owner)
            .map_or_else(|| crate::survival::compute_town_net_worth(self), |pl| pl.net_worth);
        let enemy = self.hostile_with_id(0, kind, [0.0; 3], worth, template);
        let (hp, armor, stats) = (enemy.hp, enemy.armor, enemy.stats);
        //掉落默认留空：击杀时仍走原版掉落表的概率与数量随机；玩家手动往格子里加的物品才额外必掉。
        let drops = Vec::new();
        DevMonsterConfig {
            count: 1, level: 1, hp, power: stats.power, armor, menace: stats.menace,
            pierce: stats.pierce, courage: stats.courage, reward: stats.reward,
            speed_mult: 1.0, attack_speed: 1.0, raiding: true, drops,
        }
    }

    //汇总游戏里全部怪物掉落表里能掉出的实物，供点击空格子时挑选取代。
    //返回 (物品URI, 品级1~4, 建议数量)，按物品去重、同名合并数量。
    pub fn dev_all_monster_drops(&self) -> Vec<(String, u8, u16)> {
        let Some(data) = self.resources.vanilla.as_deref() else { return Vec::new(); };
        let mut raw: Vec<(sh_assets::defs::ResourceId, u8, u16)> = Vec::new();
        for kind in crate::MonsterKind::ALL {
            if let Some(def) = kind.tuning(data)
                && let Some(table) = def.loot_drops.as_ref()
            {
                collect_base_drops(table, &mut raw);
            }
        }
        //模组怪物的掉落表同样并入可选列表。
        for def in &data.monsters_gm.mod_monsters {
            if let Some(table) = data.monsters_gm.monsters.get(&def.tuning_key).and_then(|m| m.loot_drops.as_ref()) {
                collect_base_drops(table, &mut raw);
            }
        }
        let mut out: Vec<(String, u8, u16)> = Vec::new();
        for (rid, q, n) in raw {
            if rid.0 as usize >= self.resources.items.len() { continue; }
            let uri = self.resources.get(rid).uri.clone();
            if let Some(entry) = out.iter_mut().find(|(u, _, _)| *u == uri) {
                entry.1 = entry.1.max(q);
                entry.2 = entry.2.saturating_add(n).min(99);
            } else {
                out.push((uri, q, n));
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }
}

//创造栏「动物」里能攻击宠物的属性设定，放出来时一次性带入并参战。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DevCreatureConfig {
    pub level: u8,
    pub hp: f32,
    pub power: f32,
    pub armor: f32,
    pub speed_mult: f32,
    pub attack_speed: f32,
}


//按活体代码给出宠物面板的初始数值；没有专属数据的活体用通用占位值。
pub fn dev_creature_defaults(resources: &sh_assets::defs::ResourceCatalog, key: &str) -> DevCreatureConfig {
    let mut cfg = DevCreatureConfig { level: 1, hp: 50.0, power: 6.0, armor: 0.0, speed_mult: 1.0, attack_speed: 1.0 };
    if let Some(idx) = key.strip_prefix("critter:mod:").and_then(|s| s.parse::<usize>().ok())
        && let Some(def) = resources.vanilla.as_deref().and_then(|v| v.monsters_gm.mod_critters.get(idx))
    {
        cfg.hp = def.max_health.max(1.0);
        cfg.power = def.power.max(0.0);
        cfg.armor = def.armor.max(0.0);
    }
    cfg
}

//创造物品栏「怪物」分类的条目：本体 53 种 + 模组声明的额外怪物。
#[derive(Debug, Clone)]
pub struct DevMonsterInfo {
    pub key: String,
    pub name: String,
    pub qb: String,
    pub scale: f32,
}

pub fn dev_monster_total(resources: &sh_assets::defs::ResourceCatalog) -> usize {
    crate::MonsterKind::COUNT + resources.vanilla.as_deref().map_or(0, |v| v.monsters_gm.mod_monsters.len())
}

pub fn dev_monster_info(resources: &sh_assets::defs::ResourceCatalog, index: usize) -> Option<DevMonsterInfo> {
    if let Some(kind) = crate::MonsterKind::from_index(index) {
        return Some(DevMonsterInfo {
            key: format!("monster:{index}"),
            name: kind.label().to_string(),
            qb: kind.qb_path_for_biome(sh_assets::palette::BiomeKind::TEMPERATE).to_string(),
            scale: kind.render_scale(),
        });
    }
    let mod_index = index.checked_sub(crate::MonsterKind::COUNT)?;
    let def = resources.vanilla.as_deref()?.monsters_gm.mod_monsters.get(mod_index)?;
    Some(DevMonsterInfo { key: def.entity.clone(), name: def.display_name.clone(), qb: def.model.clone(), scale: def.scale })
}

//创造物品栏「动物」分类里除了宠物物品之外的全部活体：鱼、野生小动物、洞穴亚种、牧场牲畜。
//key 供客户端选中后回传给刷出指令，qb/scale 供 3D 预览按真实比例显示。
#[derive(Debug, Clone)]
pub struct DevCreatureInfo {
    pub uri: String,
    pub key: String,
    pub name: String,
    pub qb: String,
    pub scale: f32,
    pub aquatic: bool,
    //能攻击的宠物：详情里显示属性编辑与升级。
    pub attack: bool,
    //动物二级分类：1 战斗宠物，3 野生小动物，4 牧场牲畜，5 鱼类，6 其他活体（普通宠物来自物品目录，不在此清单）。
    pub group: u8,
    //同一子类里的展示顺序：四系龙按成长阶段从小到大再按元素排，其余保持 0 按名字排。
    pub rank: u16,
}



//陆生野生小动物固定清单，和 CritterKind 的野生变体一一对应。
pub(super) const WILD_CRITTERS: [CritterKind; 15] = [
    CritterKind::Rabbit, CritterKind::Fox, CritterKind::Deer, CritterKind::Caribou,
    CritterKind::Raccoon, CritterKind::Squirrel, CritterKind::Beetle, CritterKind::BitsyAnt,
    CritterKind::Doodles, CritterKind::Boar, CritterKind::DuckDuck, CritterKind::Ostrich,
    CritterKind::Jacko, CritterKind::Koda, CritterKind::CopperWhelp,
];

//汇总当前存档里引擎能生成的全部活体，供创造栏列出、预览和刷出。
pub fn dev_creature_catalog(resources: &sh_assets::defs::ResourceCatalog) -> Vec<DevCreatureInfo> {
    let mut out = Vec::new();
    //鱼：8 种，成鱼与幼鱼各一条；必须放进水里才能游动。
    for (species, def) in resources.activities.aquatic.iter().enumerate() {
        for (fry, stage) in def.stages.iter().enumerate() {
            out.push(DevCreatureInfo {
                uri: stage.uri.clone(),
                key: format!("critter:fish:{species}:{fry}"),
                name: lang::label(&stage.label).to_string(),
                qb: stage.model.clone(),
                scale: f32::from(stage.scale) * 0.0001,
                aquatic: true,
                attack: false,
                group: 5,
                rank: 0,
            });
        }
    }
    //野生小动物：兔子、狐狸、鹿、浣熊、甲虫、鸭、鸵鸟、守卫猫等。
    for (idx, kind) in WILD_CRITTERS.iter().enumerate() {
        out.push(DevCreatureInfo {
            uri: format!("critter:wild:{idx}"),
                key: format!("critter:wild:{idx}"),
            name: kind.label().to_string(),
            qb: kind.qb_path(resources).to_string(),
            scale: kind.render_scale(resources, 0.0),
            aquatic: false,
            attack: false,
            group: 3,
            rank: 0,
        });
    }
    //洞穴亚种：各群系洞窟里的专属外观，行为沿用基础野生动物。
    for (biome, b) in resources.biomes.iter().enumerate() {
        if let Some(cavern) = b.cavern.as_ref() {
            for (index, animal) in cavern.wildlife.iter().enumerate() {
                out.push(DevCreatureInfo {
                    uri: format!("critter:cave:{biome}:{index}"),
                key: format!("critter:cave:{biome}:{index}"),
                    name: lang::label(&animal.name).to_string(),
                    qb: animal.model.clone(),
                    scale: animal.scale,
                    aquatic: false,
                    attack: false,
                    group: 3,
                    rank: 0,
                });
            }
        }
    }
    //牧场牲畜：绵羊、波约、兔子及扩展包带来的畜种，直接按成年外形放出。
    if let Some(vanilla) = resources.vanilla.as_deref() {
        for (slot, _) in vanilla.ecology.pasture_indices.iter().enumerate() {
            let kind = LivestockKind::from_u8(slot as u8);
            let def = kind.pasture_definition(resources);
            out.push(DevCreatureInfo {
                uri: format!("critter:livestock:{slot}"),
                key: format!("critter:livestock:{slot}"),
                name: def.display_name.clone(),
                qb: def.stages.adult.default_model().to_string(),
                scale: def.stages.adult.scale,
                aquatic: false,
                attack: false,
                group: 4,
                rank: 0,
            });
        }
        //模组声明的中立活体（螃蟹、海龟等）。
        for (idx, def) in vanilla.monsters_gm.mod_critters.iter().enumerate() {
            out.push(DevCreatureInfo {
                uri: def.entity.clone(),
                key: format!("critter:mod:{idx}"),
                name: def.display_name.clone(),
                qb: def.model.clone(),
                scale: def.scale,
                aquatic: def.aquatic,
                attack: def.attack,
                group: if def.attack { 1 } else { 6 },
                rank: idx as u16,
            });
        }
    }
    out
}

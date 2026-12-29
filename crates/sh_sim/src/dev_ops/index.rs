use super::catalog::*;
use super::scenery::*;
use crate::{GameWorld, MonsterKind, ResourceId};
use sh_assets::vanilla::treasure::{LootQuality, LootTable, Reward};
use std::sync::OnceLock;

//同一批定义只枚举一次，各个目录在首次需要时生成。
#[derive(Debug, Default)]
pub struct CatalogIndex {
    monsters: OnceLock<Vec<MonsterEntry>>,
    creatures: OnceLock<Vec<DevCreatureInfo>>,
    plants: OnceLock<Vec<DevPlantInfo>>,
    props: OnceLock<Vec<DevCampPropInfo>>,
    landmarks: OnceLock<Vec<DevLandmarkInfo>>,
}

//同一种物品在不同掉落路径中保留各自的权重、次数和品质。
#[derive(Debug)]
pub struct DropEntry {
    pub item: ResourceId,
    pub count: [u32; 2],
    pub quality: LootQuality,
    pub probability: f64,
}

//模型与掉落表不随城镇财富变化，战斗数值另按当前难度求得。
#[derive(Debug)]
pub struct MonsterEntry {
    pub index: usize,
    pub info: DevMonsterInfo,
    pub drops: Vec<DropEntry>,
}

//概率表示一次抽取沿当前路径到达叶子的概率，数量上限包含重复抽取。
fn drops(table: &LootTable, out: &mut Vec<DropEntry>, times: [u32; 2], chance: f64) {
    for group in &table.0 {
        for item in &group.items {
            let probability = if group.each { chance } else { chance * item.weight / group.total_weight };
            if !probability.is_finite() || probability <= 0.0 { continue; }
            let mut count = std::array::from_fn(|i| times[i].saturating_mul(group.rolls[i]).saturating_mul(item.rolls[i]));
            if probability < 1.0 { count[0] = 0; }
            match &item.reward {
                Reward::Item(rid) => out.push(DropEntry { item: *rid, count, quality: item.quality, probability }),
                Reward::Bag(table) => drops(table, out, count, probability),
                _ => {}
            }
        }
    }
}

impl GameWorld {
    //原生与模组模板共用显示和放置顺序。
    pub fn catalog_monsters(&self) -> &[MonsterEntry] {
        self.mod_catalog.monsters.get_or_init(|| {
            let r = &self.resources;
            (0..dev_monster_total(r)).filter_map(|index| {
                let info = dev_monster_info(r, index)?;
                let mut entry = MonsterEntry { index, info, drops: Vec::new() };
                let tuning = r.vanilla.as_deref().and_then(|d| {
                    if let Some(kind) = MonsterKind::from_index(index) { return kind.tuning(d); }
                    let gm = &d.monsters_gm;
                    let key = &gm.mod_monsters.get(index - MonsterKind::COUNT)?.tuning_key;
                    gm.monsters.get(key)
                });
                if let Some(table) = tuning.and_then(|t| t.loot_drops.as_ref()) {
                    drops(table, &mut entry.drops, [1; 2], 1.0);
                }
                Some(entry)
            }).collect()
        })
    }

    //中立动物、畜种和水生阶段。
    pub fn catalog_creatures(&self) -> &[DevCreatureInfo] {
        self.mod_catalog.creatures.get_or_init(|| dev_creature_catalog(&self.resources))
    }

    //可种植的外观和实体引用。
    pub fn catalog_plants(&self) -> &[DevPlantInfo] {
        self.mod_catalog.plants.get_or_init(|| dev_plant_catalog(&self.resources))
    }

    //可单独摆放的营地构件。
    pub fn catalog_props(&self) -> &[DevCampPropInfo] {
        self.mod_catalog.props.get_or_init(|| dev_camp_prop_catalog(&self.resources))
    }

    //地标刷及遮罩。
    pub fn catalog_landmarks(&self) -> &[DevLandmarkInfo] {
        self.mod_catalog.landmarks.get_or_init(|| dev_landmark_catalog(&self.resources))
    }

    //只向所属城镇公开宠物，野生个体还要有当前视野。
    pub fn mod_wildlife_visible(&self, owner: u8, animal: &crate::ecology::WildCritter) -> bool {
        if let Some(town) = animal.summoned_by { return owner == town; }
        if let Some(pet) = animal.pet_combat() { return pet.owner == owner; }
        if let Some(id) = animal.pet_of { return self.citizens.by_id(id).is_some_and(|c| c.owner == owner); }
        let pos = glam::Vec3::from_array(animal.pos);
        self.terrain_visible(pos) && self.citizens.iter().any(|c| c.owner == owner
            && !c.is_incapacitated() && !self.on_expedition(c) && self.sees_opponent(c, pos))
    }
}

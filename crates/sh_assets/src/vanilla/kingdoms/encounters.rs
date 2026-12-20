use super::*;

//王国繁育设施、幼体的成长条件和分时袭击。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Nursery {
    pub basket: Option<EggBasket>,
    pub pedestals: Vec<String>,
    pub egg: String,
    pub child: String,
    pub incubation: [u32; 2],
    pub health: u16,
    pub food: u16,
    pub hourly_loss: u8,
    pub supplies: [[String; 2]; 3],
    pub care_thoughts: Option<[String; 3]>,
    pub start_icon: String,
    pub cancel_icon: String,
    pub attacks: Vec<[u32; 2]>,
    pub raids: Vec<Wave>,
}

//渔获中的带蛋篮子允许其他王国养育幼崽，成年后按城镇等级安排商人。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EggBasket {
    pub item: String,
    pub weight: u16,
    pub merchants: [String; 3],
}

//阵容按人口或荣耀等级筛选，每种成员有独立的权重和数量上限。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wave {
    pub title: String,
    pub range: [u32; 2],
    pub weight: u32,
    pub ratio: Option<f32>,
    pub members: Vec<Member>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Member {
    pub unit: Unit,
    pub weight: u32,
    pub limit: Option<u16>,
    pub level: Option<[u8; 2]>,
    pub health_per_citizen: Option<u16>,
    pub model: Option<String>,
    pub outfit: Option<String>,
    pub scale: Option<f32>,
    pub label: Option<String>,
    #[serde(default)] pub siege: bool,
}

//战斗行为和外观分开，可为同一职业指定不同种族的模型。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    Worker, Warrior, Tamer, Shaman, Chieftain, Wolf, Marauder, Thief,
    Footman, Archer, Knight, Cleric, Warchief, Ogre, Beetle, Entling, Alligator,
    Zilla, Skeleton, Zombie, Giant, Necromancer,
}

//载入时验证阵容，空池和未登记的模型不能进入战斗。
pub(super) fn validate(vfs: &ModVfs, resources: &ResourceCatalog, nursery: Option<&Nursery>, trials: &[Wave]) -> bool {
    let qb = |p: &str| p.ends_with(".qb") && vfs.contains_file(p);
    let valid = |w: &Wave| w.range[0] <= w.range[1] && w.weight > 0 && !w.members.is_empty()
        && w.members.iter().all(|m| m.weight > 0 && m.limit != Some(0) && m.health_per_citizen != Some(0)
            && m.level.is_none_or(|[a,b]| a > 0 && a <= b && b <= 6) && m.model.as_deref().is_none_or(qb)
            && m.outfit.as_deref().is_none_or(qb) && m.scale.is_none_or(|s| s > 0.0));
    trials.iter().all(&valid) && nursery.is_none_or(|n| {
        let duration = |[a,b]: [u32; 2]| a > 0 && a <= b;
        !n.pedestals.is_empty() && n.pedestals.iter().all(|uri| resources.find(uri).is_some_and(|id| resources.get(id).meta.furniture.is_some()))
            && n.basket.as_ref().is_none_or(|b| b.weight > 0 && resources.find(&b.item)
                .is_some_and(|id| resources.get(id).meta.furniture.is_some()))
            && n.supplies.iter().flatten().all(|uri| resources.find(uri).is_some())
            && qb(&n.egg) && qb(&n.child) && vfs.contains_file(&n.start_icon) && vfs.contains_file(&n.cancel_icon)
            && n.health > 0 && n.food > 0 && n.hourly_loss > 0 && duration(n.incubation)
            && n.attacks.iter().copied().all(duration)
            && n.raids.iter().all(|w| valid(w) && w.ratio.is_some_and(|r| r > 0.0))
    })
}

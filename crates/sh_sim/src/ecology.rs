use sh_assets::i18n::{self as lang, ExpectText as _};
use std::collections::VecDeque;
use glam::IVec3;
use serde::{Deserialize, Serialize};
use sh_assets::defs::ResourceCatalog;
use sh_assets::palette::{BiomeKind, Season};
use sh_assets::vanilla::pasture::Stage;
use sh_assets::vanilla::trapping::{Animal, Catalog, Prey, Species};

pub use sh_assets::vanilla::weather::WeatherKind;

//野生小动物（支持自由游荡、猎人实地陷阱捕获）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CritterKind {
    Rabbit,
    Fox,
    Deer,
    Raccoon,
    Squirrel,
    Beetle,
    BitsyAnt,
    Jacko,
    Koda,
    CopperWhelp,
    ShopPet(sh_assets::defs::ResourceId, u8),
    Aquatic { species: u16, fry: bool, owner: Option<u8>, dry: u32, damage: u8 },
    Grazing(LivestockKind),
    Caribou,
    Boar,
    Doodles,
    DuckDuck,
    Ostrich,
    //放置的受精蛋和孵出的鸟保留城镇归属，不作为野生猎物。
    OstrichEgg(u8),
    TownOstrich(u8),
    //保留野外亚种，驯养和捕猎仍沿用基础物种。
    Cavern { biome: u8, index: u8, base: Species },
    //模组扩展的中立活体（如螃蟹、海龟），外观与速度来自模组定义。
    Modded(u16),
    Game(u16),
}

impl From<Prey> for CritterKind {
    //扩展猎物保留目录序号，供渲染和模拟查询同一份实体。
    fn from(prey: Prey) -> Self {
        match prey { Prey::Native(kind) => kind.into(), Prey::Game(index) => Self::Game(index) }
    }
}

//蛋、幼鸟和野生成鸟沿用同一份物种定义。
fn ostriches(resources: &ResourceCatalog) -> &sh_assets::vanilla::animal_products::OstrichFamily {
    &resources.vanilla.as_ref().expect_text("sim.ecology.ostrich_needs_definition_species").animal_products.ostrich_family
}

impl From<Species> for CritterKind {
    //核心包登记的伴宠和猎场动物对应同一种世界实体。
    fn from(species: Species) -> Self {
        match species {
            Species::Rabbit => Self::Rabbit,
            Species::Fox => Self::Fox,
            Species::Raccoon => Self::Raccoon,
            Species::Squirrel => Self::Squirrel,
            Species::Beetle => Self::Beetle,
            Species::BitsyAnt => Self::BitsyAnt,
            Species::Doodles => Self::Doodles,
            Species::Deer => Self::Deer,
            Species::Caribou => Self::Caribou,
        }
    }
}

impl CritterKind {
    //赴饵和被捕使用同一套捕获参数。
    pub(crate) fn trap_animal(self, catalog: &Catalog) -> &Animal {
        match self {
            Self::Game(index) => &catalog.game[index as usize].animal,
            _ => catalog.animal(self.species().expect_text("sim.trapping.trap_must_catchable_species")),
        }
    }

    //面板按实体定义显示模组猎物的名称。
    pub fn prey_name(self, resources: &ResourceCatalog) -> &str {
        match self {
            Self::Game(index) => lang::label(&resources.vanilla.as_ref().unwrap().animal_products.trapping.game[index as usize].name),
            _ => self.label(),
        }
    }

    //洞穴亚种仅替换外观，移动、驯养和战利品沿用基础物种的规则。
    pub(crate) fn base_kind(self) -> Self {
        match self {
            Self::Cavern { base, .. } => Self::from(base),
            kind => kind,
        }
    }

    //有实体目录的野生物种共用外观、捕获和动作参数。
    pub(crate) fn species(self) -> Option<Species> {
        Some(match self {
            Self::Cavern { base, .. } => base,
            Self::Rabbit => Species::Rabbit,
            Self::Fox => Species::Fox,
            Self::Raccoon => Species::Raccoon,
            Self::Squirrel => Species::Squirrel,
            Self::Beetle => Species::Beetle,
            Self::BitsyAnt => Species::BitsyAnt,
            Self::Doodles => Species::Doodles,
            Self::Deer => Species::Deer,
            Self::Caribou => Species::Caribou,
            _ => return None,
        })
    }

    //供动物面板和猎场的候选提示使用。
    pub fn label(self) -> &'static str {
        match self {
            Self::Rabbit => lang::tr("sim.ecology.rabbit_2"),
            Self::Fox => lang::tr("sim.ecology.red_fox"),
            Self::Deer => lang::tr("sim.ecology.deer_clubs"),
            Self::Caribou => lang::tr("sim.ecology.reindeer"),
            Self::Doodles => lang::tr("sim.ecology.doodlebug"),
            Self::DuckDuck => lang::tr("sim.ecology.duck"),
            Self::Ostrich | Self::TownOstrich(_) => lang::tr("sim.ecology.ostrich"),
            Self::OstrichEgg(_) => lang::tr("sim.ecology.ostrich_fertilized_eggs"),
            Self::Boar => lang::tr("sim.ecology.wild_boars"),
            Self::Raccoon => lang::tr("sim.ecology.raccoon"),
            Self::Squirrel => lang::tr("sim.ecology.squirrel"),
            Self::Beetle => lang::tr("sim.ecology.beetles"),
            Self::BitsyAnt => lang::tr("sim.ecology.little_ants"),
            Self::Jacko => lang::tr("sim.ecology.guard_cat_jack"),
            Self::Koda => lang::tr("sim.ecology.visiting_cats_koda"),
            Self::CopperWhelp => lang::tr("sim.ecology.copper_baby_dragons"),
            Self::ShopPet(..) => lang::tr("sim.ecology.pets"),
            Self::Aquatic { .. } => lang::tr("sim.ecology.fish"),
            Self::Grazing(kind) => kind.label(),
            Self::Cavern { base, .. } => Self::from(base).label(),
            Self::Modded(_) => "模组生物",
            Self::Game(_) => lang::tr("ui.hud.wildlife"),
        }
    }

    //商店带来的宠物直接读取目录登记的实体模型。
    pub fn qb_path(self, resources: &sh_assets::defs::ResourceCatalog) -> &str {
        match self {
            Self::Game(_) | Self::Rabbit | Self::Fox | Self::Deer | Self::Caribou | Self::Doodles
            | Self::Raccoon | Self::Squirrel | Self::Beetle | Self::BitsyAnt => {
                let animals = &resources.vanilla.as_ref().expect_text("sim.ecology.wildlife_needs_catalogue_species").animal_products.trapping;
                self.trap_animal(animals).model(BiomeKind::TEMPERATE)
            }
            Self::Boar => "stonehearth/entities/monsters/forest/boar/boar.qb",
            Self::DuckDuck => crate::combat::MonsterKind::DuckDuck.qb_path(),
            Self::Ostrich | Self::TownOstrich(_) => &ostriches(resources).adult_model,
            Self::OstrichEgg(_) => &ostriches(resources).egg_model,
            Self::Jacko => "stonehearth/entities/pets/jacko/jacko.qb",
            Self::Koda => "stonehearth/entities/pets/koda/koda.qb",
            Self::CopperWhelp => "stonehearth/entities/pets/dragon_whelp_copper/dragon_whelp_copper.qb",
            Self::ShopPet(id, model) => &resources.get(id).meta.pet.as_ref().unwrap().models[model as usize],
            Self::Aquatic { species, fry, .. } => &resources.activities.aquatic[species as usize].stages[fry as usize].model,
            Self::Grazing(kind) => kind.pasture_definition(resources).stages.adult.default_model(),
            Self::Cavern { biome, index, .. } => &resources.biomes[biome as usize].cavern.as_ref().unwrap().wildlife[index as usize].model,
            Self::Modded(index) => resources.vanilla.as_deref()
                .and_then(|v| v.monsters_gm.mod_critters.get(index as usize))
                .map_or("", |d| d.model.as_str()),
        }
    }
    //野生和被捕的动物按同一群系和季节选取外观。
    pub fn wild_model(self, world: &crate::GameWorld) -> &str {
        match self {
            Self::Cavern { .. } => self.qb_path(&world.resources),
            Self::Game(_) => self.trap_animal(world.trapping_catalog()).model(world.biome),
            Self::Doodles if world.biome.base() == BiomeKind::ARCTIC && world.season == Season::Winter =>
                "stonehearth/entities/critters/doodles/doodles_winter.qb",
            kind if let Some(species) = kind.species() => world.trapping_catalog().animal(species).model(world.biome),
            _ => self.qb_path(&world.resources),
        }
    }

    //放归的幼畜沿用牧场中的实体比例。
    pub fn render_scale(self, resources: &ResourceCatalog, growth_left: f32) -> f32 {
        match self {
            Self::Game(_) | Self::Rabbit | Self::Fox | Self::Deer | Self::Caribou | Self::Doodles
            | Self::Raccoon | Self::Squirrel | Self::Beetle | Self::BitsyAnt => {
                let animals = &resources.vanilla.as_ref().expect_text("sim.ecology.wildlife_needs_catalogue_species").animal_products.trapping;
                self.trap_animal(animals).scale
            }
            Self::Cavern { biome, index, .. } => resources.biomes[biome as usize].cavern.as_ref().unwrap().wildlife[index as usize].scale,
            Self::Boar => 0.12,
            Self::Koda => 0.075,
            Self::DuckDuck | Self::CopperWhelp | Self::ShopPet(..) => 0.10,
            Self::OstrichEgg(_) => resources.get(ostriches(resources).egg).scale,
            Self::TownOstrich(_) if growth_left > 0.0 => ostriches(resources).young_scale,
            Self::Ostrich | Self::TownOstrich(_) => ostriches(resources).adult_scale,
            Self::Jacko => 0.15,
            Self::Aquatic { species, fry, .. } =>
                f32::from(resources.activities.aquatic[species as usize].stages[fry as usize].scale) * 0.0001,
            Self::Grazing(kind) => kind.pasture_definition(resources).stages.stage(growth_left).scale,
            Self::Modded(index) => resources.vanilla.as_deref()
                .and_then(|v| v.monsters_gm.mod_critters.get(index as usize))
                .map_or(0.15, |d| d.scale),
        }
    }
}

//首次命中后才分配狩猎状态。灼烧单独记住来源城镇，持续伤害不依赖弓手还在场。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct HuntState {
    pub hp: f32,
    pub buffs: crate::buffs::BuffSet,
    pub burn_owner: u8,
}

//出城找到的动物和牧场放归的牲畜只接受所属城镇认领，期限随动物一起保存。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct PastureVisit {
    pub owner: u8,
    pub released: bool,
    pub expires_at: f32,
}

impl PastureVisit {
    //引种和放归共用离场状态的时长。
    pub(crate) fn new(world: &crate::GameWorld, owner: u8, released: bool) -> Self {
        let hours = world.resources.vanilla.as_ref().expect_text("sim.ecology.rangeland_needs_animal_definition").animal_products.release_hours;
        Self { owner, released, expires_at: world.sim_time + hours * crate::calendar::SIM_SECONDS_PER_HOUR }
    }
}

//战斗宠物出手时播放的骨架动作：吐息、爆炸或普通攻击，按剩余时间倒计时。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PetAttackAnim {
    pub state: crate::AnimState,
    pub remaining: f32,
    pub duration: f32,
}

//一次出手要等动作真正打到目标的那一帧才结算伤害：记下锁定的目标、命中时刻和出手瞬间目标位置。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PetPendingHit {
    pub target_id: u32,
    pub at_tick: u64,
    //龙息按这个位置判定范围；主目标中途倒下，吐息仍落在原地波及旁边的敌人。
    pub center: [f32; 3],
}

//战宠的归属与独立成长记录。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PetCombat {
    pub owner: u8,
    pub level: u8,
    pub hp: f32,
    pub max_hp: f32,
    pub power: f32,
    pub armor: f32,
    pub speed_mult: f32,
    pub attack_speed: f32,
    //升级使用的一级基础属性。
    #[serde(default)]
    pub base_hp: f32,
    #[serde(default)]
    pub base_power: f32,
    #[serde(default)]
    pub base_armor: f32,
    //当前这一级已经攒到的经验，满了就自动升级并扣掉所需经验。
    #[serde(default)]
    pub exp: u32,
    //出手动作只影响画面，不写进存档。
    #[serde(skip)]
    pub attack_anim: Option<PetAttackAnim>,
    //等着在命中帧结算的这一下，不写进存档。
    #[serde(skip)]
    pub pending_hit: Option<PetPendingHit>,
    #[serde(skip)]
    pub next_hit: u64,
    //上一次锁定/追击的目标编号（0=当前空闲），用于丢失目标后的持续追击与日志，不写进存档。
    #[serde(skip)]
    pub last_target: u32,
}

impl PetCombat {
    //战斗能力的变化仅在升级时计算。
    pub fn gain_exp(&mut self, rules: &sh_assets::modifiers::companion::Companion, amount: u32) {
        self.exp = self.exp.saturating_add(amount);
        while let Some(&need) = rules.levels.get(usize::from(self.level - 1)) {
            if self.exp < need { return; }
            self.exp -= need;
            self.level += 1;
            let steps = f32::from(self.level - 1);
            let old = self.max_hp;
            self.max_hp = self.base_hp * (1.0 + rules.health_growth * steps);
            self.hp = (self.hp + self.max_hp - old).min(self.max_hp);
            self.power = self.base_power * (1.0 + rules.power_growth * steps);
            self.armor = self.base_armor * (1.0 + rules.armor_growth * steps);
        }
        self.exp = 0;
    }
}

//野外动物共享移动数据，收养、牧场和节日任务各自保留状态。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WildCritter {
    pub id: u32,
    pub kind: CritterKind,
    pub growth_left: f32,
    pub wool_left: f32,
    pub pos: [f32; 3],
    pub yaw: f32,
    pub wander_target: [f32; 3],
    #[serde(default)]
    pub pet_of: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summoned_by: Option<u8>,
    pub pet: Option<crate::PetState>,
    pub(crate) identity: Option<Box<crate::pets::PetIdentity>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) handler: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pasture_visit: Option<PastureVisit>,
    pub(crate) lure: Option<crate::trapping::Visit>,
    //只在波约日落下和离场期间保留动作状态。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) poultry: Option<crate::wildlife::PoyoVisit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) hunt: Option<Box<HuntState>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) summon: Option<crate::mod_combat::BoundBeast>,
    //只有战宠携带等级与三围。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) pet_combat: Option<PetCombat>,
    //逃跑路线与普通游荡共用路径队列，抵达前不再挑选威胁。
    #[serde(skip)]
    pub(crate) escaping: bool,
    pub idle_timer: f32,
    #[serde(default)]
    pub anim_time: f32,
    #[serde(default)]
    pub moving: bool,
    #[serde(skip)]
    pub path: VecDeque<IVec3>,
}

impl WildCritter {
    //生物定义按目录序号直接查表，无需检查名称或资源路径。
    pub fn mod_critter<'a>(&self, resources: &'a ResourceCatalog) -> Option<&'a sh_assets::vanilla::ModCritterDef> {
        let CritterKind::Modded(index) = self.kind else { return None };
        resources.vanilla.as_ref()?.monsters_gm.mod_critters.get(usize::from(index))
    }

    //寻路落点和弹丸命中共享身体半径。
    pub fn body_radius(&self, resources: &ResourceCatalog) -> f32 {
        self.mod_critter(resources).map_or(0.5, |def| def.profile.body_radius)
    }

    //战宠实例的当前等级与经验。
    pub fn pet_combat(&self) -> Option<&PetCombat> {
        self.pet_combat.as_ref()
    }

    //读取召唤技能的外观定义，寻路和战斗状态只由模拟端写入。
    pub fn summon_spec<'a>(&self, resources: &'a ResourceCatalog) -> Option<&'a sh_assets::abilities::Summon> {
        resources.abilities.skills.get(self.summon?.slot)?.summon.as_ref()
    }

    //选择面板和开发者工具都按当前成长阶段显示名称。
    pub fn species_name<'a>(&self, resources: &'a ResourceCatalog) -> &'a str {
        if let Some(binding) = self.summon { return lang::label(&resources.abilities.skills[binding.slot].label); }
        match self.kind {
            CritterKind::Game(_) => self.kind.prey_name(resources),
            CritterKind::Cavern { biome, index, .. } => lang::label(&resources.biomes[biome as usize]
                .cavern.as_ref().unwrap().wildlife[index as usize].name),
            CritterKind::OstrichEgg(_) => &resources.get(ostriches(resources).egg).display_name,
            CritterKind::Aquatic { species, fry, .. } =>
                lang::label(&resources.activities.aquatic[species as usize].stages[fry as usize].label),
            CritterKind::TownOstrich(_) if self.growth_left > 0.0 => &ostriches(resources).young_name,
            CritterKind::Ostrich | CritterKind::TownOstrich(_) => &resources.get(ostriches(resources).pet).display_name,
            CritterKind::Modded(index) => resources.vanilla.as_deref()
                .and_then(|v| v.monsters_gm.mod_critters.get(index as usize))
                .map_or("模组生物", |d| d.display_name.as_str()),
            kind => crate::survival::TalkSubject::Animal(kind).label(resources),
        }
    }

    //城镇自行孵出的幼鸟和成鸟保留归属，不能直接套用野生动物的狩猎状态。
    pub fn raised_bird(&self, resources: &ResourceCatalog) -> Option<(u8, f32)> {
        let CritterKind::TownOstrich(owner) = self.kind else { return None; };
        let animals = &resources.vanilla.as_ref().expect_text("sim.ecology.ostrich_needs_definition_species").animal_products;
        Some((owner, if self.growth_left > 0.0 { animals.ostrich_family.young_health } else { animals.ostrich.max_health }))
    }

    //选中猎物后直接读取身上的箭袋状态，未受击的动物不分配状态集合。
    pub fn hunt_buffs(&self) -> Option<&crate::buffs::BuffSet> {
        self.hunt.as_ref().map(|state| &state.buffs)
    }

    //客户端用同一份状态驱动持续火光，状态结束时原有粒子自然消散。
    pub fn burn_age(&self, time: f32) -> Option<f32> {
        self.hunt_buffs()?.burn_age(time)
    }

    //鸟蛋在孵化前不能自主行动或开门。
    pub fn is_egg(&self, resources: &ResourceCatalog) -> bool {
        matches!(self.kind, CritterKind::OstrichEgg(_))
            || self.growth_left > 0.0 && self.pasture_stage(resources).is_some_and(|stage| stage.animal.is_none())
    }

    //野生畜种与牧场使用同一成长定义。
    pub fn pasture_stage<'a>(&self, resources: &'a ResourceCatalog) -> Option<&'a Stage> {
        let CritterKind::Grazing(kind) = self.kind else { return None };
        Some(kind.pasture_definition(resources).stages.stage(self.growth_left))
    }

    //放归幼畜保留成长阶段，极地涂鸦虫在冬季切换越冬外观。
    pub fn qb_path<'a>(&self, world: &'a crate::GameWorld) -> &'a str {
        if let Some(path) = self.summon_spec(&world.resources).and_then(|s| s.model.as_deref()) { return path; }
        match self.kind {
            CritterKind::Jacko if world.visits().any(|v| v.guarding_cat() == Some(self.id)) =>
                "stonehearth/entities/monsters/forest/jacko/jacko.qb",
            CritterKind::TownOstrich(_) if self.growth_left > 0.0 => &ostriches(&world.resources).young_model,
            CritterKind::Grazing(kind) => kind.pasture_definition(&world.resources).stages.stage(self.growth_left)
                .model(self.id, self.wool_left > 0.0, world.biome),
            kind => kind.wild_model(world),
        }
    }
}

//模组畜种用已校验的目录序号，保留三个本体物种的专属行为。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LivestockKind {
    Sheep,
    Poyo,
    Rabbit,
    Custom(u8),
}

impl LivestockKind {
    //调用方在读取命令时先核对当前目录范围。
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Sheep,
            1 => Self::Poyo,
            2 => Self::Rabbit,
            _ => Self::Custom(v),
        }
    }

    //牧场命令和定义表使用相同顺序。
    pub fn index(self) -> usize {
        match self {
            Self::Sheep => 0,
            Self::Poyo => 1,
            Self::Rabbit => 2,
            Self::Custom(i) => i as usize,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Sheep => lang::tr("sim.ecology.sheep"),
            Self::Poyo => lang::tr("sim.ecology.boyoshi"),
            Self::Rabbit => lang::tr("sim.ecology.rabbit"),
            Self::Custom(_) => lang::tr("sim.ecology.livestock"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PastureZone {
    pub id: u32,
    pub owner: u8,
    pub min_xz: [i32; 2],
    pub max_xz: [i32; 2],
    pub animal_kind: Option<LivestockKind>,
    pub center: IVec3,
    pub max_animals: u32,
    //记录本轮繁育的起止模拟步，存档和客机按同一时刻计算剩余时间。
    pub(crate) breeding: Option<std::ops::Range<u64>>,
    pub(crate) stray_timer: f32,
    //栏内出现不连通的区域时，散料按投喂地点保留各自的剩余份数。
    pub feed_piles: Vec<crate::animal_work::FeedPile>,
}

//每只牲畜独立计时、进食和恢复副产物。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LivestockAnimal {
    pub id: u32,
    pub pasture_id: u32,
    pub kind: LivestockKind,
    pub pos: [f32; 3],
    pub yaw: f32,
    //距离产出还有多少游戏小时，羊毛成熟后保持为零直至剪毛。
    pub renewal_left: f32,
    pub growth_left: f32,
    pub hp: u8,
    pub climate: Option<sh_assets::vanilla::weather::exposure::Livestock>,
    pub climate_left: f32,
    pub(crate) climate_pulse: f32,
    pub calories: f32,
    pub care_hours: f32,
    pub improved_care: bool,
    pub(crate) care_pulse: f32,
    pub(crate) burn_timer: f32,
    pub(crate) social: crate::pets::AnimalSocial,
    pub stray: bool,
    pub(crate) activity: crate::animal_work::HerdAction,
    #[serde(default)]
    pub idle_timer: f32,
    #[serde(default)]
    pub anim_time: f32,
    #[serde(default)]
    pub moving: bool,
    #[serde(default)]
    pub slaughter_marked: bool,
    #[serde(skip)]
    pub path: VecDeque<IVec3>,
}

impl LivestockAnimal {
    //牧场与选中提示共用同一种状态说明。
    pub fn climate_label(&self) -> Option<&'static str> {
        self.climate.map(|effect| match effect.rank { 0 => lang::tr("sim.ecology.wet"), 1.. => lang::tr("sim.ecology.heat"), _ => lang::tr("sim.ecology.frozen") })
    }

    //模拟、估值与客户端共用当前成长阶段。
    pub fn stage<'a>(&self, resources: &'a ResourceCatalog) -> &'a Stage {
        self.kind.pasture_definition(resources).stages.stage(self.growth_left)
    }

    //剪过的绵羊在羊毛长回之前使用短毛模型。
    pub fn qb_path<'a>(&self, world: &'a crate::GameWorld) -> &'a str {
        self.stage(&world.resources).model(self.id, self.renewal_left > 0.0, world.biome)
    }
}

//商队在来访时确定商品、品质、库存和该商品的价格倍率。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShopItemOffer {
    pub key: String,
    pub name: String,
    pub icon_path: String,
    pub base_value: u32,
    pub price_multiplier: f32,
    pub stock: u32,
    pub is_talisman_job: Option<u8>,
    #[serde(default)]
    pub quality: crate::storage::ItemQuality,
}

impl ShopItemOffer {
    //按商品、品质与售卖倍率定价，低于集市门槛的货按单枚金币进位。
    pub fn buy_price(&self, resources: &sh_assets::defs::ResourceCatalog) -> u32 {
        if let Some(market) = &resources.encounters.market {
            let price = f64::from((self.price_multiplier * 100.0).round()) * f64::from(market.sale_percent.get());
            let cost = self.quality.adjust_worth(resources, f64::from(self.base_value) * price / 10000.0);
            if cost < f64::from(market.round_at.get()) { return cost.ceil().max(2.0) as u32; }
            return ((cost / 5.0).ceil() as u32).max(1).saturating_mul(5);
        }
        let base = f64::from(self.base_value) * resources.shop_rules().sale_multiplier * f64::from(self.price_multiplier);
        let cost = self.quality.adjust_worth(resources, base);
        ((cost / 5.0).ceil() as u32).max(1).saturating_mul(5)
    }

}

//集市商人驻留到收摊，事件商店在玩家关窗时离场。已付款的货物随会话存档。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraderVisit {
    pub origin: Option<String>,
    pub artisan: Option<String>,
    pub(crate) exhibit: Option<crate::shop::StallDisplay>,
    pub market: bool,
    //按求购价从高到低保存条目下标和剩余额度，同类实物共享额度。
    pub(crate) wanted: Vec<(usize, u32)>,
    //模组商人沿用普通会话，摊位被拆除或搬迁时结束来访。
    pub merchant: Option<String>,
    pub stall: Option<u32>,
    pub id: u32,
    pub owner: u8,
    pub shop_name: String,
    pub shopkeeper_gold: u32,
    pub remaining_hours: f32,
    pub opened: bool,
    pub escrow: Vec<crate::storage::CarriedItem>,
    pub items: Vec<ShopItemOffer>,
}

//二级选择炉火，三级选择派系纪念碑。
#[derive(Debug, Clone, Copy)]
pub struct TownUpgradeChoiceSpec {
    pub path_id: u8,
    pub name: &'static str,
    pub subtitle: &'static str,
    pub description: &'static str,
    pub buff_summary: &'static str,
    pub icon_path: &'static str,
}

//城镇等级（Tier 1 营地 -> Tier 2 小镇 -> Tier 3 宏伟城邦）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TownProgression {
    pub tier: u8,
    pub shrine_blessing: String,
    pub tier2_hearth: Option<u8>,
    pub tier3_shrine: Option<u8>,
    pub trade_spent: u32,
    pub trade_earned: u32,
    pub next_bonus_day: u32,
    pub glory_level: u16,
    pub glory_wave: Option<u32>,
    pub reembark_hour: Option<f32>,
    pub reembark_met_mer: bool,
}

impl Default for TownProgression {
    fn default() -> Self {
        Self {
            tier: 1,
            shrine_blessing: lang::tr("sim.ecology.pathfinder_bonfire_basis").to_string(),
            tier2_hearth: None,
            tier3_shrine: None,
            trade_spent: 0,
            trade_earned: 0,
            next_bonus_day: 0,
            glory_level: 0,
            glory_wave: None,
            reembark_hour: None,
            reembark_met_mer: false,
        }
    }
}

impl TownProgression {
    //根据派系返回本次可以选择的三条路线。
    pub fn upgrade_choices(
        kingdom: crate::embark::KingdomKind,
        target_tier: u8,
    ) -> [TownUpgradeChoiceSpec; 3] {
        use crate::embark::KingdomKind;
        if target_tier == 3 {
            match kingdom {
                KingdomKind::Ascendancy => [
                    TownUpgradeChoiceSpec {
                        path_id: 0,
                        name: lang::tr("sim.ecology.gods_syd_road"),
                        subtitle: lang::tr("sim.ecology.light_faith_peace"),
                        description: lang::tr("sim.ecology.made_stonesmiths_built_supplied_towns"),
                        buff_summary: lang::tr("sim.ecology.three_properties_separate_unlock_decorator"),
                        icon_path: "stonehearth/entities/decoration/roadside_shrine/roadside_shrine.png",
                    },
                    TownUpgradeChoiceSpec {
                        path_id: 1,
                        name: lang::tr("sim.ecology.statue_master_trade"),
                        subtitle: lang::tr("sim.ecology.glory_spirit_business"),
                        description: lang::tr("sim.ecology.statue_maestro_made_stonesmith_built"),
                        buff_summary: lang::tr("sim.ecology.trades_crafts_unlock_line_will"),
                        icon_path: "stonehearth/entities/decoration/craftsman_statue/craftsman_statue.png",
                    },
                    TownUpgradeChoiceSpec {
                        path_id: 2,
                        name: lang::tr("sim.ecology.statue_brave_warriors"),
                        subtitle: lang::tr("sim.ecology.iron_blood_guard_s_oath"),
                        description: lang::tr("sim.ecology.s_made_stonesmith_built_town"),
                        buff_summary: lang::tr("sim.ecology.s_recipe_unlocking_route_yong"),
                        icon_path: "stonehearth/entities/decoration/valor_statue/valor_statue.png",
                    },
                ],
                KingdomKind::RayyasChildren => [
                    TownUpgradeChoiceSpec {
                        path_id: 0,
                        name: lang::tr("sim.ecology.monkey_monument"),
                        subtitle: lang::tr("sim.ecology.oasis_harmony_joy"),
                        description: lang::tr("sim.ecology.made_potters_monuments_monkey_sanctuary"),
                        buff_summary: lang::tr("sim.ecology.three_properties_separate_unlock_decorator"),
                        icon_path: "rayyas_children/entities/decoration/monkey_shrine_monument/monkey_shrine_monument.png",
                    },
                    TownUpgradeChoiceSpec {
                        path_id: 1,
                        name: lang::tr("sim.ecology.desert_merchant_monument"),
                        subtitle: lang::tr("sim.ecology.rhea_s_pottery_business_center"),
                        description: lang::tr("sim.ecology.monument_pottery_maker_desert_merchants"),
                        buff_summary: lang::tr("sim.ecology.trades_crafts_unlock_line_will"),
                        icon_path: "rayyas_children/entities/decoration/trading_post_monument/trading_post_monument.png",
                    },
                    TownUpgradeChoiceSpec {
                        path_id: 2,
                        name: lang::tr("sim.ecology.monument_foreign_treasures"),
                        subtitle: lang::tr("sim.ecology.saffron_guard_expedition"),
                        description: lang::tr("sim.ecology.monuments_exotic_treasures_made_potters"),
                        buff_summary: lang::tr("sim.ecology.s_recipe_unlocking_route_yong"),
                        icon_path: "rayyas_children/entities/decoration/exotic_trade_monument/exotic_trade_monument.png",
                    },
                ],
                KingdomKind::NorthernAlliance => [
                    TownUpgradeChoiceSpec {
                        path_id: 0,
                        name: lang::tr("sim.ecology.deer_god"),
                        subtitle: lang::tr("sim.ecology.forest_spirit_snow"),
                        description: lang::tr("sim.ecology.made_stoner_built_town"),
                        buff_summary: lang::tr("sim.ecology.three_properties_separate_unlock_decorator"),
                        icon_path: "northern_alliance/entities/decoration/shrine_stag/shrine_stag.png",
                    },
                    TownUpgradeChoiceSpec {
                        path_id: 1,
                        name: lang::tr("sim.ecology.rabbit_god"),
                        subtitle: lang::tr("sim.ecology.handy_hands_quick_succession"),
                        description: lang::tr("sim.ecology.s_made_stonesmiths_built_towns"),
                        buff_summary: lang::tr("sim.ecology.trades_crafts_unlock_line_will"),
                        icon_path: "northern_alliance/entities/decoration/shrine_hare/shrine_hare.png",
                    },
                    TownUpgradeChoiceSpec {
                        path_id: 2,
                        name: lang::tr("sim.ecology.wolf_god"),
                        subtitle: lang::tr("sim.ecology.cold_blooded_hunters_iron_blooded"),
                        description: lang::tr("sim.ecology.coyote_made_stonesmith_built_town"),
                        buff_summary: lang::tr("sim.ecology.public_s_spirit_unlock_wolf"),
                        icon_path: "northern_alliance/entities/decoration/shrine_wolf/shrine_wolf.png",
                    },
                ],
            }
        } else {
            let (ic0, ic1, ic2, n0, n1, n2) = match kingdom {
                KingdomKind::Ascendancy => (
                    "stonehearth/entities/decoration/hearth_bunny/hearth_bunny.png",
                    "stonehearth/entities/decoration/hearth_stump/hearth_stump.png",
                    "stonehearth/entities/decoration/hearth_fountain/hearth_fountain.png",
                    lang::tr("sim.ecology.fire_joy_2"),
                    lang::tr("sim.ecology.furnace_craftsman_2"),
                    lang::tr("sim.ecology.fire_glory"),
                ),
                KingdomKind::RayyasChildren => (
                    "rayyas_children/entities/decoration/hearth_lamp/hearth_lamp.png",
                    "rayyas_children/entities/decoration/hearth_urn/hearth_urn.png",
                    "rayyas_children/entities/decoration/hearth_box/hearth_box.png",
                    lang::tr("sim.ecology.festivities"),
                    lang::tr("sim.ecology.furnace_craftsman"),
                    lang::tr("sim.ecology.furnace_glory_2"),
                ),
                KingdomKind::NorthernAlliance => (
                    "northern_alliance/entities/decoration/hearth_ice/hearth_ice.png",
                    "northern_alliance/entities/decoration/hearth_wolf/hearth_wolf.png",
                    "northern_alliance/entities/decoration/hearth_magma/hearth_magma.png",
                    lang::tr("sim.ecology.fire_joy"),
                    lang::tr("sim.ecology.furnace_concubine"),
                    lang::tr("sim.ecology.furnace_glory"),
                ),
            };
            [
                TownUpgradeChoiceSpec {
                    path_id: 0,
                    name: n0,
                    subtitle: lang::tr("sim.ecology.feast_city"),
                    description: lang::tr("sim.ecology.man_known_his_good_food"),
                    buff_summary: lang::tr("sim.ecology.happiness_included_net_every_morning"),
                    icon_path: ic0,
                },
                TownUpgradeChoiceSpec {
                    path_id: 1,
                    name: n1,
                    subtitle: lang::tr("sim.ecology.rich_rich"),
                    description: lang::tr("sim.ecology.gather_thousands_wealth_fine_crafts"),
                    buff_summary: lang::tr("sim.ecology.interest_earned_hours_per_day"),
                    icon_path: ic1,
                },
                TownUpgradeChoiceSpec {
                    path_id: 2,
                    name: n2,
                    subtitle: lang::tr("sim.ecology.battle_strength_immortal_glory"),
                    description: lang::tr("sim.ecology.iron_steel_lines_battle_veterans"),
                    buff_summary: lang::tr("sim.ecology.unlock_glory_challenge_increase_net"),
                    icon_path: ic2,
                },
            ]
        }
    }
}

//通知栏中的消息和交互入口。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BulletinKind {
    Info,
    Alert,
    LevelUp,
    Profession { job: crate::JobId, level: u8, promotion: bool },
    Quest,
    Shop,
    Immigration,
    CityTier,
    CityTierAchieved { tier: u8 },
    TradeOffer,
    Reembark,
    Combat,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BulletinItem {
    pub recipient: Option<u8>,
    pub id: u32,
    pub kind: BulletinKind,
    pub title: String,
    pub message: String,
    pub day: u32,
    //横幅出现与玩家确认是两个独立状态，分别按玩家编号记录。
    pub shown_to: crate::PlayerSet,
    pub continued_from: Option<u32>,
    pub(crate) town_letter: Option<crate::campaigns_town::TownLetter>,
    pub(crate) forest_letter: Option<Box<crate::campaigns_raids::forest::Letter>>,
    pub handled_by: crate::PlayerSet,
    pub ref_id: Option<u32>,
    pub choices: Vec<String>,
    pub resolved: bool,
    #[serde(default)]
    pub portrait_path: Option<String>,
    //仅用于定位实际来袭队伍，不作为玩家看到的波次。
    #[serde(default)]
    pub raid_wave: Option<u32>,
    #[serde(default)]
    pub speaker_name: Option<String>,
    #[serde(default)]
    pub focus_pos: Option<[f32; 3]>,
    pub zoom_to_citizen: Option<u32>,
    pub expires_at: Option<f32>,
    #[serde(default)]
    pub quest_id: Option<u32>,
}

use std::collections::{BTreeMap, BTreeSet};
use serde::{Deserialize, Serialize};
use crate::{error::{AssetError, Result}, i18n as lang, manifest::ModRegistry, vfs::ModVfs};
use super::{VanillaData, jobs::JobCatalog, kingdoms::Outfit};

//前五个网络编号留给内置居民与构装体，扩展按双方校验过的定义顺序编号。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum CitizenRace {
    #[default]
    Human,
    Rabbit,
    Orc,
    Goblin,
    Construct,
    Custom(u8),
}

const BUILTINS: [&str; 5] = ["human", "rabbit", "orc", "goblin", "construct"];

impl CitizenRace {
    //与居民快照和再出发队伍共用单字节编号。
    pub fn index(self) -> u8 {
        match self {
            Self::Human => 0, Self::Rabbit => 1, Self::Orc => 2, Self::Goblin => 3,
            Self::Construct => 4, Self::Custom(slot) => slot + 5,
        }
    }

    //载入前已比对目录，玩家提交的编号另由 playable 校验。
    pub fn from_index(index: u8) -> Self {
        match index {
            0 => Self::Human, 1 => Self::Rabbit, 2 => Self::Orc, 3 => Self::Goblin,
            4 => Self::Construct, n => Self::Custom(n - 5),
        }
    }

    //单一女性外观的种族在名册和移民生成时使用同一规则。
    pub fn female_only(self, data: &VanillaData) -> bool {
        matches!(self, Self::Custom(i) if data.races.defs[i as usize].female_only)
    }

    //获取当前语言的种族名。
    pub fn label(self, data: &VanillaData) -> &str {
        match self {
            Self::Human => lang::tr("sim.entity.human"),
            Self::Rabbit => lang::tr("sim.entity.rabbitfolk"),
            Self::Orc => lang::tr("sim.entity.orc"),
            Self::Goblin => lang::tr("sim.entity.goblin"),
            Self::Construct => lang::tr("sim.entity.stone_assistant"),
            Self::Custom(i) => lang::label(&data.races.defs[i as usize].name),
        }
    }

    //创建名册和移民时，根据种族定义计算初始属性；原生补丁只在有绑定时参与。
    pub fn attributes(self, resources: &crate::defs::ResourceCatalog, values: [u8; 3]) -> [u8; 3] {
        use crate::native::{Point::CitizenAttribute, abi::Call};
        let Some(data) = &resources.vanilla else { return values };
        let result = data.races.adjust(self, values);
        if resources.native.hooks(CitizenAttribute).is_empty() { return result; }
        let key = self.id(data);
        std::array::from_fn(|n| {
            let mut call = Call::new(key, f64::from(result[n]));
            call.args[0] = n as f64;
            resources.native.numeric(CitizenAttribute, call, key, |v| v).round().clamp(1.0, 6.0) as u8
        })
    }

    //跨包查询使用完整标识。
    pub fn id(self, data: &VanillaData) -> &str {
        match self {
            Self::Custom(i) => &data.races.defs[i as usize].id,
            _ => BUILTINS[self.index() as usize],
        }
    }
}

//模型沿用双足骨架的矩阵坐标，服装可按职业替换。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    pub id: String,
    pub name: String,
    pub bodies: Vec<String>,
    pub outfits: BTreeMap<String, Outfit>,
    pub scale: f32,
    #[serde(default)] pub female_only: bool,
    #[serde(default)] pub attributes: [i8; 3],
    #[serde(default)] pub exclusive_jobs: BTreeSet<String>,
    #[serde(default)] pub allowed_jobs: BTreeSet<String>,
}

//按命名空间登记种族，编译职业归属关系。
#[derive(Debug, Clone, Default, Serialize)]
pub struct Catalog {
    pub defs: Vec<Definition>,
    exclusive: BTreeMap<String, BTreeSet<u8>>,
}

impl Catalog {
    //王国、来访者、组件和技能共享同一套标识。
    pub fn resolve(&self, id: &str) -> Option<CitizenRace> {
        if let Some(i) = BUILTINS[..4].iter().position(|s| *s == id) {
            return Some(CitizenRace::from_index(i as u8));
        }
        self.defs.iter().position(|d| d.id == id).map(|i| CitizenRace::Custom(i as u8))
    }

    //从网络或名册读取时排除构装体与未注册编号。
    pub fn playable(&self, race: CitizenRace) -> bool {
        match race {
            CitizenRace::Construct => false,
            CitizenRace::Custom(i) => (i as usize) < self.defs.len(),
            _ => true,
        }
    }

    //列出开局和居民界面可用的全部种族。
    pub fn choices(&self) -> impl Iterator<Item = CitizenRace> {
        (0..4).map(CitizenRace::from_index)
            .chain((0..self.defs.len() as u8).map(CitizenRace::Custom))
    }

    //仅在生成居民时结算天赋，同一个居民再出发不会重复叠加。
    fn adjust(&self, race: CitizenRace, values: [u8; 3]) -> [u8; 3] {
        let CitizenRace::Custom(i) = race else { return values };
        let delta = self.defs[i as usize].attributes;
        std::array::from_fn(|n| values[n].saturating_add_signed(delta[n]).clamp(1, 6))
    }

    //专属职业跟随居民本身，王国仍可进一步限制。
    pub fn allows(&self, race: CitizenRace, job: &str) -> bool {
        if self.exclusive.get(job).is_some_and(|ids| !ids.contains(&race.index())) { return false; }
        if let CitizenRace::Custom(i) = race {
            let jobs = &self.defs[i as usize].allowed_jobs;
            return jobs.is_empty() || jobs.contains(job);
        }
        true
    }
}

//先加载所有职业和种族，再解析王国引用。
pub(super) fn load(vfs: &ModVfs, registry: &ModRegistry, jobs: &JobCatalog) -> Result<Catalog> {
    let mut catalog = Catalog::default();
    let worker = "stonehearth:jobs:worker";
    for package in registry.summaries() {
        let Some(path) = &package.race_defs else { continue };
        for d in registry.definition::<Vec<Definition>>(vfs, path)? {
            let invalid = |value: &str| AssetError::Definition(lang::trf("assets.race.invalid",
                &[format_args!("{path}"), format_args!("{}", d.id), format_args!("{value}")]));
            if !d.id.strip_prefix(&format!("{}:races:", package.namespace)).is_some_and(|s| !s.trim().is_empty())
                || catalog.resolve(&d.id).is_some() || catalog.defs.len() >= 251 || d.name.trim().is_empty()
                || d.bodies.is_empty() || d.bodies.len() > 9 || !d.scale.is_finite() || d.scale <= 0.0
                || !d.outfits.contains_key(worker) || (!d.allowed_jobs.is_empty() && !d.allowed_jobs.contains(worker)) {
                return Err(invalid("id / name / bodies / scale / worker"));
            }
            for job in d.outfits.keys().chain(&d.allowed_jobs).chain(&d.exclusive_jobs) {
                if !jobs.by_kingdom.iter().any(|m| m.contains_key(job)) { return Err(invalid(job)); }
            }
            for job in &d.exclusive_jobs {
                if !job.starts_with(&format!("{}:jobs:", package.namespace))
                    || !d.allowed_jobs.is_empty() && !d.allowed_jobs.contains(job) { return Err(invalid(job)); }
                catalog.exclusive.entry(job.clone()).or_default().insert(5 + catalog.defs.len() as u8);
            }
            for path in d.bodies.iter().chain(d.outfits.values().flat_map(|o|
                std::iter::once(&o.body).chain(&o.female).chain(&o.helmet))) {
                if !path.ends_with(".qb") || !vfs.contains_file(path) { return Err(invalid(path)); }
            }
            catalog.defs.push(d);
        }
    }
    Ok(catalog)
}

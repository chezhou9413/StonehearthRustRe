use crate::{GameWorld, JobId, embark::TraitId};
use sh_assets::defs::ResourceCatalog;

//特质只在居民入城或定义变化时合并，移动、换岗与心情结算直接读取结果。
#[derive(Debug, Clone)]
pub struct TraitEffects {
    pub(crate) baseline: f32,
    pub(crate) pressure: f32,
    pub(crate) speed: f32,
    pub(crate) carrying: f32,
    pub(crate) hothead: bool,
    pub(crate) companion: Option<sh_assets::defs::ResourceId>,
    pub(crate) jokester: bool,
    pub(crate) social_loss: f32,
    pub(crate) watch_lights: bool,
    preferred_jobs: Vec<JobId>,
}

impl Default for TraitEffects {
    //无特质的居民保持原本的速度与心情曲线。
    fn default() -> Self {
        Self { baseline: 0.0, pressure: 1.0, speed: 1.0, carrying: 1.0, hothead: false, companion: None,
            jokester: false, social_loss: 0.0, watch_lights: false, preferred_jobs: Vec::new() }
    }
}

impl TraitEffects {
    //名册的内置特质和扩展特质共同引用合并后的定义。
    pub fn collect(resources: &ResourceCatalog, traits: &[TraitId], extra: &[String]) -> Self {
        let mut effects = Self::default();
        let Some(data) = resources.vanilla.as_ref() else { return effects };
        let mut pressure = 0.0;
        for uri in traits.iter().map(|t| t.uri()).chain(extra.iter().map(String::as_str)) {
            effects.hothead |= uri == sh_assets::vanilla::jobs::HotheadRules::TRAIT;
            let Some(def) = data.traits_thoughts.get_trait(uri) else { continue };
            if let Some(key) = &def.companion { effects.companion = resources.find(key); }
            effects.jokester |= def.jokester;
            effects.social_loss += def.social_loss;
            effects.watch_lights |= def.watch_lights;
            effects.baseline += def.baseline_happiness_add;
            pressure += def.pressure_add;
            effects.speed *= def.speed_multiplier;
            effects.carrying *= def.speed_modifier;
            if let Some(alias) = def.passion_job.as_deref()
                && let Some(job) = JobId::by_alias(resources, alias) {
                effects.preferred_jobs.push(job);
            }
        }
        if pressure != 0.0 { effects.pressure = pressure; }
        effects
    }

    //复职与首次就职使用相同的职业偏好。
    pub(crate) fn prefers(&self, job: JobId) -> bool {
        self.preferred_jobs.contains(&job)
    }
}

//居民出生时决定的个人修正，换职业、读档及再出发时保留。
#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct AttributeRolls {
    pub(crate) diligence: u8,
    pub(crate) curiosity: u8,
    pub(crate) inventiveness: u8,
    pub(crate) muscle: u8,
    pub(crate) speed: u8,
    stamina: u8,
    pub(crate) courage: u8,
    pub(crate) willpower: u8,
    pub(crate) compassion: u8,
}

impl GameWorld {
    //按 base_human 的独立区间抽取，移速修正从零起算。
    pub(crate) fn roll_attributes(&mut self) -> AttributeRolls {
        let mut roll = || (self.next_rand_u32() % 9 + 1) as u8;
        AttributeRolls {
            diligence: roll(),
            curiosity: roll(),
            inventiveness: roll(),
            muscle: roll(),
            stamina: roll(),
            courage: roll(),
            willpower: roll(),
            compassion: roll(),
            speed: (self.next_rand_u32() % 6) as u8,
        }
    }
}

impl AttributeRolls {
    //职业耐力随当前等级变化，个人初始数值始终保留。
    pub(crate) fn stamina(self, body: u8, bonus: f32) -> f32 {
        body as f32 * 10.0 + self.stamina as f32 + bonus
    }
}

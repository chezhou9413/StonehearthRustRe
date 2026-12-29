use sh_assets::i18n as lang;
use serde::{Deserialize, Serialize};
use sh_assets::defs::{ResourceCatalog, ResourceId};

use super::{SubjectMemory, TalkSubject};
use crate::{Citizen, GameWorld, JobId};

//偏好分三组，挚爱和喜欢在交谈中都表示赞同。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Preference { Love, Like, Dislike }

impl Preference {
    //由抽取时的顺序决定分组，界面重排不改变偏好。
    fn at(slot: usize) -> Self {
        match slot {
            0..=1 => Self::Love,
            2..=7 => Self::Like,
            _ => Self::Dislike,
        }
    }

    //谈话时把偏好转成赞成或反对。
    pub(crate) fn sentiment(self) -> i8 {
        if self == Self::Dislike { -1 } else { 1 }
    }
}

//前三组依次保留两件挚爱、六件喜欢和四件厌恶的具体物品。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ItemPreferences {
    items: Vec<ResourceId>,
    revealed_mask: u16,
    pub(crate) subjects: Vec<SubjectMemory>,
    pub effective_appeal: f32,
    pub(crate) admired: Option<ResourceId>,
    pub(crate) appeal_elapsed: f32,
    pub(crate) appeal_cooldown: f32,
    //靠近偏好物触发的临时效果：物品编号与剩余游戏小时，归零自动移除。
    #[serde(default)]
    pub(crate) affinity: Vec<(ResourceId, f32)>,
}

impl ItemPreferences {
    //客机面板和对话气泡只读物品偏好及环境感受，往期谈资和采样时钟留在模拟端。
    pub fn for_display(&self) -> Self {
        Self { items: self.items.clone(), revealed_mask: self.revealed_mask,
            effective_appeal: self.effective_appeal, affinity: self.affinity.clone(), ..Self::default() }
    }

    //居民与旅客共用感受变化速率，按编号把采样错开到定义的浮动时间内。
    pub(crate) fn update_appeal(&mut self, rules: &sh_assets::vanilla::appeal::AppealRules,
                                id: u32, target: f32, hours: f32) -> bool {
        self.appeal_elapsed += hours;
        let [base, extra] = rules.update_hours;
        let slots = (extra * 60.0).round().max(1.0);
        let interval = base + (id as f32 % (slots + 1.0)) * extra / slots;
        if self.appeal_elapsed < interval { return false; }
        self.effective_appeal += (target - self.effective_appeal) * (self.appeal_elapsed * rules.adjustment).min(1.0);
        self.appeal_elapsed = 0.0;
        true
    }

    //跨城保留偏好顺序和已揭晓的槽位。原城谈话、正在欣赏的家具及冷却时间留在原城。
    pub(crate) fn for_journey(&self, resources: &ResourceCatalog) -> (Self, Vec<String>) {
        let uris = self.items.iter().map(|&id| resources.get(id).uri.clone()).collect();
        (Self { revealed_mask: self.revealed_mask, ..Self::default() }, uris)
    }

    //按当前内容目录一次性解析，不能跳过缺失项，否则后续物品会落到不同的喜好组。
    pub(crate) fn arrive(&mut self, resources: &ResourceCatalog, uris: &[String]) -> Result<(), String> {
        if uris.len().max(self.items.len()) > 12 { return Err(lang::tr("sim.survival.more_than_items_preference").into()); }
        let items = if uris.is_empty() {
            if self.items.iter().any(|id| id.0 as usize >= resources.len()) {
                return Err(lang::tr("sim.survival.preferred_item_number_current_directory").into());
            }
            std::mem::take(&mut self.items)
        } else {
            uris.iter().map(|uri| resources.find(uri).ok_or_else(|| lang::trf("sim.survival.preferred_items_found", &[format_args!("{uri}")])))
                .collect::<Result<Vec<_>, _>>()?
        };
        *self = Self { items, revealed_mask: self.revealed_mask, ..Self::default() };
        Ok(())
    }

    //从可选物品中不重复抽取，先揭晓净值最低的两件喜欢物品。
    pub(crate) fn generate(resources: &ResourceCatalog, mut seed: u32) -> Self {
        let mut pool: Vec<_> = resources.items.iter().filter(|item| item.meta.likeable).map(|item| item.id).collect();
        let mut prefs = Self::default();
        for _ in 0..pool.len().min(12) {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let index = ((u64::from(seed) * pool.len() as u64) >> 32) as usize;
            prefs.items.push(pool.swap_remove(index));
        }
        let mut likes: Vec<_> = (2..prefs.items.len().min(8)).collect();
        likes.sort_by_key(|&i| resources.get(prefs.items[i]).meta.net_worth_gold);
        for i in likes.into_iter().take(2) { prefs.revealed_mask |= 1 << i; }
        if resources.modifiers.affinity.is_some_and(|cfg| cfg.reveal_dislikes) {
            prefs.revealed_mask |= 0x0f00;
        }
        prefs
    }

    //面板只得到已揭晓物品的编号，未知项保留各自的槽位。
    pub fn group(&self, group: Preference) -> impl Iterator<Item = Option<ResourceId>> + '_ {
        self.items.iter().enumerate().filter(move |(i, _)| Preference::at(*i) == group)
            .map(|(i, &id)| (self.revealed_mask & (1 << i) != 0).then_some(id))
    }

    //揭晓的物品成为持续有效的谈资。
    pub(crate) fn opinions(&self) -> impl Iterator<Item = (TalkSubject, i8)> + '_ {
        self.items.iter().enumerate().filter(|(i, _)| self.revealed_mask & (1 << i) != 0)
            .map(|(i, &id)| (TalkSubject::Item(id), Preference::at(i).sentiment()))
    }

    //按物品编号匹配，避免同一材质的物品都被误认为喜欢或厌恶。
    pub fn item_preference(&self, id: ResourceId) -> Option<Preference> {
        self.items.iter().position(|item| *item == id).map(Preference::at)
    }

    //再次靠近同种物品只把效果续满设定时长，不叠出第二份。
    pub(crate) fn touch_affinity(&mut self, id: ResourceId, hours: f32) {
        if let Some(entry) = self.affinity.iter_mut().find(|(item, _)| *item == id) {
            entry.1 = hours;
        } else {
            self.affinity.push((id, hours));
        }
    }

    //按流逝的游戏小时扣减，用尽的条目自动移除。
    pub(crate) fn tick_affinity(&mut self, hours: f32) {
        if self.affinity.is_empty() || hours <= 0.0 { return; }
        self.affinity.retain_mut(|(_, left)| { *left -= hours; *left > 0.0 });
    }

    //面板与状态行展示仍在生效的偏好效果：物品、偏好档次与剩余游戏小时。
    pub fn active_affinity(&self) -> impl Iterator<Item = (ResourceId, Preference, f32)> + '_ {
        self.affinity.iter().filter_map(move |&(id, hours)| {
            if hours <= 0.0 { return None; }
            self.item_preference(id).map(|pref| (id, pref, hours))
        })
    }

    //同一类型只保留一份计时，不同类型的加成相加。
    fn affinity_sum(&self, values: [f32; 3]) -> f32 {
        self.active_affinity().map(|(_, pref, _)| match pref {
            Preference::Like => values[0],
            Preference::Love => values[1],
            Preference::Dislike => values[2],
        }).sum()
    }

    //看见物品或听同伴提起时揭晓对应槽位。
    pub(crate) fn discover(&mut self, id: ResourceId) -> Option<Preference> {
        let i = self.items.iter().position(|item| *item == id)?;
        self.revealed_mask |= 1 << i;
        Some(Preference::at(i))
    }

    //态度保持不变时沿用上次的表达方式，改变观点后才重新选择。
    pub(crate) fn remember(&mut self, subject: TalkSubject, sentiment: i8, now: f32) -> &mut SubjectMemory {
        if let Some(index) = self.subjects.iter().position(|s| s.subject == subject) {
            let previous = &mut self.subjects[index];
            if previous.sentiment != sentiment {
                previous.sentiment = sentiment;
                previous.emote = None;
            }
            previous.last_time = now;
            return previous;
        }
        self.subjects.push(SubjectMemory { subject, sentiment, emote: None, last_time: now });
        self.subjects.last_mut().unwrap()
    }
}

impl GameWorld {
    //按城镇保存已经开设过的工坊，最后一位工匠转职或离开后仍保留配方见闻。
    pub(crate) fn remember_workshops(&mut self, owner: u8, jobs: impl IntoIterator<Item = JobId>) {
        let mut changed = false;
        for job in jobs {
            if job.is_crafter(&self.resources) { changed |= self.town_mut(owner).known_crafters.insert(job); }
        }
        if changed { self.refresh_recipe_preferences(owner); }
    }

    //只查居民未揭晓的偏好。配方主产物决定见闻，副产物和未传授的配方不能提前揭晓。
    fn known_preference_mask(&self, owner: u8, preferences: &ItemPreferences) -> u16 {
        let mut mask = preferences.revealed_mask;
        let known = &self.town(owner).known_crafters;
        if known.is_empty() { return mask; }
        for (index, &id) in preferences.items.iter().enumerate() {
            let bit = 1u16 << index;
            if mask & bit != 0 { continue; }
            if self.workshop_producers(owner, id).any(|recipe| {
                known.contains(recipe.job) && recipe.primary_item() == id
            }) {
                mask |= bit;
            }
        }
        mask
    }

    //新居民和外派归来者从本城补齐已经揭晓的偏好，远征老手也带来曾经从事的手艺。
    pub(crate) fn introduce_crafter(&mut self, c: &mut crate::Citizen) {
        //带职入城的氏族盟友和远征老手不经过转职流程，仍会传授魔像组件配方。
        if c.job == JobId::Geomancer { self.unlock_geomancer_helper_recipes(c.owner); }
        let jobs = JobId::crafters(&self.resources).filter(|&job| c.highest_level_for(job) > 0);
        self.remember_workshops(c.owner, jobs);
        c.preferences.revealed_mask = self.known_preference_mask(c.owner, &c.preferences);
    }

    //只在开设工坊、传授配方或更换目录时更新本城居民。
    pub(crate) fn refresh_recipe_preferences(&mut self, owner: u8) {
        for i in 0..self.citizens.len() {
            let c = &self.citizens[i];
            if c.owner != owner { continue; }
            let mask = self.known_preference_mask(owner, &c.preferences);
            self.citizens[i].preferences.revealed_mask = mask;
        }
    }

    //错峰扫描居民附近已经摆好建成的家具、建筑，贴近偏好物就把对应效果续满设定时长。
    //只认摆出来的家具建筑，掉在地上的物品和未完工的蓝图都不算。
    //同一件家具的派系/材质变体（同名或编号末两段相同）视为同一种。
    pub(crate) fn refresh_preference_affinity(&mut self, i: usize) {
        let Some(cfg) = self.resources.modifiers.affinity else { return };
        if self.citizens[i].preferences.items.is_empty() { return; }
        let eye = self.citizens[i].pos + glam::Vec3::Y * 2.0;
        let radius = cfg.radius;
        let radius_sq = radius * radius;
        let mut hits: Vec<ResourceId> = Vec::new();
        {
            let grid = &self.spatial;
            let prefs = &self.citizens[i].preferences;
            let fixtures = grid.appeal_furniture == Some((grid.layout.furniture, self.furniture.len()));
            for f in super::nearby(&grid.furniture, fixtures, &self.furniture, eye, radius) {
                if !f.built || f.pos.distance_squared(eye) > radius_sq { continue; }
                let Some(id) = self.resources.find(&f.uri) else { continue };
                let matched = prefs.items.iter().copied()
                    .find(|&pid| pid == id || cfg.variants && same_preference_kind(&self.resources, pid, id));
                if let Some(pid) = matched && !hits.contains(&pid) { hits.push(pid); }
            }
        }
        let prefs = &mut self.citizens[i].preferences;
        for id in hits { prefs.touch_affinity(id, cfg.hours); }
    }
}

impl Citizen {
    //战斗职业把附近偏好换算为伤害与治疗倍率。
    pub fn preference_combat_multiplier(&self, resources: &ResourceCatalog) -> f32 {
        if !self.job.is_combat() { return 1.0; }
        resources.modifiers.affinity.map_or(1.0, |cfg| (1.0 + self.preferences.affinity_sum(cfg.combat)).max(0.05))
    }

    //生产职业把附近偏好换算为工速加成。
    pub fn preference_work_bonus(&self, resources: &ResourceCatalog) -> f32 {
        if self.job.is_combat() { return 0.0; }
        resources.modifiers.affinity.map_or(0.0, |cfg| self.preferences.affinity_sum(cfg.work))
    }
}

//判断摆在旁边的物品是不是居民偏好的那一种：先看精确编号，再看同名或编号末两段相同的分组变体。
fn same_preference_kind(resources: &ResourceCatalog, preferred: ResourceId, placed: ResourceId) -> bool {
    if preferred == placed { return true; }
    let a = resources.get(preferred);
    let b = resources.get(placed);
    if !a.display_name.trim().is_empty() && a.display_name == b.display_name { return true; }
    a.uri.rsplit(':').take(2).eq(b.uri.rsplit(':').take(2))
}

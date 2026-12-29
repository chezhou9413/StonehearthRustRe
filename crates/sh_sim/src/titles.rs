use crate::{Citizen, GameWorld, mod_components::key};
use serde::{Deserialize, Serialize};
use sh_assets::{components::Kind, titles::{Rank, Table}};
use std::collections::BTreeMap;

mod durations;

//手动选定后保留称号类别，晋阶时显示该类别的新称号。
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub enum Choice {
    #[default] Latest,
    Highest,
    Hidden,
    Fixed(String),
}

//只保存实际发生的统计，不为每个居民预建全套计数器。
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Record {
    pub counts: BTreeMap<String, u32>,
    pub choice: Choice,
    #[serde(default)]
    manual: bool,
    latest: Option<String>,
}

impl Record {
    //接收快照或远征人员时，统计和手动选择都必须能在定义表中找到。
    pub(crate) fn valid(&self, table: &Table) -> bool {
        self.counts.iter().all(|(s, n)| *n > 0 && table.contains_key(s))
            && self.latest.as_ref().is_none_or(|s| self.rank(table, s).is_some())
            && !matches!(&self.choice, Choice::Fixed(s) if self.rank(table, s).is_none())
    }

    //只有跨过新门槛才改变最新称号。
    fn credit(&mut self, table: &Table, stat: &str, amount: u32) {
        let value = if let Some(v) = self.counts.get_mut(stat) { v }
            else { self.counts.entry(stat.to_owned()).or_default() };
        let previous = *value;
        *value = previous.saturating_add(amount);
        if table[stat].achieved(*value).is_some_and(|rank| previous < rank.required) {
            self.latest = Some(stat.to_owned());
        }
    }

    //称号表以外的进度不参与当前世界的展示。
    pub fn rank<'a>(&self, table: &'a Table, stat: &str) -> Option<&'a Rank> {
        table.get(stat)?.achieved(*self.counts.get(stat)?)
    }

    //称号选择不影响累计声望。
    pub fn displayed<'a>(&self, table: &'a Table) -> Option<&'a Rank> {
        match &self.choice {
            Choice::Hidden => None,
            Choice::Latest => self.rank(table, self.latest.as_ref()?),
            Choice::Fixed(stat) => self.rank(table, stat),
            Choice::Highest => self.counts.keys().filter_map(|s| self.rank(table, s)).max_by_key(|r| r.renown),
        }
    }
}

impl GameWorld {
    //实物编号和居民编号独立，不能传给另一类称号。
    pub(crate) fn valid_title_record(&self, id: u64, r: &Record) -> bool {
        let target = (id >> 32) as u32;
        if target == Kind::Citizen as u32 { r.valid(&self.resources.titles.population) }
        else { target == Kind::Object as u32 && r.valid(&self.resources.titles.equipment) }
    }

    //离开旧地图后重新分配装备编号，避免与新地图上已有的物品重号。
    pub(crate) fn restore_titles(&mut self, i: usize, resident: Option<Record>, items: BTreeMap<usize, Record>) {
        let who = self.citizens[i].id;
        if let Some(r) = resident.filter(|r| r.valid(&self.resources.titles.population)) {
            self.mod_state.components.honors.insert(key(Kind::Citizen, who), r);
        }
        for (slot, r) in items {
            if self.citizens[i].gear.slots.get(slot).is_none_or(Option::is_none)
                || !r.valid(&self.resources.titles.equipment) { continue; }
            let id = self.alloc_entity_id();
            self.citizens[i].gear.slots[slot].as_mut().unwrap().component_id = std::num::NonZeroU32::new(id);
            self.mod_state.components.honors.insert(key(Kind::Object, id), r);
        }
        self.record_stat(i, "totals/reembarks", 1);
        self.update_level_stat(i);
    }

    //原生扩展只可提交已声明的计数，不能直接指定等级或声望。
    pub fn credit_title(&mut self, owner: u8, actor: u32, stat: &str, amount: u32) -> bool {
        if amount == 0 || !self.resources.titles.population.contains_key(stat) { return false; }
        let Some(i) = self.citizen_index_if(actor, |c| c.owner == owner && c.golem.is_none())
            else { return false };
        self.record_stat(i, stat, amount);
        true
    }

    //读取共享世界中已结算的居民或装备履历。
    pub fn title_record(&self, kind: Kind, id: u32) -> Option<&Record> {
        self.mod_state.components.honors.get(&key(kind, id))
    }

    //性格调整按每项最高称号分别取整。
    pub fn renown(&self, c: &Citizen) -> u32 {
        let Some(record) = self.title_record(Kind::Citizen, c.id) else { return 0; };
        let defs = &self.resources.titles;
        let rate = defs.renown_percent.iter().find(|(uri, _)| c.has_trait_uri(uri)).map_or(100, |(_, n)| u32::from(*n));
        record.counts.keys().filter_map(|s| record.rank(&defs.population, s))
            .map(|rank| (rank.renown * rate + 50) / 100).sum()
    }

    //服务端拒绝冒用他人居民或尚未获得的称号。
    pub(crate) fn choose_title(&mut self, owner: u8, id: u32, choice: Choice) {
        if self.resources.titles.population.is_empty()
            || !self.citizens.by_id(id).is_some_and(|c| c.owner == owner) { return; }
        let k = key(Kind::Citizen, id);
        let store = &mut self.mod_state.components;
        if let Choice::Fixed(stat) = &choice
            && store.honors.get(&k).and_then(|r| r.rank(&self.resources.titles.population, stat)).is_none() { return; }
        let record = store.honors.entry(k).or_default();
        record.choice = choice;
        record.manual = true;
        store.revision = store.revision.wrapping_add(1);
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //工作完成后才计数，换目标和取消操作没有奖励。
    pub(crate) fn record_stat(&mut self, i: usize, stat: &str, amount: u32) {
        let table = &self.resources.titles.population;
        if amount == 0 || !table.contains_key(stat) || self.citizens[i].golem.is_some() { return; }
        let owner = self.citizens[i].owner;
        let prefs = self.town(owner).preferences;
        let ace = self.ace_enabled();
        let store = &mut self.mod_state.components;
        let record = store.honors.entry(key(Kind::Citizen, self.citizens[i].id)).or_default();
        if ace && !record.manual {
            record.choice = if prefs.auto_select_new_titles {
                if prefs.highest_renown { Choice::Highest } else { Choice::Latest }
            } else {
                match &record.choice {
                    Choice::Latest => record.latest.clone().map(Choice::Fixed).unwrap_or(Choice::Hidden),
                    Choice::Highest => record.counts.keys().filter_map(|s| record.rank(table, s).map(|r| (r.renown, s)))
                        .max_by_key(|(renown, _)| *renown).map(|(_, s)| Choice::Fixed(s.clone())).unwrap_or(Choice::Hidden),
                    _ => record.choice.clone(),
                }
            };
        }
        let previous = record.counts.get(stat).copied().unwrap_or(0);
        record.credit(table, stat, amount);
        let rank = record.rank(table, stat).filter(|r| previous < r.required);
        store.revision = store.revision.wrapping_add(1);
        if ace && prefs.show_new_title_notification && let Some(rank) = rank
            && rank.renown >= prefs.new_title_notification_threshold {
            let title = format!("{} · {}", self.citizens[i].name, sh_assets::i18n::resolve_text(&rank.name));
            self.push_bulletin_for(owner, crate::ecology::BulletinKind::Info,
                sh_assets::i18n::tr("ace_title").into(), title, None, Vec::new());
            self.bulletins[0].zoom_to_citizen = Some(self.citizens[i].id);
            if let Some(seconds) = self.resources.modifiers.title_notice_seconds {
                self.bulletins[0].expires_at = Some(self.sim_time + f32::from(seconds));
            }
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //等级由当前职业历史决定，转职再转回不会重复记账。
    pub(crate) fn update_level_stat(&mut self, i: usize) {
        let c = &self.citizens[i];
        let previous = self.title_record(Kind::Citizen, c.id).and_then(|r| r.counts.get("totals/levels")).copied().unwrap_or(0);
        self.record_stat(i, "totals/levels", c.total_job_levels().saturating_sub(previous));
    }

    //击杀按整件装备记账，脱下、入库和转交时继续沿用实物编号。
    pub(crate) fn record_victory(&mut self, i: usize, enemy: &str) {
        let res = self.resources.clone();
        let defs = &res.titles;
        if defs.population.is_empty() && defs.equipment.is_empty() { return; }
        let family = enemy.split_once('/').and_then(|(family, _)| defs.enemies.get(family));
        let stats = std::iter::once("totals/kills").chain(family.into_iter().chain(defs.enemies.get(enemy))
            .flatten().map(String::as_str));
        for stat in stats.clone() { self.record_stat(i, stat, 1); }
        if defs.equipment.is_empty() { return; }
        for slot in 0..self.citizens[i].gear.slots.len() {
            let Some(gear) = &self.citizens[i].gear.slots[slot] else { continue };
            let id = if let Some(id) = gear.component_id { id } else {
                let new = std::num::NonZeroU32::new(self.alloc_entity_id()).unwrap();
                self.citizens[i].gear.slots[slot].as_mut().unwrap().component_id = Some(new);
                new
            };
            let store = &mut self.mod_state.components;
            let title = store.honors.entry(key(Kind::Object, id.get())).or_default();
            for stat in stats.clone().filter(|s| defs.equipment.contains_key(*s)) {
                title.credit(&defs.equipment, stat, 1);
            }
            store.revision = store.revision.wrapping_add(1);
        }
    }
}

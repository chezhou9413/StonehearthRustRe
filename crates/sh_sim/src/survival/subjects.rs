use sh_assets::i18n::{self as lang, ExpectText as _};
use serde::{Deserialize, Serialize};
use sh_assets::defs::{ResourceCatalog, ResourceId};

use crate::{CritterKind, GameWorld, WeatherKind};

use crate::calendar::SIM_SECONDS_PER_HOUR;

//物品、宠物和天气沿用已有的目录编号，其他话题由独立模型表示。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TalkSubject {
    Item(ResourceId),
    Animal(CritterKind),
    Weather(WeatherKind),
    Building,
    Mining,
    Town,
    Darkness,
    Death,
    Cult,
    RabbitStatue,
    Hestia(u16),
}

impl TalkSubject {
    //从特质指定的实体别名解析固定话题。
    fn from_uri(uri: &str, resources: &ResourceCatalog) -> Option<Self> {
        if let Some(name) = uri.strip_prefix("stonehearth:subjects:weather:") {
            return WeatherKind::ALL.into_iter()
                .find(|w| w.i18n_key().trim_start_matches("weather.") == name)
                .map(Self::Weather);
        }
        if uri == "stonehearth:subjects:cult" { return Some(Self::Cult); }
        resources.find(uri).map(Self::Item)
    }

    //任务栏与交谈对象共用同一个话题名称。
    pub fn label(self, resources: &ResourceCatalog) -> &str {
        match self {
            Self::Item(id) | Self::Animal(CritterKind::ShopPet(id, _)) => &resources.get(id).display_name,
            Self::Animal(kind) => kind.label(),
            Self::Weather(kind) => kind.label(),
            Self::Building => lang::tr("sim.survival.building_house"),
            Self::Mining => lang::tr("sim.survival.mining"),
            Self::Town => lang::tr("sim.survival.recent_developments_towns"),
            Self::Darkness => lang::tr("sim.survival.dark"),
            Self::Death => lang::tr("sim.survival.lost_companion"),
            Self::Cult => lang::tr("sim.survival.rabbit_faith"),
            Self::RabbitStatue => lang::tr("sim.survival.rabbit_statue"),
            Self::Hestia(index) => &resources.vanilla.as_ref().expect_text("sim.survival.subject_needs_visit_definition").hestia.subjects[index as usize].name,
        }
    }
}

impl GameWorld {
    //固定态度跟随当前特质与宠物归属，同一种话题不会因为多个来源重复抽取。
    fn permanent_views(&self, i: usize) -> Vec<(TalkSubject, i8)> {
        let c = &self.citizens[i];
        let mut views: Vec<_> = c.preferences.opinions().collect();
        if let Some(vanilla) = &self.resources.vanilla {
            for uri in c.traits.iter().map(|t| t.uri()).chain(c.extra_traits.iter().map(String::as_str)) {
                let Some(def) = vanilla.traits_thoughts.get_trait(uri) else { continue };
                for (key, sentiment) in &def.fixed_subjects {
                    if let Some(subject) = TalkSubject::from_uri(key, &self.resources) {
                        views.push((subject, *sentiment));
                    }
                }
            }
        }
        for pet in self.wild_critters.iter().filter(|p| p.pet_of == Some(c.id)) {
            let subject = match pet.kind {
                CritterKind::ShopPet(id, _) => TalkSubject::Item(id),
                kind => TalkSubject::Animal(kind),
            };
            views.push((subject, 1));
        }
        views
    }

    //保留兔子雕像作为完全没有活跃话题时的默认选项。
    pub(crate) fn choose_subject(&mut self, i: usize) -> TalkSubject {
        let mut active: Vec<_> = self.citizens[i].preferences.subjects.iter()
            .filter(|m| self.sim_time - m.last_time <= self.resources.social_rules().memory_hours * SIM_SECONDS_PER_HOUR)
            .map(|m| m.subject).collect();
        for (subject, _) in self.permanent_views(i) {
            if !active.contains(&subject) { active.push(subject); }
        }
        if active.is_empty() {
            return self.resources.find("stonehearth:rabbit:statue").map_or(TalkSubject::RabbitStatue, TalkSubject::Item);
        }
        active[self.next_rand_u32() as usize % active.len()]
    }

    //工作或环境反复触发时只刷新活跃时间，避免每砌一块砖就重抽心情。
    pub(crate) fn encounter_subject(&mut self, i: usize, subject: TalkSubject) {
        if let Some(m) = self.citizens[i].preferences.subjects.iter_mut().find(|m| m.subject == subject)
            && self.sim_time - m.last_time <= self.resources.social_rules().memory_hours * SIM_SECONDS_PER_HOUR
        {
            m.last_time = self.sim_time;
            return;
        }
        let sentiment = self.subject_opinion(i, subject, None);
        self.citizens[i].preferences.remember(subject, sentiment, self.sim_time);
    }

    //同一话题可能同时命中物品、特质和宠物偏好。
    fn fixed_opinion(&self, i: usize, subject: TalkSubject) -> Option<i8> {
        self.permanent_views(i).into_iter().filter(|(s, _)| *s == subject)
            .map(|(_, value)| value).reduce(|a, b| a + b).map(i8::signum)
    }

    //听到陌生话题时可以沿用同伴已有的印象，无需替对方生成回应。
    pub(crate) fn known_opinion(&self, i: usize, subject: TalkSubject) -> Option<i8> {
        self.fixed_opinion(i, subject).or_else(|| {
            self.citizens[i].preferences.subjects.iter().find(|m| m.subject == subject).map(|m| m.sentiment)
        })
    }

    //居民本人有固定立场时不随谈话改变，有主见的居民也不会给中立答复。
    pub(crate) fn subject_opinion(&mut self, i: usize, subject: TalkSubject, heard: Option<i8>) -> i8 {
        if let TalkSubject::Item(id) = subject {
            self.citizens[i].preferences.discover(id);
        }
        let value = self.fixed_opinion(i, subject)
            .unwrap_or_else(|| self.initial_opinion(i, subject, heard));
        if value == 0 && self.citizens[i].has_trait_uri("stonehearth:traits:opinionated") {
            if self.next_rand_f32() < 0.5 { -1 } else { 1 }
        } else {
            value
        }
    }

    //陌生话题可沿用对方的印象，旧记忆过期后按资源包给出的概率保留原看法。
    fn initial_opinion(&mut self, i: usize, subject: TalkSubject, heard: Option<i8>) -> i8 {
        if let Some(m) = self.citizens[i].preferences.subjects.iter().find(|m| m.subject == subject).copied() {
            let rules = *self.resources.social_rules();
            if self.sim_time - m.last_time <= rules.memory_hours * SIM_SECONDS_PER_HOUR || self.next_rand_f32() < rules.stay_chance {
                return m.sentiment;
            }
            return if m.sentiment != 0 { 0 } else if self.next_rand_f32() < 0.5 { -1 } else { 1 };
        }
        heard.unwrap_or_else(|| (self.next_rand_u32() % 3) as i8 - 1)
    }
}

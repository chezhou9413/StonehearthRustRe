use glam::Vec3;
use crate::campaigns::TitanGaryStage;
use crate::campaigns_step::P_HERALD_ERDENE;
use crate::campaigns_tribute::scout_letters::Story;
use crate::quests::{ActiveQuest, QuestObjective, QuestReward};
use crate::survival::add_vanilla_thought;
use crate::{BulletinKind, GameWorld, MonsterKind, SimEvent, WeatherKind};
use super::HOUR;

//名字来自本机风暴脚本，原版脚本有二十九个称号编号，语言包只给出了前二十八个。
const NAMES: &[&str] = &[
    "Ad'rakath", "A'esh", "Agreligos", "Ahrimar", "Ahrra", "Ak'ampos", "Asak'kuul", "Azhim",
    "Babin'ahab", "Baelas", "Balahnin", "Baroaricha", "Caea-tha", "Cthaj", "Dav'geil", "Div-Eash",
    "Drekaryu", "Eblissos", "Gaderaj", "Gaedera", "Geh'rii", "Gorgnim", "Gornogtha", "Hab'yoth",
    "Hastma'en", "Ispla'storr", "Ithacharun", "Jiorcus", "Ka'henex", "Kabdytha", "Murmulthus",
    "N'cyth", "Nyar'lateva", "Nyarlijal", "Onskeli Rej", "Oriamthril", "Oztal'amon", "Rith",
    "Ruus", "Tehyra", "Ubbo-Nah", "Va'avros", "Viigtha", "Xaathym", "Xelavros", "Yhone", "Yibb'hax",
    "Zaganastur", "Zagarahab", "Rhinaax", "Wreckardo", "Mai'Ham-Boeuf", "Elyl", "Desolator",
    "Strummer", "Moondrixx", "Y'spraa", "Kracks",
];
const TITLES: &[&str] = &[
    "方块毁灭者", "不可轻慢者", "怨毒者", "万物吞噬者", "低语者", "不可知者", "湮灭者", "堕落者",
    "可憎者", "不可饶恕者", "悲惨之物", "阴险者", "灾厄", "灾星", "恶意化身", "邪恶化身", "空引用",
    "受召者", "宿敌", "球体之子", "恐惧之角", "孤树之灾", "厚脸皮", "癫狂者", "荒芜使者",
    "喧嚣与纷争之主", "方块工匠", "潜伏暗影",
];

impl GameWorld {
    //任务不依赖任何一座可破坏的营火，整个风暴只产生一个目标。
    pub(crate) fn open_titan_quest(&mut self, pos: Vec3) {
        if self.campaigns.active_quests.iter().any(|q| matches!(q.objective, QuestObjective::EndTitanstorm)) {
            return;
        }
        let name = NAMES[self.next_rand_u32() as usize % NAMES.len()];
        let title = TITLES[self.next_rand_u32() as usize % TITLES.len()];
        self.campaigns.titan.name = format!("{title} · {name}");
        let text = "让工人采集邪根，派战士摧毁腐化营火、击退爪牙和触手，都能削弱泰坦。放置结界可驱散附近的腐化生物。琥珀石巨弩蓄满后可直接削弱泰坦。";
        let bid = self.push_story_bulletin_at(BulletinKind::Alert, "泰坦风暴降临".into(), text.into(),
            "皇家先驱·埃尔德内", P_HERALD_ERDENE, None, Vec::new(), Some(pos.to_array()));
        let id = self.add_active_quest(ActiveQuest {
            id: 0, tag: "titan_gary".into(), title: "平息泰坦风暴".into(), description: text.into(),
            speaker_name: "皇家先驱·埃尔德内".into(), portrait_path: P_HERALD_ERDENE.into(),
            focus_pos: Some(pos.to_array()), objective: QuestObjective::EndTitanstorm,
            reward: QuestReward { summary: "全城欢庆，居民将长久铭记恢复安宁的这一天。".into(), ..Default::default() },
            can_abandon: false, bulletin_id: Some(bid),
        });
        if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == bid) { b.quest_id = Some(id); }
    }

    //原版泰坦在地图外演出，中心高度比旗帜低半个身高，同步更新任务与公告定位。
    pub(super) fn reveal_titan(&mut self) {
        self.campaigns.titan.spawn_at = None;
        let pos = if let Some(boss) = self.hostiles.iter().find(|h| h.kind == MonsterKind::TitanGary && h.hp > 0.0) {
            boss.pos
        } else {
            let depth = self.terrain.size_z() as f32;
            let north = self.camp_center.z < depth * 0.5;
            let pos = [self.camp_center.x, self.camp_center.y - 37.5, if north { -120.0 } else { depth + 120.0 }];
            self.spawn_raider_squad(pos, &[MonsterKind::TitanGary], 1);
            let boss = self.hostiles.last_mut().unwrap();
            boss.raiding = false;
            boss.custom_name = Some(self.campaigns.titan.name.clone());
            boss.yaw = if north { 0.0 } else { std::f32::consts::PI };
            pos
        };
        if let Some(q) = self.campaigns.active_quests.iter_mut().find(|q| matches!(q.objective, QuestObjective::EndTitanstorm)) {
            q.focus_pos = Some(pos);
            let (qid, bid) = (q.id, q.bulletin_id);
            for b in &mut self.bulletins {
                if Some(b.id) == bid || b.quest_id == Some(qid) {
                    b.focus_pos = Some(pos);
                }
            }
        }
    }

    //任务列表与详情只读同一份生命和目标计数。
    pub fn titan_progress(&self) -> String {
        if self.campaigns.titan.arriving() { return "风暴逼近，泰坦即将现身".into(); }
        if self.campaigns.titan.death_at.is_some() { return "泰坦已溃败，风暴正在消散".into(); }
        let hp = self.hostiles.iter().find(|m| m.kind == MonsterKind::TitanGary).map_or(0.0, |m| m.hp.max(0.0));
        let roots = self.campaigns.titan.roots.iter().filter(|r| self.harvest_node(r.id).is_some()).count();
        let camps = self.enemy_camps.iter().filter(|c| c.kind == crate::CampKind::TitanRift && c.alive_props() > 0).count();
        format!("泰坦 {hp:.0}/500 · 邪根 {roots} · 营火 {camps}")
    }

    //胜利与和平是两个独立的想法。前者只给在场居民，后者也给此后加入者。
    pub(super) fn grant_titan_thoughts(&mut self, victory: bool) {
        const VICTORY: &str = "stonehearth:thoughts:titan:victory:titan_victory";
        const PEACE: &str = "stonehearth:thoughts:titan:peace:no_more_titan";
        let catalog = self.resources.vanilla.as_ref().map(|v| &v.traits_thoughts);
        for c in &mut self.citizens {
            if c.race == crate::CitizenRace::Construct { continue; }
            if victory && !c.thoughts.iter().any(|t| t.key == VICTORY) {
                add_vanilla_thought(c, catalog, VICTORY, "我们击败了泰坦！", 20, 120.0);
            }
            if !c.thoughts.iter().any(|t| t.key == PEACE) {
                add_vanilla_thought(c, catalog, PEACE, "泰坦再也不会来了", 12, f32::MAX);
            }
        }
    }

    //农时估算需要区分战后晴空的剩余时间和随后恢复的天气。
    pub(crate) fn remaining_sunshine(&self) -> Option<(f32, WeatherKind)> {
        self.campaigns.titan.sunny.map(|(end, next)| {
            ((end - self.sim_time).max(0.0) / crate::calendar::SIM_SECONDS_PER_HOUR, next)
        })
    }

    //战后保留一天晴空，同时记住天气预报原本排到的天气。
    pub(crate) fn defer_titan_sunshine(&mut self, weather: WeatherKind) -> bool {
        if let Some((_, next)) = &mut self.campaigns.titan.sunny {
            if weather != WeatherKind::Titanstorm {
                *next = weather;
            }
            return true;
        }
        false
    }

    //战后恢复天气队列，五分钟后统一收回风暴召来的实体。
    pub(super) fn step_titan_aftermath(&mut self, dt: f32) {
        self.step_titan_replacements();
        let c = &mut self.campaigns.titan;
        if let Some((at, weather)) = c.sunny && self.sim_time >= at {
            c.sunny = None;
            let restored = if weather == WeatherKind::Titanstorm { WeatherKind::Sunny } else { weather };
            self.set_weather(restored);
        }
        if self.campaigns.titan.cleanup_at.is_some_and(|at| self.sim_time >= at) {
            self.campaigns.titan.cleanup_at = None;
            self.clear_titan_minions();
        }
        if self.sim_time >= self.campaigns.titan.next_peace {
            self.campaigns.titan.next_peace = self.sim_time + HOUR / 12.0;
            self.grant_titan_thoughts(false);
        }
        self.step_victory_party(dt);
    }

    //先平息天气和结算任务，再处理战后公告，防止重复结算胜利奖励。
    pub(super) fn begin_titan_victory(&mut self) {
        if self.campaigns.titan_gary == TitanGaryStage::Defeated { return; }
        self.campaigns.titan_gary = TitanGaryStage::Defeated;
        self.campaigns.titan.spawn_at = None;
        self.khan_titan_defeated();
        self.campaigns.titan.cleanup_at = Some(self.sim_time + HOUR / 12.0);
        let next_weather = if self.campaigns.titan.previous_weather == WeatherKind::Titanstorm {
            WeatherKind::Sunny
        } else {
            self.campaigns.titan.previous_weather
        };
        self.campaigns.titan.sunny = Some((self.sim_time + 24.0 * HOUR, next_weather));
        self.campaigns.titan.next_peace = self.sim_time + HOUR / 12.0;
        self.set_weather(WeatherKind::Sunny);
        self.grant_titan_thoughts(true);
        while let Some(i) = self.campaigns.active_quests.iter().position(|q| matches!(q.objective, QuestObjective::EndTitanstorm)) {
            let q = self.campaigns.active_quests.remove(i);
            for b in &mut self.bulletins {
                if Some(b.id) == q.bulletin_id || b.quest_id == Some(q.id) {
                    b.resolved = true;
                }
            }
            self.events.push(SimEvent::QuestCompleted { owner: 0, quest_id: q.id, pos: self.camp_center, is_epic: true });
        }
        self.start_victory_party();
        self.post_scout_letter(Story::TitanVictory, self.camp_center.to_array(), None);
    }
}

use sh_assets::i18n as lang;
use glam::Vec3;
use crate::campaigns::TitanGaryStage;
use crate::campaigns_step::P_HERALD_ERDENE;
use crate::campaigns_tribute::scout_letters::Story;
use crate::quests::{ActiveQuest, QuestObjective, QuestReward};
use crate::survival::add_vanilla_thought;
use crate::{BulletinKind, GameWorld, MonsterKind, SimEvent, WeatherKind};
use super::HOUR;

//保留风暴事件的固定抽取范围，让联机双方使用同一编号。
const NAME_COUNT: usize = 58;
const TITLES: &[&str] = &[
    "i18n(sim.campaigns_titan.cube_destroyer)",
    "i18n(sim.campaigns_titan.slow)",
    "i18n(sim.campaigns_titan.spiteful)",
    "i18n(sim.campaigns_titan.devourer_all_things)",
    "i18n(sim.campaigns_titan.lycans)",
    "i18n(sim.campaigns_titan.unknowable)",
    "i18n(sim.campaigns_titan.destroyer)",
    "i18n(sim.campaigns_titan.fallen)",
    "i18n(sim.campaigns_titan.abominable)",
    "i18n(sim.campaigns_titan.unforgivable)",
    "i18n(sim.campaigns_titan.tragic_things)",
    "i18n(sim.campaigns_titan.invigorating)",
    "i18n(sim.campaigns_titan.disaster)",
    "i18n(sim.campaigns_titan.calamity)",
    "i18n(sim.campaigns_titan.incarceration)",
    "i18n(sim.campaigns_titan.evil_incarnation)",
    "i18n(sim.campaigns_titan.empty_reference)",
    "i18n(sim.campaigns_titan.callee)",
    "i18n(sim.campaigns_titan.enemy)",
    "i18n(sim.campaigns_titan.son_sphere)",
    "i18n(sim.campaigns_titan.corner_fear)",
    "i18n(sim.campaigns_titan.s_lonely_tree)",
    "i18n(sim.campaigns_titan.splendid)",
    "i18n(sim.campaigns_titan.madness)",
    "i18n(sim.campaigns_titan.desolate_messenger)",
    "i18n(sim.campaigns_titan.lord_conversation_conversation)",
    "i18n(sim.campaigns_titan.cube_tradesmen)",
    "i18n(sim.campaigns_titan.infiltration_shadow)",
];

impl GameWorld {
    //召唤事件只发送给发起者，所有城镇共享天气和战场。
    pub(super) fn open_titan_quest(&mut self, owner: u8, pos: Vec3) {
        let name = self.next_rand_u32() as usize % NAME_COUNT;
        let title = TITLES[self.next_rand_u32() as usize % TITLES.len()];
        self.campaigns.titan.name = lang::message("sim.campaigns_titan.full_name", &[
            format_args!("{title}"), format_args!("i18n(sim.campaigns_titan.names.{name})"),
        ]);
        self.unlock_titan_wards(owner);
        let text = "i18n(sim.campaigns_titan.getting_workers_collect_roots_evil)";
        let bid = self.push_story_bulletin_at(owner, BulletinKind::Alert, "i18n(sim.campaigns_titan.s_storm_titan)".into(), text.into(),
            "i18n(sim.campaigns_titan.royal_herald_eldne)", P_HERALD_ERDENE, None, Vec::new(), Some(pos.to_array()));
        let id = self.add_active_quest(ActiveQuest {
            owner,
            id: 0, tag: "titan_gary".into(), title: "i18n(sim.campaigns_titan.calm_down_tytan)".into(), description: text.into(),
            speaker_name: "i18n(sim.campaigns_titan.royal_herald_eldne)".into(), portrait_path: P_HERALD_ERDENE.into(),
            focus_pos: Some(pos.to_array()), objective: QuestObjective::EndTitanstorm,
            reward: QuestReward { summary: "i18n(sim.campaigns_titan.whole_city_celebrating_people_will)".into(), ..Default::default() },
            can_abandon: false, bulletin_id: Some(bid),
        });
        if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == bid) { b.quest_id = Some(id); }
    }

    //泰坦在地图外演出，中心高度比旗帜低半个身高，同步更新任务与公告定位。
    pub(super) fn reveal_titan(&mut self) {
        self.campaigns.titan.spawn_at = None;
        let pos = if let Some(boss) = self.hostiles.iter().find(|h| h.kind == MonsterKind::TitanGary && h.hp > 0.0) {
            boss.pos
        } else {
            let depth = self.terrain.size_z() as f32;
            let anchor = self.campaigns.titan.anchor;
            let north = anchor.z < depth * 0.5;
            let pos = [anchor.x, anchor.y - 37.5, if north { -120.0 } else { depth + 120.0 }];
            self.spawn_town_squad(self.campaigns.titan.owner, pos, &[MonsterKind::TitanGary], 1);
            let boss = self.hostiles.last_mut().unwrap();
            boss.raiding = false;
            boss.custom_name = Some(self.campaigns.titan.name.clone());
            boss.yaw = if north { 0.0 } else { std::f32::consts::PI };
            pos
        };
        for q in self.campaigns.active_quests.iter_mut().filter(|q| matches!(q.objective, QuestObjective::EndTitanstorm)) {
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
        if self.campaigns.titan.arriving() { return lang::tr("sim.campaigns_titan.storm_approaching_titan_s_about").into(); }
        if self.campaigns.titan.death_at.is_some() { return lang::tr("sim.campaigns_titan.titan_s_out_storm_s").into(); }
        let hp = self.hostiles.iter().find(|m| m.kind == MonsterKind::TitanGary).map_or(0.0, |m| m.hp.max(0.0));
        let roots = self.campaigns.titan.roots.iter().filter(|r| self.harvest_node(r.id).is_some()).count();
        let camps = self.enemy_camps.iter().filter(|c| c.kind == crate::CampKind::TitanRift && c.alive_props() > 0).count();
        lang::trf("sim.campaigns_titan.titan_evil_root_camp_fire", &[format_args!("{hp:.0}"), format_args!("{roots}"), format_args!("{camps}")])
    }

    //胜利与和平是两个独立的想法。前者只给在场居民，后者也给此后加入者。
    pub(super) fn grant_titan_thoughts(&mut self, owner: u8, victory: bool) {
        const VICTORY: &str = "stonehearth:thoughts:titan:victory:titan_victory";
        const PEACE: &str = "stonehearth:thoughts:titan:peace:no_more_titan";
        let catalog = self.resources.vanilla.as_ref().map(|v| &v.traits_thoughts);
        for c in &mut self.citizens {
            if c.owner != owner || c.race == crate::CitizenRace::Construct { continue; }
            if victory && !c.thoughts.iter().any(|t| t.key == VICTORY) {
                add_vanilla_thought(c, catalog, VICTORY, "i18n(sim.campaigns_titan.we_beat_titan)", 20, 120.0);
            }
            if !c.thoughts.iter().any(|t| t.key == PEACE) {
                add_vanilla_thought(c, catalog, PEACE, "i18n(sim.campaigns_titan.titan_will_never_come_again)", 12, f32::MAX);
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
    pub(super) fn step_titan_aftermath(&mut self) {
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
    }

    //先平息天气和结算任务，再处理战后公告，防止重复结算胜利奖励。
    pub(super) fn begin_titan_victory(&mut self) {
        let Some(owner) = self.campaigns.titan.owner.take() else { return };
        self.town_mut(owner).story.titan.stage = TitanGaryStage::Defeated;
        self.campaigns.titan.spawn_at = None;
        self.campaigns.titan.cleanup_at = Some(self.sim_time + HOUR / 12.0);
        let next_weather = if self.campaigns.titan.previous_weather == WeatherKind::Titanstorm {
            WeatherKind::Sunny
        } else {
            self.campaigns.titan.previous_weather
        };
        self.campaigns.titan.sunny = Some((self.sim_time + 24.0 * HOUR, next_weather));
        self.town_mut(owner).story.titan.next_peace = self.sim_time + HOUR / 12.0;
        self.set_weather(WeatherKind::Sunny);
        self.grant_titan_thoughts(owner, true);
        if let Some(i) = self.campaigns.active_quests.iter().position(|q| q.owner == owner && matches!(q.objective, QuestObjective::EndTitanstorm)) {
            let q = self.campaigns.active_quests.remove(i);
            for b in &mut self.bulletins {
                if Some(b.id) == q.bulletin_id || b.quest_id == Some(q.id) {
                    b.resolved = true;
                }
            }
            self.events.push(SimEvent::QuestCompleted { owner, quest_id: q.id, pos: self.player_camp(owner), is_epic: true });
        }
        self.clear_slayer_letters(owner);
        self.town_mut(owner).story.titan.firing = 0.0;
        self.clan_titan_defeated(owner);
        self.khan_titan_defeated(owner);
        self.start_victory_party(owner);
        self.post_scout_letter(owner, Story::TitanVictory, self.player_camp(owner).to_array(), None);
        self.begin_titan_replacements(owner);
    }
}

use sh_assets::i18n as lang;
use serde::{Deserialize, Serialize};
use sh_assets::i18n::{resolve_text, t};
use sh_assets::vanilla::goblin_tribute::{Aftermath, Dialog, Exit};

use super::{GameWorld, GoblinWarStage, SIM_SECONDS_PER_HOUR};
use crate::BulletinKind;
use crate::campaigns_orcs::Chapter;

//同一时间可能有多座狼笼的来信，每封信独立记录页码与定位点。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(crate) enum Story {
    Hint(usize),
    Escape,
    Return,
    Envoy,
    Help,
    Attack,
    Revenge,
    Parley,
    Mourning,
    Dying,
    Donation,
    Congratulations,
    Khan(Chapter),
    TitanVictory,
}

impl Story {
    //按剧情来源找到已经编译好的对话树。
    fn tree<'a>(self, rules: &'a Aftermath, orcs: &'a sh_assets::vanilla::orc_war::Rules) -> &'a Dialog {
        match self {
            Self::Hint(index) => &rules.hints[index],
            Self::Escape => &rules.escape,
            Self::Return => &rules.finish,
            Self::Envoy => &rules.envoy,
            Self::Help => &rules.help,
            Self::Attack => &rules.attack,
            Self::Revenge => &rules.invasion.retribution,
            Self::Parley => &rules.invasion.parley,
            Self::Mourning => &rules.invasion.mourning,
            Self::Dying => &rules.invasion.dying,
            Self::Donation => &rules.invasion.donation,
            Self::Congratulations => &rules.invasion.congratulations,
            Self::Khan(chapter) => chapter.tree(orcs),
            Self::TitanVictory => &orcs.recruitment.victory,
        }
    }
}

//每次操作必须匹配房主当前保留的公告编号。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Page {
    id: u32,
    story: Story,
    node: String,
    focus: [f32; 3],
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Letters {
    pages: Vec<Page>,
    used_hints: Vec<usize>,
    return_at: Option<f32>,
    envoy_at: Option<f32>,
    help_at: Option<f32>,
    attack_at: Option<f32>,
}

impl Letters {
    //每一封预定来信独立顺延。
    pub(super) fn resume(&mut self, elapsed: f32) {
        for at in [&mut self.return_at, &mut self.envoy_at, &mut self.help_at, &mut self.attack_at].into_iter().flatten() {
            *at += elapsed;
        }
    }

    //没有到期事件时跳过对话资源和场景查询。
    pub(super) fn due(&self, now: f32) -> bool {
        [self.return_at, self.envoy_at, self.help_at, self.attack_at].into_iter().flatten().any(|at| at <= now)
    }
}

impl GameWorld {
    //同一战役中每位报信人只介绍一次狼笼，后续营地仍生成独立任务。
    pub(super) fn scout_hint(&mut self, owner: u8, focus: [f32; 3], rules: &Aftermath) {
        let used = &self.towns[owner as usize].story.tribute.scouts.letters.used_hints;
        let available: Vec<_> = (0..rules.hints.len()).filter(|i| !used.contains(i)).collect();
        if available.is_empty() { return; }
        let index = available[self.loot_count([0, available.len() as u32 - 1]) as usize];
        self.towns[owner as usize].story.tribute.scouts.letters.used_hints.push(index);
        self.post_scout_letter(owner, Story::Hint(index), focus, None);
    }

    //最后一座前锋营地出现时，返程与下一幕同时开始等待。
    pub(super) fn finish_scout_wave(&mut self, owner: u8, rules: &Aftermath) {
        let [base, extra] = rules.envoy_delay;
        let delay = base + self.next_rand_f32() * extra;
        let letters = &mut self.towns[owner as usize].story.tribute.scouts.letters;
        letters.return_at = Some(self.sim_time + rules.return_hours * SIM_SECONDS_PER_HOUR);
        letters.envoy_at = Some(self.sim_time + delay * SIM_SECONDS_PER_HOUR);
    }

    //未读完的信件不占用其他剧情的计时器。
    pub(super) fn step_scout_letters(&mut self, owner: u8, rules: &Aftermath) {
        let home = self.player_camp(owner).to_array();
        let letters = &mut self.towns[owner as usize].story.tribute.scouts.letters;
        let due = |at: &mut Option<f32>| at.take_if(|time| self.sim_time >= *time);
        let returning = due(&mut letters.return_at);
        let envoy = due(&mut letters.envoy_at);
        let help = due(&mut letters.help_at);
        let attack = due(&mut letters.attack_at);
        if let Some(at) = envoy {
            letters.attack_at = Some(at + rules.attack_hours * SIM_SECONDS_PER_HOUR);
            self.towns[owner as usize].story.goblin_war = GoblinWarStage::OgoPending;
            self.post_scout_letter(owner, Story::Envoy, home, None);
        }
        if returning.is_some() { self.post_scout_letter(owner, Story::Return, home, None); }
        if help.is_some() { self.post_scout_letter(owner, Story::Help, home, None); }
        if attack.is_some() { self.post_scout_letter(owner, Story::Attack, home, None); }
    }

    //对白在寄信时抽取一次，翻页时沿用原公告的地图位置。
    pub(crate) fn post_scout_letter(&mut self, owner: u8, story: Story, focus: [f32; 3], next: Option<(u32, &str)>) {
        let data = self.resources.vanilla.clone().unwrap();
        let tree = story.tree(&data.tribute.aftermath, &data.orc_war);
        let node = next.map_or(tree.start_node.as_str(), |(_, name)| name);
        let page = &tree.nodes[node].bulletin;
        let msg = self.loot_count([0, page.message.len() as u32 - 1]) as usize;
        let choices = page.choices.keys().map(|s| t(&s.replace(':', "."))).collect();
        let id = self.push_bulletin_for(owner, BulletinKind::Quest, resolve_text(&page.title),
            resolve_text(&page.message[msg]), None, choices);
        let b = &mut self.bulletins[0];
        b.speaker_name = Some(resolve_text(&page.dialog_title));
        b.portrait_path = (!page.portrait.is_empty()).then(|| page.portrait.trim_start_matches('/').to_owned());
        b.continued_from = next.map(|(previous, _)| previous);
        b.focus_pos = Some(focus);
        self.towns[owner as usize].story.tribute.scouts.letters.pages.push(Page { id, story, node: node.into(), focus });
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //尚未答复的邀请继续保留，避免同一申请人重复发信。
    pub(crate) fn has_khan_chapter(&self, owner: u8, chapter: Chapter) -> bool {
        self.towns[owner as usize].story.tribute.scouts.letters.pages.iter().any(|p| matches!(p.story, Story::Khan(c) if c == chapter))
    }

    //首领在玩家读完开场白前阵亡时，撤下失效的挑战或索取入口。
    pub(crate) fn close_khan_chapter(&mut self, owner: u8, chapter: Chapter) {
        self.towns[owner as usize].story.tribute.scouts.letters.pages.retain(|p| {
            if !matches!(p.story, Story::Khan(c) if c == chapter) { return true; }
            self.bulletins.retain(|b| b.id != p.id);
            false
        });
    }

    //客户端按公告编号等待同一封信的下一页。
    pub fn is_scout_letter(&self, owner: u8, id: u32) -> bool {
        self.towns[owner as usize].story.tribute.scouts.letters.pages.iter().any(|p| p.id == id)
    }

    //先从未读列表移除旧页，再发礼物、解锁配方或推进下一页，避免重复领取。
    pub(crate) fn reply_scout_letter(&mut self, owner: u8, id: u32, choice: u8) {
        let pages = &mut self.towns[owner as usize].story.tribute.scouts.letters.pages;
        let Some(index) = pages.iter().position(|p| p.id == id) else { return };
        let data = self.resources.vanilla.clone().unwrap();
        let rules = &data.tribute.aftermath;
        let page = &pages[index];
        let choices = &page.story.tree(rules, &data.orc_war).nodes[&page.node].bulletin.choices;
        let Some(answer) = choices.values().nth(choice as usize) else { return };
        let page = pages.swap_remove(index);
        self.bulletins.retain(|b| b.id != id);
        match answer.out_edge {
            Some(exit @ (Exit::GrantOrcCitizen | Exit::GrantRecurringOrcCitizen)) => {
                let offers = &data.orc_war.recruitment;
                let candidate = match (page.story, exit) {
                    (Story::Khan(Chapter::Disciple), Exit::GrantOrcCitizen) => &offers.disciple,
                    (Story::Khan(Chapter::Immigrant), Exit::GrantRecurringOrcCitizen) => &offers.immigrant,
                    _ => { log::error!("{}", lang::trf("sim.campaigns_tribute.orc_recruitment_line_current_letter", &[format_args!("{exit:?}")])); return; }
                };
                if self.welcome_immigrant(owner, Some((candidate, offers))).is_none() {
                    self.post_scout_letter(owner, page.story, page.focus, Some((id, &page.node)));
                    return;
                }
            }
            Some(Exit::RewardLoot) => {
                let (gifts, gold) = self.draw_town_gift(&rules.gift, 0);
                self.give_town_gifts(owner, &gifts, gold);
            }
            Some(Exit::WaitForHelp) => {
                let [hour, extra] = rules.help_time;
                let wait = (hour - self.calendar.hour).rem_euclid(24.0) + self.next_rand_f32() * extra;
                self.towns[owner as usize].story.tribute.scouts.letters.help_at = Some(self.sim_time + wait * SIM_SECONDS_PER_HOUR);
            }
            Some(Exit::UnlockWindchimes) => {
                if self.unlock_recipe_for(owner, &rules.recipe) {
                    self.push_bulletin_for(owner, BulletinKind::Info, resolve_text(&rules.recipe_title),
                        "i18n(sim.campaigns_tribute.make_mountain_bells_carpentry_workshop)".into(), None, Vec::new());
                }
            }
            Some(Exit::OgoArmyRaid) => self.towns[owner as usize].story.tribute.invasion.main_at = Some(self.sim_time),
            Some(Exit::GoblinRetributionRaid) => self.towns[owner as usize].story.tribute.invasion.revenge_at = Some(self.sim_time),
            Some(Exit::MountainsGift) => self.post_scout_letter(owner, Story::Donation, page.focus,
                Some((id, &rules.invasion.donation.start_node))),
            Some(Exit::AcceptMountainGift) => self.accept_mountain_gift(owner, &rules.invasion),
            Some(Exit::GoblinHostility) => self.resume_goblin_attack(owner),
            Some(Exit::Finish) => self.finish_goblin_war(owner),
            Some(Exit::Depart) | None => {}
            Some(exit) => self.reply_khan(owner, exit, &data.orc_war),
        }
        if let Some(name) = &answer.next_node {
            self.post_scout_letter(owner, page.story, page.focus, Some((id, name)));
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }
}

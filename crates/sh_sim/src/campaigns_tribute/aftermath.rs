use sh_assets::i18n::{self as lang, ExpectText as _};
use serde::{Deserialize, Serialize};

use super::{GameWorld, GoblinWarStage, MonsterKind, SIM_SECONDS_PER_HOUR, Tribute};
use crate::{BulletinKind, campaigns_step::{EVT_CHIEF_DEATH, EVT_SCOUT_WARNING}};

//酋长遗言和旅人预警可以同时留在列表，各自保存页号和公告编号。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Aftermath {
    speaker: String,
    camp: Option<[f32; 3]>,
    last_words: Option<(u32, usize)>,
    traveller: Option<(u32, usize)>,
    pub(super) warning_at: Option<f32>,
}

impl Tribute {
    //对话框只跟随同一封来信的下一页。
    pub(crate) fn aftermath_bulletin(&self, event: u32) -> Option<u32> {
        match event {
            EVT_CHIEF_DEATH => self.aftermath.last_words,
            EVT_SCOUT_WARNING => self.aftermath.traveller,
            _ => None,
        }.map(|(id, _)| id)
    }
}

impl GameWorld {
    //提前保存角色名，避免酋长从世界移除后遗言中出现未替换的语言占位符。
    pub(super) fn remember_chief(&mut self, owner: u8, id: u32) {
        let boss = self.hostiles.iter().find(|h| h.camp_id == Some(id) && h.kind == MonsterKind::GoblinChieftain)
            .expect_text("sim.campaigns_tribute.looting_camp_includes_sheiks");
        let story = &mut self.towns[owner as usize].story.tribute.aftermath;
        story.speaker = boss.custom_name.clone().unwrap_or_else(|| boss.kind.label().to_owned());
        story.camp = Some(boss.pos);
    }

    //酋长死亡立刻结束第一幕，剩余的营地建筑和清剿奖励单独结算。
    pub(super) fn on_chief_death(&mut self, owner: u8) {
        self.towns[owner as usize].story.tribute.recall_raids();
        if let Some(id) = self.towns[owner as usize].story.tribute.camp { self.release_raid_stores(id); }
        self.towns[owner as usize].story.goblin_war = GoblinWarStage::ForwardScoutsPending;
        let rules = &self.resources.vanilla.as_ref().unwrap().tribute.aftermath;
        let due = self.sim_time + rules.warning_hours * SIM_SECONDS_PER_HOUR;
        self.towns[owner as usize].story.tribute.aftermath.warning_at = Some(due);
        self.post_chief_page(owner, EVT_CHIEF_DEATH, 0);
    }

    //预警和下一幕计时同时开始，不要求玩家先读完来信。
    pub(crate) fn step_scout_warning(&mut self, owner: u8) {
        let story = &mut self.towns[owner as usize].story.tribute.aftermath;
        let Some(at) = story.warning_at else { return };
        if self.sim_time < at { return; }
        story.warning_at = None;
        let hours = self.resources.vanilla.as_ref().unwrap().tribute.aftermath.camp_hours;
        self.towns[owner as usize].story.tribute.scouts.next_at = Some(at + hours * SIM_SECONDS_PER_HOUR);
        self.post_chief_page(owner, EVT_SCOUT_WARNING, 0);
    }

    //两段对白从挂载包读取立绘、正文和原有的下一页或确认按钮。
    fn post_chief_page(&mut self, owner: u8, event: u32, index: usize) {
        let rules = &self.resources.vanilla.as_ref().unwrap().tribute.aftermath;
        let lines = if event == EVT_CHIEF_DEATH { &rules.death } else { &rules.warning };
        let story = &self.towns[owner as usize].story.tribute.aftermath;
        let next = if let Some(line) = lines.get(index) {
            let (title, name, focus, previous) = if event == EVT_CHIEF_DEATH {
                let title = lang::message("sim.campaigns_tribute.defeated", &[format_args!("{}", story.speaker)]);
                (title, story.speaker.clone(), story.camp, story.last_words)
            } else {
                (line.title.clone(), line.dialog_title.clone(), Some(self.player_camp(owner).to_array()), story.traveller)
            };
            let title = self.campaign_title(owner, title);
            let choice = format!("i18n({})", line.choice);
            let portrait = line.portrait.trim_start_matches('/').to_owned();
            let id = self.push_bulletin_for(owner, BulletinKind::Quest, title, line.message.clone(), Some(event), vec![choice]);
            let b = &mut self.bulletins[0];
            b.continued_from = previous.map(|(id, _)| id);
            b.portrait_path = Some(portrait);
            b.speaker_name = Some(name);
            b.focus_pos = focus;
            Some((id, index))
        } else { None };
        let story = &mut self.towns[owner as usize].story.tribute.aftermath;
        if event == EVT_CHIEF_DEATH { story.last_words = next; }
        else { story.traveller = next; }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //已翻过的旧页不能再次提交，也不能替另一封信确认。
    pub(crate) fn reply_chief_page(&mut self, owner: u8, id: u32, event: u32) {
        let story = &self.towns[owner as usize].story.tribute.aftermath;
        let page = if event == EVT_CHIEF_DEATH { story.last_words } else { story.traveller };
        if let Some((current, index)) = page && current == id {
            self.bulletins.retain(|b| b.id != id);
            self.post_chief_page(owner, event, index + 1);
        }
    }
}

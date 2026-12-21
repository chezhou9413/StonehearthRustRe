use crate::{BulletinItem, BulletinKind, GameWorld};
use sh_assets::i18n::t;

const MONTH: f32 = 30.0 * 24.0;

impl GameWorld {
    //远行摊位允许所属城镇主动组织远征，已有邀请时沿用原来的选择窗口。
    pub fn travel_stall_icon(&self, owner: u8, f: &crate::PlacedFurniture) -> Option<&str> {
        let (uri, icon) = self.kingdom_profile(owner)?.travel_stall.as_ref()?;
        (f.owner == owner && f.built && &f.uri == uri && !f.should_restock && !self.fixture_relocating(f.id)
            && !self.dismantling_fixture(f) && self.town(owner).farewell.is_none()).then_some(icon)
    }

    //只有房主核对摊位后才能跳过常规城镇的来访倒计时。
    pub(crate) fn open_expedition(&mut self, owner: u8, id: u32) {
        if self.reembark_notice(owner).is_some() || !self.furniture.iter()
            .any(|f| f.id == id && self.travel_stall_icon(owner, f).is_some()) { return; }
        let now = self.calendar.total_day() as f32 * 24.0 + self.calendar.hour;
        let city = &mut self.town_mut(owner).town_progression;
        city.reembark_hour = Some(now);
        city.reembark_met_mer = true;
        if owner == 0 { self.town_progression = city.clone(); }
        self.post_reembark(owner);
    }

    //邀请按城镇分开计时，读过的公告仍可从城镇概况重新打开。
    pub fn reembark_notice(&self, owner: u8) -> Option<&BulletinItem> {
        self.bulletins.iter().find(|b| b.kind == BulletinKind::Reembark && b.recipient == Some(owner) && !b.resolved)
    }

    //读完最后一封贺信五天后来访，之后按三十天的间隔等待下一次邀请。
    pub fn reembark_wait(&self, owner: u8) -> Option<f32> {
        let due = self.town(owner).town_progression.reembark_hour?;
        //已送达的邀请不受时钟回拨影响，保持可打开与可确认状态。
        if self.reembark_notice(owner).is_some() { return Some(0.0); }
        let now = self.calendar.total_day() as f32 * 24.0 + self.calendar.hour;
        Some((due - now).max(0.0))
    }

    //本国先驱只介绍一次。暂时关闭选择窗口不会移除远征邀请。
    pub(crate) fn step_reembark_invitations(&mut self) {
        for index in 0..self.towns.len() {
            let owner = index as u8;
            if self.reembark_wait(owner) == Some(0.0) {
                self.post_reembark(owner);
            }
        }
    }

    //两种公告都只发给发起城镇，保留未处理的选择直至回应。
    fn post_reembark(&mut self, owner: u8) {
        if self.town(owner).farewell.is_some() || self.reembark_notice(owner).is_some() {
            return;
        }
        if !self.town(owner).town_progression.reembark_met_mer {
            self.begin_town_letter(owner, "reembark_dialog");
            return;
        }
        self.push_bulletin(BulletinKind::Reembark,
            t("stonehearth.ui.game.bulletin.reembarkation.title"),
            t("stonehearth.ui.game.bulletin.reembarkation.prompt"), None,
            vec![t("stonehearth.ui.game.bulletin.reembarkation.reject")]);
        self.bulletins[0].recipient = Some(owner);
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //回应介绍后立刻发出邀请。选择下个月时回到下一轮邀请的既定日期。
    pub(crate) fn reply_reembark(&mut self, owner: u8) {
        if self.kingdom_profile(owner).is_some_and(|k| k.travel_stall.is_some()) {
            self.finish_reembark(owner);
            return;
        }
        let now = self.calendar.total_day() as f32 * 24.0 + self.calendar.hour;
        let departing = self.town(owner).farewell.is_some();
        let city = &mut self.town_mut(owner).town_progression;
        let intro = !city.reembark_met_mer;
        if intro {
            city.reembark_met_mer = true;
            if !departing { city.reembark_hour = Some(now); }
        } else if let Some(due) = city.reembark_hour {
            //时钟回拨使当前时刻早于既定节点时，仍至少顺延一个月。
            let steps = ((now - due).max(0.0) / MONTH).floor() + 1.0;
            city.reembark_hour = Some(due + steps * MONTH);
        }
        if owner == 0 { self.town_progression = city.clone(); }
        self.bulletins.retain(|b| b.kind != BulletinKind::Reembark || b.recipient != Some(owner));
        if intro && !departing { self.post_reembark(owner); }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //确认出发后销毁邀请生成器，原城不再每月派遣一支队伍。
    pub(super) fn finish_reembark(&mut self, owner: u8) {
        let city = &mut self.town_mut(owner).town_progression;
        city.reembark_hour = None;
        if owner == 0 { self.town_progression = city.clone(); }
        self.bulletins.retain(|b| b.kind != BulletinKind::Reembark || b.recipient != Some(owner));
    }
}

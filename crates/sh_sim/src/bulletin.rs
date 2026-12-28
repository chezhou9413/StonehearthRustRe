use sh_assets::i18n as lang;
use crate::{ActiveQuest, BulletinItem, BulletinKind, GameWorld};

//按城镇和交战地点合并同一场战斗，平民首次受伤时仍单独预警。
pub(crate) struct EncounterNotice {
    owner: u8,
    pos: glam::Vec3,
    civilian: bool,
    until: f32,
}

impl BulletinItem {
    //列表包含已经展示过、尚未确认的通知，处理共享通知只影响自己的列表。
    pub fn visible_for(&self, owner: u8) -> bool {
        !self.resolved && self.recipient.is_none_or(|id| owner == id) && !self.handled_by.contains(owner)
    }

    //已经在屏幕上出现的消息不再占用下一条通知的位置。
    pub fn unshown_for(&self, owner: u8) -> bool {
        self.visible_for(owner) && !self.shown_to.contains(owner)
    }

    //带选项或任务的战役来信必须保留对话入口，不能按一次性警报处理。
    pub fn is_alert(&self) -> bool {
        matches!(self.kind, BulletinKind::Alert | BulletinKind::Combat) && self.choices.is_empty() && self.quest_id.is_none()
            && (self.raid_wave.is_some() || self.portrait_path.is_none())
    }

    //交易和交付任务使用独立列表，普通来信仍在通知内答复。
    pub fn is_assignment(&self) -> bool {
        self.quest_id.is_some() || matches!(self.kind, BulletinKind::Shop | BulletinKind::TradeOffer)
            || self.is_town_donation() || self.forest_gifts().is_some()
    }

    //只批量清理不含待办或剧情选择的普通消息。
    pub fn clearable(&self) -> bool {
        self.close_on_handle() && !self.sticky() && !self.is_assignment()
    }

    //日报、任务、来访商店和剧情对话会一直等到玩家查看或右键收起。
    pub fn sticky(&self) -> bool {
        if self.is_alert() || self.is_town_donation() || self.forest_gifts().is_some() { return false; }
        self.quest_id.is_some() || !self.choices.is_empty()
            || matches!(self.kind, BulletinKind::Immigration | BulletinKind::Shop | BulletinKind::CityTier
                | BulletinKind::CityTierAchieved { .. } | BulletinKind::Reembark)
            || (self.portrait_path.is_some() && matches!(self.kind, BulletinKind::Quest | BulletinKind::Alert))
    }

    //需要交货、答复或选择路线的公告由对应流程撤下。
    pub fn close_on_handle(&self) -> bool {
        self.choices.is_empty() && self.quest_id.is_none() && matches!(self.kind,
            BulletinKind::Alert | BulletinKind::Combat | BulletinKind::Info | BulletinKind::LevelUp | BulletinKind::Profession { .. }
            | BulletinKind::Quest | BulletinKind::CityTierAchieved { .. })
    }
}

impl GameWorld {
    //多人地图上的同名营地可能属于不同战役，通知和营地列表均注明对应的城镇。
    pub fn campaign_title(&self, owner: u8, title: String) -> String {
        if self.players.len() > 1 && let Some(p) = self.players.iter().find(|p| p.player_id == owner) {
            format!("{} · {title}", p.town_name)
        } else { title }
    }

    //只记录敌对单位与本城居民之间的实际交战，蜂群等环境伤害没有敌对单位来源。
    pub(crate) fn report_fight(&mut self, i: usize, j: usize, defending: bool) {
        let c = &self.citizens[i];
        let enemy = &self.hostiles[j];
        let civilian = defending && c.golem.is_none() && !self.job_work(c).is_combat;
        let owner = c.owner;
        let pos = if defending { c.pos } else { glam::Vec3::from_array(enemy.pos) };
        let radius_sq = self.resources.vanilla.as_ref().unwrap().constants.battle.sight_sq;
        let until = self.sim_time + crate::calendar::SIM_SECONDS_PER_HOUR;
        let notices = &mut self.spatial.encounters;
        notices.retain(|n| n.until > self.sim_time);
        if let Some(n) = notices.iter_mut().find(|n| n.owner == owner && n.pos.distance_squared(pos) <= radius_sq) {
            n.until = until;
            if n.civilian || !civilian { return; }
            n.civilian = true;
        } else {
            notices.push(EncounterNotice { owner, pos, civilian, until });
        }
        let wave = (enemy.wave_id != 0).then_some(enemy.wave_id);
        let target = civilian.then_some(c.id);
        let kind = if civilian { BulletinKind::Alert } else { BulletinKind::Combat };
        let key = if civilian { "sim.world_gameplay.civilian_attacked" } else { "sim.world_gameplay.battle_started" };
        let title = lang::message(key, &[format_args!("{}", c.name)]);
        let enemy_name = enemy.custom_name.clone().unwrap_or_else(|| enemy.kind.localized_label());
        self.push_bulletin_for(owner, kind, title, enemy_name, None, Vec::new());
        let b = &mut self.bulletins[0];
        b.focus_pos = Some(pos.to_array());
        b.zoom_to_citizen = target;
        b.raid_wave = wave;
        if wave.is_none() { b.expires_at = Some(until); }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //战斗消息可由各玩家分别查看和关闭，私人任务的答复仍只属于收件城镇。
    pub(crate) fn post_wave_alert(&mut self, owner: u8, wave: u32, owner_only: bool, title: String,
        message: String, pos: [f32; 3]) {
        let title = self.campaign_title(owner, title);
        self.push_bulletin(BulletinKind::Alert, title, message, None, Vec::new());
        let b = &mut self.bulletins[0];
        b.recipient = owner_only.then_some(owner);
        b.raid_wave = Some(wave);
        b.focus_pos = Some(pos);
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //普通袭击按城镇累计，酋长派出的掠夺队使用本次剧情的出发次序。
    pub(crate) fn announce_raid(&mut self, owner: u8, wave: u32, progress: Option<(u8, u8)>,
        title: String, message: String, pos: [f32; 3], owner_only: bool) {
        let mut units = self.hostiles.iter().filter(|h| h.wave_id == wave && h.hp > 0.0);
        let Some(lead) = units.next() else { return };
        let mut kind = lead.kind;
        let mut count = 1;
        for h in units {
            count += 1;
            if h.kind.is_boss() { kind = h.kind; }
        }
        let number = if let Some((n, total)) = progress {
            lang::message("sim.bulletin.goblin_plundered_i_don_t", &[format_args!("{n}"), format_args!("{total}")])
        } else {
            let town = self.town_mut(owner);
            town.raid_number += 1;
            lang::message("sim.bulletin.i_don_t_think_so", &[format_args!("{}", town.raid_number)])
        };
        let mut detail = lang::message("sim.bulletin.discovery_enemy", &[format_args!("i18n({})", kind.i18n_key()), format_args!("{count}")]);
        if !message.is_empty() { detail.push('\n'); detail.push_str(&message); }
        self.post_wave_alert(owner, wave, owner_only, format!("{number} · {title}"), detail, pos);
        self.bulletins[0].portrait_path = Some(kind.qb_path_for_biome(self.biome).to_owned());
    }

    //单独投递剧情和任务，旁观的盟友不接收也不能代为答复。
    pub(crate) fn push_bulletin_for(&mut self, owner: u8, kind: BulletinKind, title: String,
        message: String, ref_id: Option<u32>, choices: Vec<String>) -> u32 {
        let id = self.push_bulletin(kind, title, message, ref_id, choices);
        self.bulletins[0].recipient = Some(owner);
        id
    }

    //显式确认后才从该玩家的列表移除。所有收件人已处理的公告可立即释放。
    pub(crate) fn handle_bulletin(&mut self, owner: u8, id: u32) {
        let Some(idx) = self.bulletins.iter().position(|b| b.id == id && b.visible_for(owner)) else { return; };
        let b = &mut self.bulletins[idx];
        if !b.close_on_handle() { return; }
        b.handled_by.insert(owner);
        if b.recipient.is_some() || !self.players.iter().any(|p| b.visible_for(p.player_id)) {
            self.bulletins.remove(idx);
        }
    }

    //客户端只提交已看到的编号，服务端复核归属和状态，防止误删同期到达的新消息。
    pub(crate) fn clear_bulletins(&mut self, owner: u8, mut ids: Vec<u32>) {
        ids.sort_unstable();
        self.bulletins.retain_mut(|b| {
            if !b.visible_for(owner) || !b.clearable() || ids.binary_search(&b.id).is_err() { return true; }
            b.handled_by.insert(owner);
            b.recipient.is_none() && self.players.iter().any(|p| b.visible_for(p.player_id))
        });
    }

    //每项活跃任务都有一个可以重新打开的公告。战役的首次来信可能还带有剧情选项。
    pub(crate) fn link_quest_bulletin(&mut self, quest: &mut ActiveQuest) {
        let id = *quest.bulletin_id.get_or_insert_with(|| self.push_bulletin(
            BulletinKind::Quest, quest.title.clone(), quest.description.clone(), None, Vec::new(),
        ));
        if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == id) {
            b.quest_id = Some(quest.id);
            b.recipient = Some(quest.owner);
            b.focus_pos = quest.focus_pos;
        }
    }

    //答复酋长或奥戈后，原来信继续作为讨伐任务入口，选项不能重复提交。
    pub(crate) fn keep_quest_bulletin(&mut self, id: u32) {
        let Some(b) = self.bulletins.iter_mut().find(|b| b.id == id) else { return; };
        let Some(qid) = b.quest_id else { return; };
        let Some(q) = self.campaigns.active_quests.iter().find(|q| q.id == qid) else { return; };
        b.kind = BulletinKind::Quest;
        b.ref_id = None;
        b.choices.clear();
        b.title.clone_from(&q.title);
        b.message.clone_from(&q.description);
        b.resolved = false;
    }

    //任务到期、营地消失或关联居民离世时移除入口，外派中的居民仍然在册。
    pub(crate) fn prune_bulletins(&mut self) {
        let before = self.bulletins.len();
        let quests = &self.campaigns.active_quests;
        self.bulletins.retain(|b| {
            if b.resolved || b.expires_at.is_some_and(|time| time <= self.sim_time) { return false; }
            if let Some(id) = b.quest_id && !quests.iter().any(|q| q.id == id) { return false; }
            if let Some(wave) = b.raid_wave && !self.hostiles.iter().any(|h| h.wave_id == wave && h.hp > 0.0) { return false; }
            if let Some(id) = b.zoom_to_citizen {
                return self.citizens.by_id(id).is_some()
                    || self.campaigns.expeditions.iter().any(|(_, crew)| crew.iter().any(|c| c.id == id));
            }
            if b.kind == BulletinKind::TradeOffer && let Some(id) = b.ref_id {
                return self.pending_trades.iter().any(|offer| offer.id == id && offer.accepted.is_none());
            }
            true
        });
        if self.bulletins.len() != before {
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }
}

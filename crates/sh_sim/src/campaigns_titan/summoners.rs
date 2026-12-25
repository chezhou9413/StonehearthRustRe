use super::{GameWorld, TitanGaryStage, GONG, HOUR, SLAYER, SimEvent};
use sh_assets::vanilla::orc_war::Replacement;
use crate::BulletinKind;
use crate::campaigns_step::EVT_TITAN_GONG_PROMPT;

//战锣和巨弩都由落地的实物触发，发起风暴的装置会留在原地。
impl GameWorld {
    //城镇快捷入口优先选已放好的战锣，尚未放置的库存物品不能召唤。
    pub fn titan_summoner(&self, owner: u8) -> Option<u32> {
        if self.campaigns.titan.owner.is_some() || self.titan_stage(owner) == TitanGaryStage::Defeated
            || self.weather == crate::WeatherKind::Titanstorm { return None; }
        [GONG, SLAYER].into_iter().find_map(|uri| self.furniture.iter()
            .find(|f| f.owner == owner && f.built && f.uri == uri).map(|f| f.id))
    }

    //物品选中面板和服务端共同使用召唤锁定状态。
    pub fn summoner_locked(&self, id: u32) -> bool {
        self.campaigns.titan.summoner_id == Some(id)
            || self.towns.iter().any(|t| t.story.titan.transforming.iter().flatten().any(|&(target, _)| target == id))
            || self.furniture.iter().any(|f| f.id == id && f.is_patch_stone(&self.resources))
    }

    //收到命令时再核对领主、落地状态和召唤来源。
    pub(crate) fn summon_from_furniture(&mut self, owner: u8, id: u32) {
        if self.titan_summoner(owner).is_none() { return; }
        let Some(source) = self.furniture.iter().find(|f| f.id == id && f.owner == owner
            && f.built && matches!(f.uri.as_str(), GONG | SLAYER)) else { return };
        self.summon_titan_at(owner, Some(id), source.pos, source.uri == SLAYER);
    }

    //胜利时会单独发放友谊之锣，不能靠迟答委托再领一次。
    pub(crate) fn grant_orc_gong(&mut self, owner: u8) {
        if self.titan_stage(owner) == TitanGaryStage::Defeated { return; }
        self.town_mut(owner).story.titan.stage = TitanGaryStage::GongReady;
        let rules = &self.resources.vanilla.as_ref().unwrap().orc_war;
        self.towns[owner as usize].story.titan.next_gong_check = self.sim_time + HOUR * rules.gong_check;
        self.give_town_gifts(owner, &[(rules.gong.clone(), 1, crate::storage::ItemQuality::Normal)], 0);
    }

    //每种召唤物只选一件，优先在原位置净化。没有部署时在落营点交付成品。
    pub(super) fn begin_titan_replacements(&mut self, owner: u8) {
        let data = self.resources.vanilla.clone().unwrap();
        let rules = &data.orc_war.recruitment;
        for (i, change) in [&rules.cleanse, &rules.monument].into_iter().enumerate() {
            let old = self.resources.get(change.old);
            if let Some(f) = self.furniture.iter().find(|f| f.owner == owner && f.built && f.uri == old.uri) {
                self.towns[owner as usize].story.titan.transforming[i] = Some((f.id, self.sim_time + change.switch_seconds));
                self.events.push(SimEvent::TitanRelic { pos: f.pos, slayer: i == 1 });
            } else {
                let key = old.key.clone();
                if self.take_owned_item(owner, change.old).is_none() && self.reserve_count(owner, &key) > 0 {
                    *self.reserve_entry(owner, &key) -= 1;
                }
                self.deliver_titan_relic(owner, change);
            }
        }
    }

    //库存和地图散件都走本城的落营交付，避免发给其他玩家。
    fn deliver_titan_relic(&mut self, owner: u8, change: &Replacement) {
        let radius = self.resources.vanilla.as_ref().unwrap().embark.gift_radius;
        self.land_supplies(owner, radius, &[(change.new, 1, crate::storage::ItemQuality::Normal)]);
        self.ledger.mark_dirty();
    }

    //模型切换跟随特效中的切换点，存档只需记录选中的实体和到期时间。
    pub(super) fn step_titan_replacements(&mut self, owner: u8) {
        for i in 0..2 {
            let Some((id, at)) = self.towns[owner as usize].story.titan.transforming[i] else { continue };
            if self.sim_time < at { continue; }
            self.towns[owner as usize].story.titan.transforming[i] = None;
            let data = self.resources.vanilla.clone().unwrap();
            let rules = &data.orc_war.recruitment;
            let change = [&rules.cleanse, &rules.monument][i];
            if let Some(f) = self.furniture.iter_mut().find(|f| f.owner == owner && f.id == id) {
                let item = self.resources.get(change.new);
                f.sync_occupancy(&mut self.terrain, &self.resources, false);
                f.uri = item.uri.clone();
                f.blocks_walk = item.meta.furniture.as_ref().unwrap().blocks_walk;
                f.init_storage(&self.resources);
                f.sync_occupancy(&mut self.terrain, &self.resources, true);
                self.ledger.mark_dirty();
            } else {
                self.deliver_titan_relic(owner, change);
            }
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }

    //拿到战锣后每五个游戏分钟检查落地情况，首次部署后给出两页说明。
    pub(super) fn step_gong_letter(&mut self, owner: u8) {
        if self.titan_stage(owner) != TitanGaryStage::GongReady || self.towns[owner as usize].story.titan.gong_explained
            || self.sim_time < self.towns[owner as usize].story.titan.next_gong_check { return; }
        let rules = &self.resources.vanilla.as_ref().unwrap().orc_war;
        self.towns[owner as usize].story.titan.next_gong_check = self.sim_time + HOUR * rules.gong_check;
        let Some(gong) = self.furniture.iter().find(|f| f.owner == owner && f.built && f.uri == rules.gong) else { return };
        self.towns[owner as usize].story.titan.gong_explained = true;
        self.gong_instructions(owner, gong.pos.to_array(), None);
    }

    //说明不代替召唤命令，玩家可以先去布置城防。
    fn gong_instructions(&mut self, owner: u8, pos: [f32; 3], previous: Option<u32>) {
        let data = self.resources.vanilla.clone().unwrap();
        let tree = &data.orc_war.instructions;
        let first = &tree.nodes[&tree.start_node].bulletin;
        let page = if previous.is_some() {
            let next = first.choices.values().next().unwrap().next_node.as_ref().unwrap();
            &tree.nodes[next].bulletin
        } else { first };
        let choices = page.choices.keys().map(|key| format!("i18n({key})")).collect();
        let id = self.push_bulletin_for(owner, BulletinKind::Quest, page.title.clone(), page.message[0].clone(),
            Some(EVT_TITAN_GONG_PROMPT), choices);
        let b = &mut self.bulletins[0];
        b.continued_from = previous;
        b.focus_pos = Some(pos);
        b.speaker_name = Some(page.dialog_title.clone());
        b.portrait_path = (!page.portrait.is_empty()).then(|| page.portrait.trim_start_matches('/').to_owned());
        self.towns[owner as usize].story.titan.gong_page = Some((id, previous.is_some()));
    }

    //公告按实际页码衔接，风暴开始时关闭尚未读完的说明。
    pub(crate) fn advance_gong_letter(&mut self, owner: u8) -> bool {
        let Some((id, second)) = self.towns[owner as usize].story.titan.gong_page.take() else { return false };
        if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == id) {
            b.resolved = true;
            if !second && self.campaigns.titan.owner != Some(owner) && let Some(pos) = b.focus_pos {
                self.gong_instructions(owner, pos, Some(id));
            }
        }
        true
    }
}

//召唤战锣两页说明必须属于同一座城，其他战役来信不能抢走下一页。
#[test]
#[ignore = "需要本地媒体包和已构建的 sh_core.dll"]
fn campaign_gong() {
    use crate::gameplay_tests::campaigns::{towns, check_letter};
    use crate::campaigns_tribute::scout_letters::Story;
    let mut w = towns();
    let pos = w.player_camp(1).to_array();
    w.gong_instructions(1, pos, None);
    let first = w.bulletins[0].id;
    check_letter(&w, first);
    w.post_scout_letter(1, Story::Khan(crate::campaigns_orcs::Chapter::Intro), pos, None);
    check_letter(&w, w.bulletins[0].id);
    w.begin_clan_dialog(1, crate::campaigns_step::EVT_AMBERSTONE_1, "00_sighting_intro");
    check_letter(&w, w.bulletins[0].id);
    w.resolve_bulletin(1, first, 0);
    assert_eq!(w.bulletins[0].continued_from, Some(first));
    check_letter(&w, w.bulletins[0].id);
}

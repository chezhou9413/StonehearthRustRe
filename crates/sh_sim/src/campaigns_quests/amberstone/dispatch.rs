use sh_assets::i18n::{self as lang, ExpectText as _};
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::amberstone::{Dispatch, Seat};
use super::{ActiveQuest, BulletinKind, GameWorld, JobId, QuestObjective, QuestReward, State};
use super::super::P_BUNNY_CLAN;
use crate::campaigns_titan::TitanWorkshop;
use crate::{Citizen, CitizenTask, SimEvent};

//各组外派分别保存任务和归期，不能由新委托覆盖在外居民。
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum ClanDispatch {
    Borrow(JobId),
    Study,
    Recipes,
    Workshop,
    Mod { quest_id: u32, xp: u32 },
}

//按顺序匹配席位，没有指定职业的席位接受任意合格居民。
fn matches_slot(world: &GameWorld, seat: &Seat, c: &Citizen) -> bool {
    seat.job.as_deref().is_none_or(|job| job == c.job.alias(&world.resources) && c.job_level >= seat.job_level)
}

impl ClanDispatch {
    //同一委托的任务标识在选人和计时阶段保持不变。
    fn tag(self) -> &'static str {
        match self {
            Self::Borrow(_) => "amberstone_dispatch",
            Self::Study => "amberstone_geomancy",
            Self::Recipes => "amberstone_recipe_sharing",
            Self::Workshop => "amberstone_titan_workshop",
            Self::Mod { .. } => unreachable!("{}", lang::tr("sim.campaigns_quests.motion_group_commissioning_follow_original")),
        }
    }

    //外派选择、归期和结算都从当前战役的同一条定义读取。
    pub(crate) fn definition(self, world: &GameWorld, owner: u8) -> &Dispatch {
        let key = match self {
            Self::Borrow(job) => job.alias(&world.resources),
            Self::Study => "30_geomancy_quest",
            Self::Recipes => world.clan_profile(owner).map_or("40_recipe_sharing_quest", |p| p.recipe_mission.as_str()),
            Self::Workshop => world.clan_profile(owner).map_or("50_titan_weapon_quest", |p| p.workshop_mission.as_str()),
            Self::Mod { .. } => unreachable!("{}", lang::tr("sim.campaigns_quests.mod_commissioning_read_contribution_parameters")),
        };
        &world.resources.vanilla.as_ref().expect_text("sim.campaigns_quests.outsider_needs_clan_definition").amberstone.dispatches[key]
    }

    //模组委托从同一条交付记录读取派遣条件和时长。
    fn assignment(self, world: &GameWorld) -> Option<&sh_assets::encounters::Assignment> {
        let Self::Mod { quest_id, .. } = self else { return None };
        let quest = world.campaigns.active_quests.iter().find(|q| q.id == quest_id)?;
        world.resources.encounters.quests.get(&quest.tag)?.dispatch.as_ref()
    }

    //同一份席位要求用于选人和派遣校验。
    fn seats(self, world: &GameWorld, owner: u8) -> &[Seat] {
        match self {
            Self::Mod { .. } => self.assignment(world).map_or(&[], |a| std::slice::from_ref(&a.seat)),
            _ => &self.definition(world, owner).seats,
        }
    }

    //选人界面与房主校验使用相同的席位数量。
    pub fn slots(self, world: &GameWorld, owner: u8) -> usize {
        self.seats(world, owner).len()
    }
}

impl GameWorld {
    //取消选人时直接结束借调等待，工坊合作交回氏族自行完成。
    pub(crate) fn abandon_clan_dispatch(&mut self, owner: u8, mission: ClanDispatch) {
        match mission {
            ClanDispatch::Borrow(_) => self.wait_for_clan(owner, 22.0, 28.0),
            ClanDispatch::Workshop => {
                self.delay_titan_workshop(owner, false);
                self.clan_note(owner, "i18n(sim.campaigns_quests.clan_connects_craftsmen)", "i18n(sim.campaigns_quests.clan_will_do_own_s)", P_BUNNY_CLAN);
            }
            _ => {}
        }
    }

    //每种有合格人选的职业只参与一次抽签，不按人数加权。
    pub(super) fn borrow_jobs(&self, owner: u8) -> Vec<JobId> {
        let rules = &self.resources.vanilla.as_ref().expect_text("sim.campaigns_quests.secondment_requires_clan_definition").amberstone;
        let profile = self.clan_profile(owner);
        rules.dispatches.keys().filter(|key| match profile {
            Some(p) => p.borrow.contains(key),
            None => key.starts_with("stonehearth:jobs:"),
        }).filter_map(|key| JobId::by_alias(&self.resources, key))
            .filter(|&job| self.amberstone_candidates(owner, ClanDispatch::Borrow(job)).next().is_some()).collect()
    }

    //被困、倒地、构装体、正在转职或即将离队的居民不能作为外派人选。
    pub fn amberstone_candidates(&self, owner: u8, mission: ClanDispatch) -> impl Iterator<Item = &Citizen> {
        let seats = mission.seats(self, owner);
        self.citizens.iter().filter(move |c| self.can_leave_town(owner, c)
            && (mission != ClanDispatch::Study || c.allows_job(JobId::Geomancer, &self.resources))
            && seats.iter().any(|slot| matches_slot(self, slot, c)))
    }

    //候选列表和最终派遣沿用同一组未满足的席位，每名居民只能占用一次。
    fn open_clan_slots(&self, owner: u8, mission: ClanDispatch, ids: &[u32]) -> Option<Vec<&Seat>> {
        let mut open: Vec<_> = mission.seats(self, owner).iter().collect();
        for (i, &id) in ids.iter().enumerate() {
            if ids[..i].contains(&id) { return None; }
            let c = self.amberstone_candidates(owner, mission).find(|c| c.id == id)?;
            let index = open.iter().position(|slot| matches_slot(self, slot, c))?;
            open.remove(index);
        }
        Some(open)
    }

    //选中过的居民始终可见，其他人只在符合空余席位时列出。
    pub fn clan_roster<'a>(&'a self, owner: u8, mission: ClanDispatch, ids: &[u32]) -> Vec<&'a Citizen> {
        let open = self.open_clan_slots(owner, mission, ids).unwrap_or_default();
        self.amberstone_candidates(owner, mission).filter(|c| ids.contains(&c.id)
            || open.iter().any(|slot| matches_slot(self, slot, c))).collect()
    }

    //所有席位必须在当前帧仍能匹配。
    pub fn valid_clan_crew(&self, owner: u8, mission: ClanDispatch, ids: &[u32]) -> bool {
        !ids.is_empty() && ids.len() == mission.slots(self, owner) && self.open_clan_slots(owner, mission, ids).is_some_and(|slots| slots.is_empty())
    }

    //派遣前可以放弃，出发后只显示归期；已有同类型选人或外派任务时不覆盖，避免丢失在外居民。
    pub(super) fn start_amberstone_dispatch(&mut self, owner: u8, mission: ClanDispatch) {
        if self.campaigns.active_quests.iter().any(|q| q.owner == owner && q.tag == mission.tag()) {
            return;
        }
        let (title, extra) = match mission {
            ClanDispatch::Borrow(job) => {
                self.towns[owner as usize].story.amberstone = State::AwaitingDispatch;
                (lang::message("sim.campaigns_quests.amber_stone_secondment", &[format_args!("{}", self.job_display_name(owner, job))]), "i18n(sim.campaigns_quests.famous_clan)".into())
            }
            ClanDispatch::Study => ("i18n(sim.campaigns_quests.amber_stone_apprenticeship_research_geology)".into(), "i18n(sim.campaigns_quests.after_school_he_became_geologist)".into()),
            ClanDispatch::Recipes => {
                let count = self.clan_recipes(owner).len();
                ("i18n(sim.campaigns_quests.amber_stone_collaboration_learning_about)".into(), lang::message("sim.campaigns_quests.unlock_processes", &[format_args!("{count}")]))
            }
            ClanDispatch::Workshop => ("i18n(sim.campaigns_quests.amber_rock_cobble)".into(), "i18n(sim.campaigns_quests.bring_back_crossbows_carry_pebbles)".into()),
            ClanDispatch::Mod { .. } => unreachable!("{}", lang::tr("sim.campaigns_quests.model_dispatch_triggered_delivery")),
        };
        let description = lang::message("sim.campaigns_quests.selection_outposting_i_t_work", &[format_args!("{}", mission.crew_text(self, owner)),
            format_args!("{}", mission.time_text(self, owner))]);
        let summary = format!("{extra}。{}", mission.return_reward(self, owner));
        let bid = self.clan_message(owner, BulletinKind::Quest, &title, &description, P_BUNNY_CLAN,
            None, Vec::new(), Some(self.player_camp(owner).to_array()));
        let qid = self.add_active_quest(ActiveQuest {
            id: 0, owner, tag: mission.tag().into(), title, description,
            speaker_name: "i18n(sim.campaigns_quests.representative_amber_stone_clan)".into(), portrait_path: P_BUNNY_CLAN.into(),
            focus_pos: Some(self.player_camp(owner).to_array()), objective: QuestObjective::DispatchSelection { mission },
            reward: QuestReward { summary, ..Default::default() },
            can_abandon: true, bulletin_id: Some(bid),
        });
        if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == bid) {
            b.quest_id = Some(qid);
        }
    }

    //在同一指令里核验全组后再释放任务、编队、工位、随身物品及他人对该居民的救援或治疗引用。
    pub(crate) fn dispatch_amberstone_citizens(&mut self, owner: u8, quest_id: u32, ids: &[u32]) {
        let Some(qidx) = self.campaigns.active_quests.iter().position(|q| q.owner == owner && q.id == quest_id) else { return };
        let QuestObjective::DispatchSelection { mission } = self.campaigns.active_quests[qidx].objective else { return };
        if !self.valid_clan_crew(owner, mission, ids) { return; }
        if matches!(mission, ClanDispatch::Borrow(_)) { self.towns[owner as usize].story.amberstone = State::FinalTrialSent; }
        let [base, extra] = if let Some(a) = mission.assignment(self) {
            [f32::from(a.hours[0]), f32::from(a.hours[1] - a.hours[0])]
        } else { mission.definition(self, owner).hours };
        let duration = if extra > 0.0 { base + self.next_rand_f32() * extra } else { base };
        let map = ironvoxel::MapId(u64::from(quest_id) + 1);
        let volunteers = self.take_travelers(ids);
        let label = volunteers.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(lang::tr("ui.common.list_separator"));
        if matches!(mission, ClanDispatch::Mod { .. }) { self.depart_visitors(owner, quest_id, false); }
        self.campaigns.expeditions.mount(map, volunteers).expect("外派任务编号必须唯一");
        let q = &mut self.campaigns.active_quests[qidx];
        q.can_abandon = false;
        q.description = if matches!(mission, ClanDispatch::Mod { .. }) {
            q.focus_pos = None;
            lang::message("sim.campaigns_quests.i_m_studying_outside", &[format_args!("{label}"), format_args!("{}", q.reward.summary)])
        } else {
            lang::message("sim.campaigns_quests.he_s_studying_working_amber", &[format_args!("{label}"), format_args!("{}", q.reward.summary)])
        };
        q.objective = QuestObjective::DispatchTimer {
            mission, map, label, remaining_hours: duration, total_hours: duration,
        };
        if let Some(b) = self.bulletins.iter_mut().find(|b| b.quest_id == Some(q.id)) {
            b.message = q.description.clone();
            b.focus_pos = q.focus_pos;
        }
        self.refresh_after_dispatch(owner);
    }

    //模组与剧情外派共用居民资格和离城清理规则。
    pub fn can_leave_town(&self, owner: u8, c: &Citizen) -> bool {
        c.owner == owner && c.race != crate::CitizenRace::Construct
            && !self.is_child(c) && !self.is_temporary_ally(c)
            && !c.is_incapacitated() && !self.campaigns.titan.snared(c.id) && !self.on_expedition(c)
            && c.pending_promotion().is_none()
            && !matches!(c.task, CitizenTask::Promoting { .. } | CitizenTask::DepartTown { .. })
    }

    //调用方在同一条指令内核验整个名单，随后移交居民和装备。
    pub(crate) fn take_travelers(&mut self, ids: &[u32]) -> ironvoxel::ecs::Dense<Citizen> {
        let mut volunteers = ironvoxel::ecs::Dense::default();
        for i in (0..self.citizens.len()).rev() {
            if ids.contains(&self.citizens[i].id) {
                self.clear_expedition_duties(i);
                self.prepare_amberstone_volunteer(i);
            }
        }
        let group: Vec<_> = ids.iter().copied().map(u64::from).collect();
        self.citizens.transfer(&mut volunteers, &group).expect("已核验外派居民名单");
        for c in &volunteers {
            self.release_unstaffed_batches(c.owner, c.job);
            self.release_away_work(c.owner, c.id, c.job);
        }
        volunteers
    }

    //外派居民保留人口名额和宠物归属，但不在本地接活。
    pub(crate) fn away_citizens(&self) -> impl Iterator<Item = &Citizen> {
        self.campaigns.expeditions.iter().flat_map(|(_, crew)| crew)
    }

    //居民离开或归来时同步本城人口、职业、装备和库存状态。
    pub(crate) fn refresh_after_dispatch(&mut self, owner: u8) {
        self.refresh_town_caps(owner);
        self.refresh_player_summaries();
        self.equipment_dirty = true;
        self.ledger.mark_dirty();
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //按本次任务归还整组居民，确保学徒按身份转职且不重复发放完工或研修奖励。
    pub(crate) fn complete_amberstone_dispatch(&mut self, owner: u8, id: u32, mission: ClanDispatch, volunteers: ironvoxel::ecs::Dense<Citizen>, names: String) {
        let student = volunteers.first().map(|c| c.id);
        for c in volunteers { self.return_amberstone_volunteer(c, mission); }
        match mission {
            ClanDispatch::Mod { .. } => {}
            ClanDispatch::Borrow(_) => {
                if self.dialog_bulletin(owner, super::EVT_AMBERSTONE_1).is_none() {
                    self.begin_clan_dialog(owner, super::EVT_AMBERSTONE_1, "23_borrow_crafter_outro");
                }
            }
            ClanDispatch::Study => {
                if let Some(cid) = student
                    && let Some(index) = self.citizens.iter().position(|c| c.id == cid)
                    && self.citizens[index].job != JobId::Geomancer
                    && self.citizens[index].allows_job(JobId::Geomancer, &self.resources)
                {
                    self.complete_promotion(index, JobId::Geomancer, Default::default());
                }
                if self.dialog_bulletin(owner, 237).is_none() {
                    self.offer_clan_gift(owner, 237, "30_geomancy_outro", "i18n(sim.campaigns_quests.geotechnical_study_over)",
                        &lang::message("sim.campaigns_quests.learn_return_become_geologist_please", &[format_args!("{names}")]));
                }
            }
            ClanDispatch::Workshop => {
                if !matches!(self.towns[owner as usize].story.titan.workshop, TitanWorkshop::AwaitingGift | TitanWorkshop::Delivered)
                    && self.dialog_bulletin(owner, 238).is_none()
                {
                    self.deliver_titan_workshop(owner, "50_titan_weapon_help_complete",
                        &lang::message("sim.campaigns_quests.come_back_safely", &[format_args!("{names}"), format_args!("{}", mission.return_reward(self, owner))]));
                }
            }
            ClanDispatch::Recipes => {
                if self.dialog_bulletin(owner, super::relations::RECIPES).is_none() {
                    self.begin_clan_dialog(owner, super::relations::RECIPES, "40_recipe_sharing_outro");
                }
            }
        }
        self.refresh_after_dispatch(owner);
        self.events.push(SimEvent::QuestCompleted { owner, quest_id: id, pos: self.player_camp(owner), is_epic: true });
    }
}

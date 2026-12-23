use sh_assets::i18n as lang;
use super::{BulletinKind, Deserialize, Festival, GameWorld, Progress, Serialize, Stage, now, resolve_text};
use crate::{CitizenTask, campaigns_visitors::{VisitorInfo, VisitorPose}};
use glam::{IVec2, IVec3};
use sh_assets::encounters::festival::Hunt;

//每个藏点只计一次分，翻开伪装保留编号，工人拾取后才从世界移除。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Find {
    id: u32,
    cell: IVec2,
    model: String,
    hidden: bool,
    requested: bool,
    collector: Option<u32>,
}

//找齐或超时都会停止本轮搜索，按实际布置的目标数计算奖档。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Search {
    stage: String,
    pub(super) end: u64,
    notice: u32,
    total: usize,
    pub(super) items: Vec<Find>,
}

//地表开挖时跟随最新地面高度，水中不布置藏点。
fn ground(world: &GameWorld, cell: IVec2) -> Option<IVec3> {
    let y = world.terrain.surface_y(cell.x, cell.y)? + 1;
    Some(IVec3::new(cell.x, y, cell.y))
}

//限时公告只报告进度，不直接透露藏点。
fn status(search: &Search, minute: u64) -> String {
    let left = search.end.saturating_sub(minute);
    lang::message("sim.quests.collected_remaining_hours_minutes_select", &[format_args!("{}", search.total - search.items.len()),
                format_args!("{}", search.total),
                format_args!("{}", left / 60),
                format_args!("{}", left % 60)])
}

impl GameWorld {
    //三种落点按 3、2、1 抽取，狭小地图限制候选次数以免阻塞模拟。
    pub(super) fn begin_search(&mut self, owner: u8, state: &mut Progress, key: &str, hunt: &Hunt) {
        use crate::traveler::departure::{sample_ring, territory};
        let to_cell = |p: glam::Vec3| IVec2::new(p.x.floor() as i32, p.z.floor() as i32);
        let camp = to_cell(self.player_camp(owner));
        let people: Vec<_> = self.citizens.iter().filter(|c| c.owner == owner).map(|c| to_cell(c.pos)).collect();
        let mut lo = camp;
        let mut hi = camp;
        for p in territory(self, Some(owner)) { lo = lo.min(p); hi = hi.max(p); }
        let mut items = Vec::<Find>::new();
        for _ in 0..usize::from(hunt.amount) * 96 {
            if items.len() == hunt.amount as usize { break; }
            let (group, cell) = match self.next_rand_u32() % 6 {
                0..=2 if !people.is_empty() => {
                    let p = people[self.next_rand_u32() as usize % people.len()];
                    let radius = self.loot_count([1, 70]) as i32;
                    (0, sample_ring(self, p, radius))
                }
                5 => (2, lo + IVec2::new(self.loot_count([0, (hi.x - lo.x) as u32]) as i32,
                    self.loot_count([0, (hi.y - lo.y) as u32]) as i32)),
                _ => {
                    let radius = self.loot_count([15, 120]) as i32;
                    (1, sample_ring(self, camp, radius))
                }
            };
            let Some(p) = ground(self, cell) else { continue };
            if !self.terrain.is_walkable(p.x, p.y, p.z) || self.terrain.get(p.x, p.y, p.z).is_water()
                || items.iter().any(|e| (e.cell - cell).length_squared() <= 225) { continue; }
            let models = &hunt.models[group];
            items.push(Find { id: self.alloc_entity_id(), cell, model: models[self.next_rand_u32() as usize % models.len()].clone(),
                hidden: group != 0, requested: false, collector: None });
        }
        let minute = now(self);
        let mut search = Search { end: minute + u64::from(hunt.minutes), stage: key.into(), notice: 0, total: items.len(), items };
        search.notice = self.push_bulletin_for(owner, BulletinKind::Quest, resolve_text(&hunt.start),
            status(&search, minute), None, vec![]);
        state.hunt = Some(search);
    }

    //只给空手的闲置居民派单。被战斗、进食等打断的拾取会重新排队。
    pub(super) fn step_search(&mut self, owner: u8, event: &Festival, search: &mut Search, minute: u64) {
        let Stage::Search { hunt } = &event.stages[&search.stage] else { unreachable!() };
        let mut dispatch = true;
        search.items.retain_mut(|item| {
            if !item.requested { return true; }
            let Some(pos) = ground(self, item.cell) else { return true };
            if let Some(id) = item.collector && let Some(i) = self.citizens.iter().position(|c| c.id == id && c.owner == owner) {
                let c = &self.citizens[i];
                if (c.pos.floor().as_ivec3() - pos).length_squared() <= 1 && !c.is_incapacitated() {
                    if let Some(key) = &hunt.statistic { self.record_stat(i, key, 1); }
                    return false;
                }
                if matches!(c.task, CitizenTask::MoveTo) && c.path.back() == Some(&pos) { return true; }
            }
            item.collector = None;
            if !dispatch { return true; }
            let candidate = self.citizens.iter().enumerate().filter(|(_, c)| c.owner == owner && !c.is_incapacitated()
                && c.golem.is_none() && matches!(c.task, CitizenTask::Idle) && c.carrying.is_none())
                .min_by_key(|(_, c)| (c.pos.floor().as_ivec3() - pos).length_squared());
            dispatch = false;
            if let Some((i, c)) = candidate {
                //已经站在目标格时无需为原地拾取安排一条空路径。
                if (c.pos.floor().as_ivec3() - pos).length_squared() <= 1 {
                    if let Some(key) = &hunt.statistic { self.record_stat(i, key, 1); }
                    return false;
                }
                let id = c.id;
                if self.command_move_citizen(id, pos) { item.collector = Some(id); }
            }
            true
        });
        if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == search.notice) { b.message = status(search, minute); }
    }

    //最低档覆盖未收集和空地图，非满分时均分其余档位。
    pub(super) fn finish_search(&mut self, owner: u8, event: &Festival, state: &mut Progress) -> String {
        let search = state.hunt.take().unwrap();
        let Stage::Search { hunt } = &event.stages[&search.stage] else { unreachable!() };
        let score = search.total - search.items.len();
        let tier = score * (hunt.tiers.len() - 1) / search.total.max(1);
        self.bulletins.retain(|b| b.id != search.notice);
        self.push_bulletin_for(owner, BulletinKind::Info, resolve_text(&hunt.end),
            lang::message("sim.quests.current_round_collection_reached_tranche", &[format_args!("{score}"), format_args!("{}", search.total), format_args!("{}", tier + 1)]), None, vec![]);
        hunt.tiers[tier].clone()
    }

    //房主按所属城镇和当前阶段复核点击，重复请求不会重复得分。
    pub fn request_find(&mut self, owner: u8, id: u32, reveal: bool) -> bool {
        let resources = self.resources.clone();
        let minute = now(self);
        let Some((key, search)) = self.town(owner).story.gm.festivals.iter().find_map(|(k, s)| {
            let h = s.hunt.as_ref()?;
            (h.end > minute && h.items.iter().any(|i| i.id == id && i.hidden == reveal && !i.requested))
                .then(|| (k.clone(), h.stage.clone()))
        }) else { return false };
        let Stage::Search { hunt } = &resources.encounters.festivals[&key].stages[&search] else { unreachable!() };
        let model = reveal.then(|| hunt.models[0][self.next_rand_u32() as usize % hunt.models[0].len()].clone());
        let h = self.town_mut(owner).story.gm.festivals.get_mut(&key).unwrap().hunt.as_mut().unwrap();
        let find = h.items.iter_mut().find(|i| i.id == id).unwrap();
        if let Some(model) = model { find.hidden = false; find.model = model; } else { find.requested = true; }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        true
    }

    //只向发起城镇显示可操作状态，其他玩家不能代为拾取。
    pub fn find_action(&self, owner: u8, id: u32) -> Option<bool> {
        self.town(owner).story.gm.festivals.values().filter_map(|s| s.hunt.as_ref())
            .flat_map(|h| &h.items).find(|i| i.id == id && !i.requested).map(|i| i.hidden)
    }

    //搜索目标借用访客的选中框和命中判定，不占用路网或仓库格。
    pub(crate) fn find_info(&self, id: u32) -> Option<VisitorInfo<'_>> {
        self.players.iter().find_map(|p| {
            let find = self.town(p.player_id).story.gm.festivals.values().filter_map(|s| s.hunt.as_ref())
                .flat_map(|h| &h.items).find(|i| i.id == id)?;
            Some(VisitorInfo { owner: p.player_id, model: &find.model, outfit: None, notice: None,
                name: if find.hidden { lang::tr("sim.quests.s_suspicious_collection") } else { lang::tr("sim.quests.s_holiday_collection") },
                activity: if find.requested { lang::tr("sim.quests.waiting_hearthlings_pick_up") } else if find.hidden { lang::tr("sim.quests.unmask_disguise") } else { lang::tr("sim.quests.designated_hearthlings_collect") } })
        })
    }

    //暂停时隐藏寻物目标，重新开始后保持相同位置。
    pub fn seasonal_finds(&self) -> impl Iterator<Item = (u32, VisitorPose<'_>)> {
        self.towns.iter().filter(|_| !self.paused).flat_map(|t| t.story.gm.festivals.values())
            .filter_map(|s| s.hunt.as_ref()).flat_map(|h| &h.items).filter_map(move |item| {
                let pos = ground(self, item.cell)?.as_vec3() + glam::Vec3::new(0.5, 0.0, 0.5);
                Some((item.id, VisitorPose::standing(&item.model, pos.to_array(), 0.1)))
            })
    }

    //节日营地按已保存的中心和各件偏移摆放，离场后整体撤下。
    pub(crate) fn festival_poses(&self) -> impl Iterator<Item = (Option<u32>, VisitorPose<'_>)> {
        self.seasonal_finds().map(|(id, pose)| (Some(id), pose)).chain(self.towns.iter()
            .flat_map(|t| t.story.gm.festivals.iter()).filter_map(|(event, state)| {
                let (key, [x, z]) = state.camp.as_ref()?;
                let Stage::Camp { pieces, .. } = &self.resources.encounters.festivals[event].stages[key] else { unreachable!() };
                Some((IVec2::new(*x, *z), pieces))
            }).flat_map(move |(center, pieces)| pieces.iter().filter_map(move |(model, [x, z], scale)| {
                let cell = center + IVec2::new(i32::from(*x), i32::from(*z));
                let pos = ground(self, cell)?.as_vec3() + glam::Vec3::new(0.5, 0.0, 0.5);
                Some((None, VisitorPose::standing(model, pos.to_array(), f32::from(*scale) / 100.0)))
            })))
    }
}

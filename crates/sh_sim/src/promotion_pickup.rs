use sh_assets::i18n::{self as lang, ExpectText as _};
use glam::IVec3;
use sh_assets::defs::ResourceId;

use crate::scheduler::drop_carried_for;
use crate::work_supplies::{visit_sources, take_unit, Source};
use crate::{AnimState, BulletinKind, Citizen, CitizenTask, GameWorld, JobId, SimEvent};
use crate::storage::CarriedItem;

mod orders;
pub use orders::{PromotionOrder, PromotionStage};

impl Citizen {
    //职业结算与信物挂点沿用人物外观对应的骨架。
    pub fn promotion_clip<'a>(&self, resources: &'a sh_assets::defs::ResourceCatalog)
        -> &'a sh_assets::vanilla::jobs::PromotionClip {
        let clips = &resources.vanilla.as_ref().expect_text("sim.promotion_pickup.transfer_yet_compiled").promotion;
        match self.race {
            crate::CitizenRace::Rabbit => &clips.rabbit,
            crate::CitizenRace::Goblin => &clips.goblin,
            crate::CitizenRace::Human | crate::CitizenRace::Orc | crate::CitizenRace::Custom(_) => {
                if crate::HumanAppearanceSpec::decode(self.appearance_id).is_female { &clips.female } else { &clips.male }
            }
            crate::CitizenRace::Construct => unreachable!("{}", lang::tr("sim.promotion_pickup.t_get_transfer")),
        }
    }
}

//转职委任记录被预订的那件工具及实际可到达的领取格。
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PromotionPickup {
    pub job: JobId,
    pub(crate) source: Source,
    pub(crate) kind: ResourceId,
    stand: IVec3,
}

//职业树、委任状和条件栏使用同一次库存统计。
pub struct PromotionOption {
    pub can_reserve: bool,
    pub waiting_level: bool,
    pub tools: u32,
    pub in_transit: u32,
    pub reason: Option<String>,
}

impl PromotionOption {
    //实际产出并在运送中的信物可以提前委任。
    pub fn has_tool(&self) -> bool {
        self.tools > 0 || self.in_transit > 0
    }
}

//领取中的信物由货源预约扣除，等候的委任优先使用现货，其次使用在途成品。
pub(crate) struct PromotionStock {
    ready: Vec<u32>,
    total: Vec<u32>,
}

impl PromotionStock {
    //按物品而非职业统计，多个职业共用一种信物时也只能委任一次。
    pub(crate) fn new(world: &GameWorld, citizen: &Citizen) -> Self {
        let owner = citizen.owner;
        let mut ready = world.physical_stock(owner);
        let mut total = ready.clone();
        world.add_incoming_products(owner, &mut total);
        for c in &world.citizens {
            if c.owner != owner || c.id == citizen.id { continue; }
            let Some(job) = c.waiting_promotion() else { continue };
            let Some(id) = world.physical_talisman_res(owner, job) else { continue };
            let idx = id.0 as usize;
            ready[idx] = ready[idx].saturating_sub(1);
            total[idx] = total[idx].saturating_sub(1);
        }
        Self { ready, total }
    }

    //无信物的职业由资格检查决定能否直接转职。
    pub(crate) fn counts(&self, kind: Option<ResourceId>) -> (u32, u32) {
        let Some(id) = kind else { return (0, 0) };
        let idx = id.0 as usize;
        (self.ready[idx], self.total[idx] - self.ready[idx])
    }
}

impl GameWorld {
    //职业树一次清点本城现货、在途和委任余额。
    pub fn promotion_options(&self, c: &Citizen) -> Vec<PromotionOption> {
        let stock = PromotionStock::new(self, c);
        JobId::all(&self.resources).map(|job| {
            let (tools, in_transit) = stock.counts(self.physical_talisman_res(c.owner, job));
            let check = self.check_promotion(c, job);
            let waiting_level = self.promotion_requirement(c, job).is_some_and(|rule| !rule.met());
            let can_reserve = if waiting_level {
                c.promotion_stage(job).is_none() && matches!(self.promotion_candidate(c, job), Ok(Some(_)))
            } else {
                matches!(check, Ok(Some(_))) && tools == 0 && in_transit == 0
            };
            let reason = match check {
                Ok(Some(id)) if can_reserve => Some(lang::trf("sim.promotion_rules.transfers_available_appointment",
                    &[format_args!("{}", self.resources.get(id).display_name)])),
                other => other.err(),
            };
            PromotionOption { tools, in_transit, reason, can_reserve, waiting_level }
        }).collect()
    }

    //换职和去世时只归还在任职业的工具，借调期间也归居民本城。
    pub(crate) fn return_job_tool(&mut self, i: usize) {
        let c = &self.citizens[i];
        if c.job == JobId::Worker { return; }
        let Some(id) = self.physical_talisman_res(c.owner, c.job) else {
            log::error!("{}", lang::trf("sim.promotion_pickup.t_returned_transfer_tools_missing", &[format_args!("{}", c.name), format_args!("{}", c.job.label())]));
            return;
        };
        let item = CarriedItem {
            maker: c.gear.promotion_tool_maker,
            component_id: c.gear.promotion_component,
            ..CarriedItem::new(id, c.gear.promotion_tool_quality, 1)
        };
        drop_carried_for(self, c.cell_pos(), item, Some(c.owner));
    }

    //只有找到可达的实物后才中断居民原来的作业。
    fn try_promotion_pickup(&mut self, i: usize, job: JobId, kind: ResourceId) {
        let Some((source, path)) = self.route_promotion_tool(i, kind) else { return };
        self.stop_for_promotion(i);
        self.begin_tool_pickup(i, job, kind, source, path);
    }

    //委任只执行一次多目标寻路。直线最近的箱柜被隔开时，仍可到其他货位领工具。
    fn route_promotion_tool(&mut self, i: usize, kind: ResourceId) -> Option<(Source, Vec<IVec3>)> {
        let c = &self.citizens[i];
        let start = self.departure_cell(i)?;
        let mut sources = std::collections::HashMap::new();
        let mut goals = Vec::new();
        visit_sources(self, c.owner, false, |id, _| id == kind, |offer| {
            for stand in offer.stands(self) {
                if self.topology.are_connected(start, stand)
                    && let std::collections::hash_map::Entry::Vacant(entry) = sources.entry(stand) {
                    entry.insert(offer.source);
                    goals.push(stand);
                }
            }
            false
        });
        if goals.is_empty() { return None; }
        let path = crate::pathfinder::find_path_to_any(&self.terrain, start, &goals)?;
        let source = sources[path.last().unwrap_or(&start)];
        if let Source::Ground(id) = source {
            self.dropped_items.by_id_mut(id)?.reserved_by = Some(c.id);
        }
        Some((source, path))
    }

    //初次委任与途中改道都保留本次职业、物品和落脚点。
    fn begin_tool_pickup(&mut self, i: usize, job: JobId, kind: ResourceId, source: Source, path: Vec<IVec3>) {
        let c = &mut self.citizens[i];
        let stand = path.last().copied().unwrap_or_else(|| c.cell_pos());
        c.task = CitizenTask::CollectTool(PromotionPickup { job, kind, source, stand });
        c.path = path.into_iter().skip_while(|p| *p == c.cell_pos()).collect();
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //居民抵达后核验站位、接触关系与箱柜预约再扣除实物，失败时尝试改选货源。
    pub(crate) fn collect_promotion_tool(&mut self, i: usize, trip: PromotionPickup) {
        if !self.validate_promotion_tool(i, trip.job, trip.kind) { return; }
        let c = &self.citizens[i];
        let cid = c.id;
        let ready = c.cell_pos() == trip.stand
            && trip.source.contact(self, c.owner, trip.stand).is_some()
            && match trip.source {
                Source::Container(id, grade) => self.reserved_unit_in_box(c, id, trip.kind, grade),
                Source::Ground(_) => true,
            };
        if ready && let Some(item) = take_unit(self, trip.source, trip.kind, cid) {
            self.workshop_item_used(self.citizens[i].owner, trip.kind);
            self.events.push(SimEvent::ItemPickedUp { pos: self.citizens[i].pos });
            let c = &mut self.citizens[i];
            c.task = CitizenTask::Promoting { job: trip.job, tool: item };
            c.set_anim(AnimState::Promote, true);
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        } else {
            self.reroute_promotion(i);
        }
    }

    //委任中止后通知所属城镇，并保留定位居民的入口。
    pub(crate) fn promotion_failed(&mut self, i: usize, job: JobId, reason: &str) {
        self.citizens[i].promotion_order = None;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        let c = &self.citizens[i];
        let (id, owner) = (c.id, c.owner);
        let title = lang::trf("sim.promotion_pickup.unable_take_office", &[format_args!("{}", c.name), format_args!("{}", job.label())]);
        let message = lang::trf("sim.promotion_pickup.hearthlings_retain_their_previous_occupation", &[format_args!("{reason}")]);
        self.push_bulletin(BulletinKind::Info, title, message, None, Vec::new());
        let b = &mut self.bulletins[0];
        b.recipient = Some(owner);
        b.zoom_to_citizen = Some(id);
    }

    //职业是否已经变更同时标记了信物的归属，读档或中断也只结算一次。
    pub(crate) fn step_promotion(&mut self, i: usize, job: JobId, tool: CarriedItem) {
        //短暂受击后继续转职，沿用上一动作仍在推进的时间，避免重复领取或重新换装。
        let c = &mut self.citizens[i];
        if c.anim_state != AnimState::Promote {
            let elapsed = (c.prev_anim_state == AnimState::Promote).then_some(c.prev_anim_time);
            c.set_anim(AnimState::Promote, false);
            if let Some(t) = elapsed { c.anim_time = t; }
        }
        let elapsed = c.anim_time;
        let clip = c.promotion_clip(&self.resources);
        let end = clip.end;
        if elapsed >= clip.change_outfit && c.job != job {
            if !self.validate_promotion_tool(i, job, tool.resource_id()) { return; }
            self.complete_promotion(i, job, Some(tool));
        }
        if elapsed >= end {
            let c = &mut self.citizens[i];
            c.task = CitizenTask::Idle;
            c.set_anim(AnimState::Idle, true);
        }
    }
}

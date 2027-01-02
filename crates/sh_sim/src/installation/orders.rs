use sh_assets::i18n::{self as lang, ExpectText as _};
use super::{Delivery, ItemSource, StockSelection};
use crate::storage::ItemQuality;
use crate::{GameWorld, ResourceId};
use glam::IVec3;
use serde::{Deserialize, Serialize};

//房主确认实际创建的蓝图，并按预约后的同品质余量决定是否保持放置工具。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct PlacementReceipt {
    pub furniture_id: Option<u32>,
    pub more_items: bool,
}

//位置冲突时可继续选址，缺货或超过城镇上限时结束本次放置。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum PlacementError { InvalidLocation, Unavailable, LimitReached, GolemLimit, Denied, MoveUnavailable, QueueFull }

impl PlacementError {
    //本机与联机共用相同的失败提示。
    pub fn message(self) -> &'static str {
        match self {
            Self::InvalidLocation => lang::tr("sim.installation.s_enough_room_support_here"),
            Self::Unavailable => lang::tr("sim.installation.please_re_select_selected_items"),
            Self::LimitReached => lang::tr("sim.installation.number_places_such_institutions_city"),
            Self::GolemLimit => lang::tr("sim.installation.idols_fully_deployed_statues_installed"),
            Self::Denied => lang::tr("sim.installation.current_room_allowed_placed_immediately"),
            Self::MoveUnavailable => lang::tr("sim.installation.original_removed_occupied_cannot_removed"),
            Self::QueueFull => lang::tr("sim.crafting.s_enough_room_workshop_please"),
        }
    }
}

pub type PlacementResult = Result<PlacementReceipt, PlacementError>;

//缺货时仍检查工人能否直接到达安装点，避免把缺货和断路混为一谈。
#[derive(Clone, Copy)]
pub struct DeliveryPreview {
    pub reachable: bool,
    pub missing: bool,
}

//仅在下单时使用本次查到的下标，预约完成后由蓝图编号关联实物。
enum PlacementStock {
    Ground(usize),
    Container { furniture: usize, slot: usize },
    Reserve { key: String, cell: IVec3 },
}

impl GameWorld {
    //同一份货源规则用于挑选最近的实物和判断可否继续放置。
    fn placement_sources(&self, owner: u8, rid: ResourceId, selected: Option<StockSelection>)
        -> impl Iterator<Item = (IVec3, PlacementStock)> + '_ {
        let accepts = move |source, quality| match selected {
            Some(StockSelection::Exact(item)) => item == source,
            Some(StockSelection::Quality(q)) => q == quality,
            Some(StockSelection::Craft { .. }) => false,
            None => true,
        };
        let ground = self.dropped_items.iter().enumerate()
            .filter(move |(_, d)| d.kind == rid && d.reserved_by.is_none() && self.intact_unit(d)
                && accepts(ItemSource::Ground(d.id), d.quality) && self.drop_owner(d) == Some(owner))
            .map(|(index, d)| (d.cell, PlacementStock::Ground(index)));
        let boxes = self.ready_box_units(owner).filter(move |lot| lot.kind == rid)
            .filter_map(move |lot| {
                let f = &self.furniture[lot.furniture];
                let maker = f.storage.as_ref()?.items[lot.slot].maker;
                let source = ItemSource::Container(f.id, lot.quality, maker);
                accepts(source, lot.quality).then_some((f.cell, PlacementStock::Container {
                    furniture: lot.furniture, slot: lot.slot,
                }))
            });
        ground.chain(boxes)
    }

    //账本只提供普通品质，指定货位时不能改从营地领取。
    fn placement_account(&self, owner: u8, rid: ResourceId, selected: Option<StockSelection>) -> Option<String> {
        if matches!(selected, None | Some(StockSelection::Quality(ItemQuality::Normal))) {
            return self.free_fixture_account(owner, rid).map(|(key, _)| key);
        }
        None
    }

    //返回优先货源和当前是否能送达。手动放置允许提前预约，自动补建等工人能走通再领货。
    fn placement_stock(&self, owner: u8, rid: ResourceId, target: &crate::PlacedFurniture,
        selected: Option<StockSelection>) -> Option<(PlacementStock, bool)> {
        let mut sources = self.placement_sources(owner, rid, selected).peekable();
        let account = self.placement_account(owner, rid, selected);
        if sources.peek().is_none() && account.is_none() { return None; }
        let stands = self.installation_stands(target);
        let geomancer = self.resources.get(rid).meta.summon_stone;
        let crew: Vec<_> = self.citizens.iter().filter(|c| c.work_player() == owner && !c.is_incapacitated()
            && (!geomancer || c.job == crate::JobId::Geomancer) && crate::ai::JobCapabilities::for_citizen(self, c).place)
            .map(|c| self.topology.region_of(c.cell_pos())).filter(|&r| r != 0).collect();
        let mut regions = Vec::new();
        for p in stands {
            let region = self.topology.region_of(p);
            if region != 0 && !regions.contains(&region) { regions.push(region); }
        }
        //暂无工人时仍可预先下单。同样可达时仍选离落点最近的实物。
        let rank = |goals: Vec<IVec3>| goals.into_iter().map(|p| self.topology.region_of(p))
            .filter(|r| regions.contains(r)).map(|r| u8::from(!crew.contains(&r))).min().unwrap_or(2);
        let ground = |p| rank(crate::scheduler::adjacent_or_self_cells(&self.terrain, p));
        let mut best = None;
        for (pos, stock) in sources {
            let distance = (pos - target.cell).length_squared();
            if matches!(best, Some(((0, d), _)) if d <= distance) { continue; }
            let access = match stock {
                PlacementStock::Ground(_) | PlacementStock::Reserve { .. } => ground(pos),
                PlacementStock::Container { furniture, .. } => rank(self.installation_stands(&self.furniture[furniture])),
            };
            let score = (access, distance);
            if best.as_ref().is_none_or(|(old, _)| score < *old) { best = Some((score, stock)); }
        }
        //只有营地的普通库存更容易送达，或确实没有实物时才兑现账本。
        if !matches!(best, Some(((0, _), _)))
            && let Some(key) = account
            && let Some(player) = self.players.iter().find(|p| p.player_id == owner && p.is_camp_placed)
            && let Some(cell) = crate::scheduler::drop_cells(self, glam::Vec3::from_array(player.camp_center)
                .floor().as_ivec3(), 1, Some(owner)).into_iter().next()
        {
            let access = ground(cell);
            if best.as_ref().is_none_or(|((old, _), _)| access < *old) {
                return Some((PlacementStock::Reserve { key, cell }, access == 0));
            }
        }
        best.map(|((access, _), stock)| (stock, access == 0))
    }

    //预览不预约实物。沿用正式下单的货源和安装站位，分别检查工人取件、送达两段路。
    pub fn preview_delivery(&self, owner: u8, kind: ResourceId, cell: IVec3, yaw: f32,
        selected: Option<StockSelection>, moving: Option<u32>) -> Option<DeliveryPreview> {
        let item = self.resources.get(kind);
        let spec = item.meta.furniture.as_ref()?;
        let target = crate::PlacedFurniture::new(0, item.uri.clone(), cell, yaw, false, spec.blocks_walk, None);
        let stands = self.installation_stands(&target);
        let mut missing = false;
        let pickup = if let Some(id) = moving {
            Some(self.installation_pickup(Delivery::Relocating(id)))
        } else if matches!(selected, Some(StockSelection::Craft { .. })) {
            None
        } else if let Some((stock, connected)) = self.placement_stock(owner, kind, &target, selected) {
            if !connected { return Some(DeliveryPreview { reachable: false, missing }); }
            Some(match stock {
                PlacementStock::Ground(i) => crate::scheduler::adjacent_or_self_cells(&self.terrain, self.dropped_items[i].cell),
                PlacementStock::Container { furniture, .. } => self.installation_stands(&self.furniture[furniture]),
                PlacementStock::Reserve { cell, .. } => crate::scheduler::adjacent_or_self_cells(&self.terrain, cell),
            })
        } else {
            missing = true;
            None
        };
        let pickup = pickup.as_deref().unwrap_or(&stands);
        let nearest = self.citizens.iter().filter(|c| c.work_player() == owner && !c.is_incapacitated()
            && !matches!(c.task, crate::CitizenTask::Manual { .. }) && crate::ai::JobCapabilities::for_citizen(self, c).place)
            .map(|c| c.cell_pos()).filter(|&p| self.topology.any_connected(p, pickup) && self.topology.any_connected(p, &stands))
            .min_by_key(|&p| (p - cell).length_squared());
        let reachable = nearest.is_some_and(|start| {
            let Some(path) = crate::pathfinder::work_path(self, Some(owner), start, pickup) else { return false };
            let from = path.last().copied().unwrap_or(start);
            stands.contains(&from) || crate::pathfinder::work_path(self, Some(owner), from, &stands).is_some()
        });
        Some(DeliveryPreview { reachable, missing })
    }

    //本地和网络请求都从物品定义读取碰撞信息，普通放置只创建搬运安装任务。
    pub fn submit_placement(&mut self, owner: u8, uri: String, cell: IVec3, yaw: f32,
        instant: bool, selected: Option<StockSelection>) -> PlacementResult {
        let rid = self.resources.find(&uri).ok_or(PlacementError::Unavailable)?;
        if self.resources.get(rid).meta.open_loot { return Err(PlacementError::Unavailable); }
        let spec = self.resources.get(rid).meta.furniture.as_ref().ok_or(PlacementError::Unavailable)?;
        if !instant && spec.hide_placement_ui { return Err(PlacementError::Unavailable); }
        if self.tabletop_drink(&uri) && self.serving_table(cell - IVec3::Y).is_some_and(|t| t.owner != owner) {
            return Err(PlacementError::InvalidLocation);
        }
        let blocks = spec.blocks_walk;
        if instant {
            if selected.is_some() || (owner != 0 && !self.mp_settings.game_speed_anarchy) {
                return Err(PlacementError::Denied);
            }
            let meta = &self.resources.get(rid).meta;
            if !yaw.is_finite() || !self.terrain.in_bounds(cell.x, cell.y, cell.z)
                || ((meta.summon_stone || meta.golem.is_some() || meta.geomancy.is_some() || self.resources.fixtures.rules.contains_key(&rid))
                    && (!self.installation_cell_allowed(rid, cell, yaw, None, None)
                        || self.installation_blocker(rid, cell, yaw).is_some())) {
                return Err(PlacementError::InvalidLocation);
            }
            if let Some(species) = self.sapling_species(rid) {
                if !self.installation_cell_allowed(rid, cell, yaw, None, None) || self.installation_blocker(rid, cell, yaw).is_some() {
                    return Err(PlacementError::InvalidLocation);
                }
                self.plant_sapling(owner, species, cell, yaw, ItemQuality::Normal);
                return Ok(PlacementReceipt { furniture_id: None, more_items: true });
            }
            use crate::geomancy::InstallationEffect;
            let furniture_id = match self.activate_geomancer_stone(owner, &uri, cell, yaw, None) {
                InstallationEffect::Rejected => return Err(PlacementError::InvalidLocation),
                InstallationEffect::Consumed => None,
                InstallationEffect::Installed => {
                    let id = self.dev_instant_place_furniture(owner, uri, cell, yaw, blocks);
                    Some(id)
                }
            };
            self.refresh_town_caps(owner);
            return Ok(PlacementReceipt { furniture_id, more_items: true });
        }
        if let Some(error) = self.placement_limit(owner, rid) { return Err(error); }
        if let Some(StockSelection::Craft { job_idx, recipe }) = selected {
            if spec.build_on_site || (spec.fence.is_none() && !self.ace_enabled()) { return Err(PlacementError::Unavailable); }
            if !self.installation_cell_allowed(rid, cell, yaw, None, None) {
                return Err(PlacementError::InvalidLocation);
            }
            let job = crate::JobId::from_index(&self.resources, job_idx).ok_or(PlacementError::Unavailable)?;
            let key = self.workshop_recipes(owner, job).find(|r|
                r.source_id.0 == recipe && r.primary_item() == rid && r.produced_units(rid) > 0)
                .ok_or(PlacementError::Unavailable)?.id.clone();
            //排入前置配方和目标单全部成功后才占用落点，库存里的同款物品不参与。
            let plan = self.craft_plan(owner, &crate::CraftRequest::Queue {
                job, recipe_id: key, mode: crate::CraftOrderMode::Make(1),
            }).map_err(|_| PlacementError::Unavailable)?;
            self.apply_craft_plan(owner, plan).map_err(|_| PlacementError::QueueFull)?;
            let id = self.place_furniture_blueprint(owner, self.resources.get(rid).uri.clone(), cell, yaw, blocks);
            let queue = &mut self.workshops[job.index()].orders;
            let index = queue.len() - 1;
            queue[index].installation = Some(id);
            self.furniture.last_mut().unwrap().delivery = Delivery::AwaitingCraft { job, order: queue[index].id };
            return Ok(PlacementReceipt { furniture_id: Some(id), more_items: false });
        }
        if spec.build_on_site && selected.is_none() {
            if !self.installation_cell_allowed(rid, cell, yaw, None, None) {
                return Err(PlacementError::InvalidLocation);
            }
            let id = self.place_furniture_blueprint(owner, self.resources.get(rid).uri.clone(), cell, yaw, blocks);
            self.furniture.last_mut().unwrap().delivery = Delivery::Construct;
            return Ok(PlacementReceipt { furniture_id: Some(id), more_items: false });
        }
        let id = self.order_installation(owner, rid, cell, yaw, blocks, selected)?;
        let more_items = !matches!(selected, Some(StockSelection::Exact(_))) && self.placement_limit(owner, rid).is_none() &&
            (self.placement_sources(owner, rid, selected).next().is_some()
                || self.placement_account(owner, rid, selected).is_some());
        Ok(PlacementReceipt { furniture_id: Some(id), more_items })
    }

    //预约地面实物或箱内货位，保留数量、品质与作者。
    fn order_installation(&mut self, owner: u8, rid: ResourceId, cell: IVec3, yaw: f32,
        blocks: bool, selected: Option<StockSelection>) -> Result<u32, PlacementError> {
        if !self.installation_cell_allowed(rid, cell, yaw, None, None) {
            return Err(PlacementError::InvalidLocation);
        }
        let uri = self.resources.get(rid).uri.clone();
        let target = crate::PlacedFurniture::new(0, uri, cell, yaw, false, blocks, None);
        let (source, _) = self.placement_stock(owner, rid, &target, selected).ok_or(PlacementError::Unavailable)?;
        let id = self.place_furniture_blueprint(owner, target.uri, cell, yaw, blocks);
        self.reserve_installation(self.furniture.len() - 1, rid, source);
        Ok(id)
    }

    //原件移走后沿用门洞或复核原有安装面，保留建筑归属与门锁状态。
    pub(crate) fn request_fixture_replacement(&mut self, old: &crate::PlacedFurniture, kind: ResourceId) {
        if !self.mounted_portal(old) && !self.installation_cell_allowed(kind, old.cell, old.yaw, None, None) { return; }
        self.place_furniture_blueprint(old.owner, old.uri.clone(), old.cell, old.yaw, old.blocks_walk);
        let target = self.furniture.last_mut().expect_text("sim.installation.complete_blueprint_registered");
        target.building_id = old.building_id;
        target.locked = old.locked;
        target.gate_closed = old.gate_closed;
        target.delivery = Delivery::AwaitingReplacement;
    }

    //同一轮内，同城同款缺货只查一次。每笔成功预约都会立刻从后续候选里扣除。
    pub(crate) fn supply_fixture_replacements(&mut self) {
        let mut missing = std::collections::BTreeMap::new();
        for index in 0..self.furniture.len() {
            let f = &self.furniture[index];
            if f.built { continue; }
            //中断或载入后只保留仍由对应安装任务持有的预约，蓝图已锁定的货物不改派给其他订单。
            if let Some(who) = f.reserved_by {
                let id = f.id;
                if !self.citizens.by_id(who).is_some_and(|c| matches!(c.task, crate::CitizenTask::BuildWork {
                    kind: crate::BuildWorkKind::BuildStandaloneFurniture { furn_id }, ..
                } if furn_id == id)) {
                    let owner = f.owner;
                    self.return_installation(id, who);
                    self.furniture[index].reserved_by = None;
                    self.labor_requests[owner as usize].install += 1;
                }
                continue;
            }
            if f.delivery != Delivery::AwaitingReplacement || self.dismantling_fixture(f) { continue; }
            let kind = self.resources.find(&f.uri).expect_text("sim.installation.supplementary_blueprint_must_registered_kind");
            let key = (f.owner, kind);
            if let Some(count) = missing.get_mut(&key) {
                *count += u32::from(f.is_repairable());
                continue;
            }
            match self.placement_stock(f.owner, kind, f, None) {
                None => { missing.insert(key, u32::from(f.is_repairable())); }
                Some((_, false)) => continue,
                Some((source, true)) => {
                    self.reserve_installation(index, kind, source);
                    self.labor_requests[key.0 as usize].install += 1;
                    self.rev_world_state = self.rev_world_state.wrapping_add(1);
                }
            }
        }
        //只替战损设施补单，药瓶等日常消耗品仍按原有规则等候现货。
        let mut pending = std::collections::BTreeMap::new();
        for ((owner, kind), count) in missing {
            if count == 0 || !self.town(owner).preferences.auto_craft_killed_items { continue; }
            let stock = pending.entry(owner).or_insert_with(|| {
                let mut stock = vec![0; self.resources.len()];
                self.add_pending_products(owner, None, &mut stock);
                stock
            });
            let need = count.saturating_sub(stock[kind.0 as usize]);
            if need > 0 && let Some(recipe) = self.blueprint_recipe(owner, kind, None)
                && !self.workshops[recipe.job.index()].paused_for(owner, false) {
                let (job, id, batches) = (recipe.job, recipe.id.clone(), recipe.batches_for(kind, need));
                self.enqueue_building_batches(owner, job, &id, batches);
            }
        }
    }

    //整株离地后立刻交给原移栽单，不能被工坊或普通搬运抢先取走。
    pub(crate) fn supply_transplant(&mut self, node: u32, drop: usize) {
        if let Some(id) = self.harvest_node(node).and_then(crate::HarvestNode::transplant_target)
            && let Some(index) = self.furniture.iter().position(|f| f.id == id && f.delivery == Delivery::AwaitingPlant(node)) {
            let owner = self.furniture[index].owner;
            self.reserve_installation(index, self.dropped_items[drop].kind, PlacementStock::Ground(drop));
            self.labor_requests[owner as usize].install += 1;
        } else {
            self.dropped_items[drop].loot_requested_by = self.drop_owner(&self.dropped_items[drop]);
        }
    }

    //第一件主产物留在工匠脚边并立刻预约，其他产物仍由工匠入库。
    pub(crate) fn supply_crafted_fixture(&mut self, job: crate::JobId, batch: usize, kind: ResourceId, cell: IVec3) {
        let order = &mut self.workshops[job.index()].orders[batch];
        let Some(id) = order.installation.take() else { return };
        let Some(index) = self.furniture.iter().position(|f| f.id == id && f.owner == order.owner
            && f.delivery == Delivery::AwaitingCraft { job, order: order.id }) else { return };
        let owner = order.owner;
        let Some(slot) = order.products.iter().position(|p| p.resource_id() == kind) else {
            self.furniture[index].delivery = Delivery::AwaitingReplacement;
            return;
        };
        let item = order.products.remove(slot);
        let drop = crate::scheduler::place_owned_item(self, item, cell, None, Some(owner));
        self.reserve_installation(index, kind, PlacementStock::Ground(drop));
        self.labor_requests[owner as usize].install += 1;
    }

    //新下单和补建共用实物预约，品质和制作者来自这次领到的成品。
    fn reserve_installation(&mut self, index: usize, kind: ResourceId, source: PlacementStock) {
        let id = self.furniture[index].id;
        let (source, quality, maker) = match source {
            PlacementStock::Reserve { key, cell } => {
                let owner = self.furniture[index].owner;
                self.take_reserve(owner, &key, 1);
                let at = crate::scheduler::place_owned_resource(self, kind, cell, ItemQuality::Normal, Some(owner));
                let item = &mut self.dropped_items[at];
                item.reserved_by = Some(id);
                (ItemSource::Ground(item.id), item.quality, item.maker)
            }
            PlacementStock::Ground(index) => {
                let item = &mut self.dropped_items[index];
                item.reserved_by = Some(id);
                (ItemSource::Ground(item.id), item.quality, item.maker)
            }
            PlacementStock::Container { furniture, slot } => {
                let container = &mut self.furniture[furniture];
                let st = container.storage.as_mut().unwrap();
                let unit = st.take_unit_at(slot, &self.resources);
                st.installation_claims.push((id, unit));
                (ItemSource::Container(container.id, unit.quality, unit.maker), unit.quality, unit.maker)
            }
        };
        let target = &mut self.furniture[index];
        target.delivery = Delivery::Waiting(source);
        target.quality = quality;
        target.maker = maker;
        //预约时已经知道成品的品质，门窗血量上限同步按品质计算。
        self.furniture[index].refresh_quality(&self.resources);
        self.ledger.mark_dirty();
    }
}

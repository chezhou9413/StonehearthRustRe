use sh_assets::i18n::{self as lang, ExpectText as _};
use glam::IVec3;

use super::{Delivery, ItemSource};
use crate::build_scheduler::stations;
use crate::pathfinder::{find_path_to_any, work_path};
use crate::scheduler::interrupt_citizen_task;
use crate::{AnimState, CitizenTask, GameWorld, PartyOrder};

impl GameWorld {
    //落点被挖断后可能已经没有可派工的站位，不能等工人抵达才归还预约。
    pub(crate) fn recheck_installation_sites(&mut self) {
        if self.installation_site_revision == Some(self.terrain.nav_revision) { return; }
        self.installation_site_revision = Some(self.terrain.nav_revision);
        let mut invalid = Vec::new();
        for f in self.furniture.iter().filter(|f| !f.built) {
            let Some(kind) = self.resources.find(&f.uri) else { continue };
            let moving = match f.delivery {
                Delivery::Relocating(source) => Some(source),
                _ => None,
            };
            if let Some(reason) = self.installation_problem(kind, f.cell, f.yaw, moving, None, Some(f.id)) {
                invalid.push((f.id, reason));
            } else if self.installation_plants(f).any(|cell| self.nearby_harvest_nodes(cell.as_vec3(), 0.0)
                .any(|node| node.cell == cell && !node.clear_permanently)) {
                invalid.push((f.id, lang::tr("sim.installation.plantation_installed_location_uncleaned_finished")));
            }
        }
        //撤单可能一并改变货源和其他订单的下标。
        for (id, reason) in invalid {
            if let Some(index) = self.furniture.iter().position(|f| f.id == id && !f.built) {
                self.cancel_invalid_placement(index, reason);
            }
        }
    }

    //地形预览和魔像的蓝图本身不挡路，实际生成前还要检查脚下和身体占地。
    pub(super) fn installation_blocker(&self, kind: crate::ResourceId, cell: IVec3, yaw: f32) -> Option<usize> {
        let meta = &self.resources.get(kind).meta;
        let spec = meta.furniture.as_ref()?;
        if let Some(shape) = &meta.terrain_shape {
            let angle = (yaw / std::f32::consts::FRAC_PI_2).round() as i32 * 90;
            let (lo, hi) = spec.fixture_bounds(angle);
            let conflicts = |p: IVec3| {
                let d = p - cell;
                if d.x < lo.x || d.x >= hi.x || d.z < lo.z || d.z >= hi.z { return false; }
                let local = sh_assets::vanilla::geomancy::TerrainShape::turn(d, -angle);
                shape.conflicts_with_stand(local, self.terrain.stand_clearance(p))
            };
            return self.citizens.iter().position(|c| conflicts(c.cell_pos())
                || c.build_stand().is_some_and(|(_, stand)| conflicts(stand)));
        }
        if meta.golem.is_some() {
            return self.citizens.iter().position(|c| c.cell_pos() == cell
                || c.build_stand().is_some_and(|(_, stand)| stand == cell));
        }
        stations::blocking_citizen(self, cell, yaw, Some(spec))
    }

    //取件和送达都沿实际连通的分块寻路，长途搬运保留梯子和地下通路。
    fn route_installation(&mut self, i: usize, goals: &[IVec3], budget: &mut usize) -> bool {
        if *budget == 0 { return false; }
        *budget -= 1;
        let start = self.citizens[i].cell_pos();
        let Some(path) = work_path(self, Some(self.citizens[i].owner), start, goals) else {
            interrupt_citizen_task(self, i, true);
            return false;
        };
        let c = &mut self.citizens[i];
        if let CitizenTask::BuildWork { stand, .. } = &mut c.task {
            *stand = path.last().copied().unwrap_or(start);
        }
        c.held_tool = None;
        if c.anim_state == AnimState::CastGeomancer {
            //原施法位已不再可用，到达新位置后重新开始本次动作。
            c.set_anim(AnimState::CarryIdle, true);
        }
        c.path = path.into();
        true
    }

    //沿用取消订单的库存处理，未取走的原件留在原位，已取走的成品在工人脚下交还。
    pub(crate) fn cancel_invalid_placement(&mut self, index: usize, reason: &str) {
        let f = &self.furniture[index];
        let (id, owner, pos) = (f.id, f.owner, f.pos);
        self.remove_furniture(id);
        self.push_bulletin(crate::ecology::BulletinKind::Info, "i18n(sim.installation.unplaced)".into(),
            reason.into(), None, Vec::new());
        self.bulletins[0].recipient = Some(owner);
        self.bulletins[0].focus_pos = Some(pos.to_array());
    }

    //工地和独立安装都只请本城空闲、没有搬运物或玩家指令的居民让路。
    pub(crate) fn may_step_aside(&self, other: usize, owner: u8) -> bool {
        let c = &self.citizens[other];
        c.owner == owner && matches!(c.task, CitizenTask::Idle) && c.path.is_empty()
            && c.carrying.is_none() && c.carrying_reserve.is_none() && !c.is_incapacitated()
            && !self.town(owner).town_alert && self.current_order(c).0 == PartyOrder::None
            && !self.on_expedition(c)
    }

    //站位已经排除了将被占用的区域，沿实际通路移动到最近的空位。
    pub(crate) fn step_aside(&mut self, other: usize, stands: &[IVec3], budget: &mut usize) -> bool {
        let c = &mut self.citizens[other];
        *budget -= 1;
        let Some(path) = find_path_to_any(&self.terrain, c.cell_pos(), stands) else { return false; };
        c.task = CitizenTask::MoveTo;
        c.path = path.into();
        true
    }

    //等候阻挡者离开，已有指令的居民继续处理原任务。
    fn wait_for_space(&mut self, i: usize, other: usize, stands: &[IVec3], budget: &mut usize) {
        let c = &self.citizens[other];
        if c.is_incapacitated() || (c.build_stand().is_some() && c.path.is_empty()
            && (c.anim_state == AnimState::CarryIdle || (c.anim_state == AnimState::CastGeomancer && c.idle_timer > 0.0))) {
            //两人互占安装位或有人倒地时释放工位，避免互相等候。
            interrupt_citizen_task(self, i, true);
            return;
        }
        if *budget > 0 && self.may_step_aside(other, self.citizens[i].work_player())
            && !self.step_aside(other, stands, budget)
        {
            interrupt_citizen_task(self, i, true);
            return;
        }
        let c = &mut self.citizens[i];
        c.held_tool = None;
        //施法最后一刻有人走入落点时，保留结束姿势，空出来后直接交付。
        if c.anim_state != AnimState::CastGeomancer {
            c.set_anim(if c.carrying.is_some() { AnimState::CarryIdle } else { AnimState::Idle }, false);
        }
        c.idle_timer = crate::work_supplies::TRANSFER_TIME;
    }

    //检查工人、货源和落点。只在持有对应成品并到达可用工位时返回安装动作。
    pub(crate) fn advance_installation(&mut self, i: usize, id: u32, stand: IVec3, budget: &mut usize) -> Option<AnimState> {
        let c = &self.citizens[i];
        let (who, cell) = (c.id, c.cell_pos());
        let Some(index) = self.furniture.iter().position(|f| f.id == id && !f.built && f.reserved_by == Some(who)) else {
            interrupt_citizen_task(self, i, false);
            return None;
        };
        let f = &self.furniture[index];
        let delivery = f.delivery;
        let Some(kind) = self.resources.find(&f.uri) else {
            self.cancel_invalid_placement(index, lang::tr("sim.installation.we_t_find_definition_item"));
            return None;
        };
        let moving = match delivery {
            Delivery::Relocating(source) => Some(source),
            _ => None,
        };
        let pickup = matches!(delivery, Delivery::Waiting(_) | Delivery::Relocating(_));
        if pickup {
            if *budget == 0 { return None; }
            let goals = self.installation_pickup(delivery);
            if !goals.contains(&cell) {
                self.route_installation(i, &goals, budget);
                return None;
            }
        }
        if let Delivery::Carrying(worker) = delivery {
            if who != worker {
                interrupt_citizen_task(self, i, false);
                return None;
            }
            if c.carrying != Some(kind) || c.carrying_quality != f.quality || c.carrying_maker != f.maker {
                self.cancel_invalid_placement(index, lang::tr("sim.installation.workers_have_items_don_t"));
                return None;
            }
        } else if c.carrying.is_some() {
            interrupt_citizen_task(self, i, false);
            return None;
        }
        //取件前、到位时和交付前共用相同的支撑与占地检查。
        let meta = &self.resources.get(kind).meta;
        if let Some(problem) = self.installation_problem(kind, f.cell, f.yaw, moving, None, Some(id)) {
            self.cancel_invalid_placement(index, problem);
            return None;
        }
        let stands = self.installation_stands(f);
        if pickup {
            let source = match delivery {
                Delivery::Waiting(ItemSource::Ground(drop)) => self.dropped_items.by_id(drop).filter(|d| d.kind == kind && d.reserved_by == Some(id)).map(|d| d.pos),
                Delivery::Waiting(ItemSource::Container(source, ..)) | Delivery::Relocating(source) =>
                    self.furniture.iter().find(|f| f.id == source && f.built).map(|f| f.pos),
                _ => None,
            };
            //原箱堵住通道时先按搬走后的占地寻路。确认有路之前，原件和箱中物品都留在原处。
            let blocked_by = moving.filter(|_| !self.topology.any_connected(cell, &stands))
                .and_then(|old| self.furniture.iter().position(|src| src.id == old && src.blocks_walk && src.storage.is_some()));
            if let Some(old) = blocked_by {
                self.furniture[old].sync_occupancy(&mut self.terrain, &self.resources, false);
                let open = self.installation_stands(&self.furniture[index]);
                let reachable = self.route_installation(i, &open, budget);
                self.furniture[old].sync_occupancy(&mut self.terrain, &self.resources, true);
                if !reachable { return None; }
            } else if !self.route_installation(i, &stands, budget) {
                return None;
            }
            if let Some(pos) = source && let Some(item) = self.take_installation(index, Some(who)) {
                self.citizens[i].pick_up_item(item, pos);
                if self.citizens[i].golem.is_none() {
                    self.events.push(crate::resources::SimEvent::ItemPickedUp { pos });
                }
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
            } else {
                interrupt_citizen_task(self, i, true);
            }
            return None;
        }
        if cell != stand || !stands.contains(&cell) {
            self.route_installation(i, &stands, budget);
            return None;
        }
        if let Some(other) = self.installation_blocker(kind, f.cell, f.yaw) {
            self.wait_for_space(i, other, &stands, budget);
            return None;
        }
        if meta.summon_stone { return Some(AnimState::CastGeomancer); }
        //普通成品放稳后交给蓝图，安装工可以换人。带保质期和份数的物品保留在手中直到安装结束。
        if matches!(delivery, Delivery::Carrying(_)) && c.carrying_food == Default::default() {
            let pos = f.pos;
            let worker = &mut self.citizens[i];
            if !worker.fixture_putdown_done(pos) { return None; }
            let item = worker.take_hand_cargo().expect_text("sim.installation.workers_have_reviewed_hold_their");
            let target = &mut self.furniture[index];
            target.quality = item.quality;
            target.maker = item.maker;
            target.component_id = item.component_id;
            target.delivery = Delivery::OnSite;
            self.events.push(crate::resources::SimEvent::ItemDelivered { pos, kind, animated: true });
            self.ledger.mark_dirty();
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
        //品质在交付时才写入，门窗血量上限要跟着品质重算。
        self.furniture[index].refresh_quality(&self.resources);
        Some(AnimState::Work)
    }
}

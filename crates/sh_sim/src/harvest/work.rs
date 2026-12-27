use sh_assets::i18n::ExpectText as _;
use glam::IVec3;
use sh_assets::vanilla::materials::MaterialMask;

use crate::calendar::SIM_SECONDS_PER_HOUR;
use crate::scheduler::place_owned_resource;
use crate::storage::ItemQuality;
use crate::town::journal::JournalEvent;
use crate::{AnimState, CitizenTask, GameWorld, HarvestKind, HeldTool, SimEvent, TownBannerBuff};

impl GameWorld {
    //植株生成时确定周期，同一株在历次采摘后沿用相同的浮动量。
    pub(crate) fn renewal_period(&mut self, kind: HarvestKind) -> Option<f32> {
        let base = kind.regrow_duration_in(&self.resources, self.biome)?;
        let spread = kind.landscape(&self.resources, self.biome).map_or(0.0, |e| e.renewal_spread);
        let seconds = (spread * 3600.0).round() as u32;
        let extra = if seconds == 0 { 0 } else { 1 + self.next_rand_u32() % seconds };
        Some(base + extra as f32 * SIM_SECONDS_PER_HOUR / 3600.0)
    }

    //按三段动作的帧数和速度推进。返回真时由派工器在本轮结束后移除采集点。
    pub(crate) fn step_harvest(&mut self, i: usize, idx: usize, elapsed: f32, dt: f32) -> bool {
        let node = &self.harvest_nodes[idx];
        let (node_id, kind, pos) = (node.id, node.kind, node.pos);
        let plant = kind.landscape(&self.resources, self.biome);
        let trunk = plant.and_then(|p| p.timber);
        let timber = trunk.filter(|_| node.clear_permanently);
        let chop = kind.uses_chop_anim() || timber.is_some();
        let shovel = node.uproot || plant.is_some_and(|e| e.shovel);
        let (anim, tool, duration, speed) = if shovel && self.citizens[i].kit_tool(self, HeldTool::Shovel).is_some() {
            (AnimState::Work, Some(HeldTool::Shovel), 100.0 / 30.0, 1.0)
        } else if chop {
            (AnimState::Chop, Some(HeldTool::Axe), 35.0 / 30.0, 1.0)
        } else if kind.uses_pickaxe() {
            let rules = self.resources.construction_rules();
            (AnimState::Work, Some(HeldTool::Pickaxe), rules.mine_duration, rules.mine_speed)
        } else {
            (AnimState::Fiddle, None, 100.0 / 30.0, 1.0)
        };
        let worker = &self.citizens[i];
        let now = elapsed + dt * worker.effective_work_speed(self) * tool.map_or(1.0, |t| worker.tool_speed(self, t));
        //到达和真正收取时复核落脚点，封路或地形变化后不能隔墙继续清障。
        if (elapsed == 0.0 || now >= duration)
            && !crate::scheduler::collect_adjacent_cells_for_node(&self.terrain, node).contains(&worker.cell_pos()) {
            crate::scheduler::interrupt_citizen_task(self, i, false);
            return false;
        }
        let worker = &mut self.citizens[i];
        let dir = pos - worker.pos;
        if dir.x * dir.x + dir.z * dir.z > 1e-4 { worker.yaw = dir.x.atan2(dir.z); }
        worker.set_anim(anim, false);
        worker.held_tool = tool;
        worker.anim_time = now * speed;
        if (chop && elapsed < 0.2 && now >= 0.2) || (kind.uses_pickaxe() && now >= duration) {
            self.events.push(SimEvent::HarvestHit {
                pos: worker.pos, yaw: worker.yaw, citizen_id: worker.id, pickaxe: kind.uses_pickaxe(),
            });
        }
        if now < duration {
            worker.task = CitizenTask::Harvest { node_id, swing_timer: now };
            return false;
        }

        //一次动作只发放一次产物。中断时保留已扣的耐久，重新派工不重复发放。
        let uproot = node.uproot;
        let item = if timber.is_some() {
            timber
        } else if node.depleted {
            None
        } else if uproot {
            node.transplant_item(&self.resources, self.biome, worker.work_player())
        } else {
            kind.drop_resource(&self.resources, self.biome)
                .or_else(|| kind.landscape(&self.resources, self.biome)?.guaranteed.first().copied())
        };
        let cost = if node.depleted && timber.is_none() {
            //采空后只拔除植株，不能再次结算果实或伴生掉落。
            node.durability
        } else if uproot {
            let owner = worker.work_player();
            let stand = worker.cell_pos();
            let cost = node.durability;
            let quality = node.quality;
            let cell = self.harvest_drop_cell(stand, 0, 2);
            let index = place_owned_resource(self, item.expect_text("sim.harvest.plant_must_kind"), cell, quality, Some(owner));
            self.supply_transplant(node_id, index);
            cost
        } else {
            self.collect_harvest(i, idx, timber)
        };
        let repeat = self.town(self.citizens[i].work_player()).preferences.enable_auto_harvest;
        let node = &mut self.harvest_nodes[idx];
        //果实每轮只采一次，树干保留独立的砍伐进度。
        if trunk.is_none() || node.clear_permanently {
            node.durability -= cost;
            if node.durability > 0.0 {
                self.citizens[i].task = CitizenTask::Harvest { node_id, swing_timer: now - duration };
                return false;
            }
        }

        let harvested = !uproot && !node.depleted;
        if uproot {
            self.events.push(SimEvent::ItemPickedUp { pos });
        } else {
            let berry_sound = kind.landscape(&self.resources, self.biome).is_some_and(|e| e.berry_sound);
            self.events.push(SimEvent::HarvestComplete { owner: self.citizens[i].work_player(), pos, kind, berry_sound });
        }
        let remove = uproot || node.clear_permanently || node.renewal_period.is_none();
        if let Some(period) = node.renewal_period.filter(|_| !remove) {
            node.depleted = true;
            node.regrow_timer = period;
            let owner = node.harvest_owner.filter(|_| repeat);
            self.harvest_index.set_marked(node, None);
            if owner.is_some() {
                node.auto_harvest = true;
                self.harvest_index.set_marked(node, owner);
            }
        } else {
            if let Some((min, max)) = node.collision_bounds() {
                self.terrain.remove_collision_box(min, max);
            }
            if kind.is_tree() || timber.is_some() {
                self.journal_note(i, JournalEvent::Chop, "");
            } else if matches!(kind, HarvestKind::EvilRoot | HarvestKind::Bramble(_)) {
                self.reward_titan_harvest(i, kind);
            }
        }
        //整棵树倒下才落枝捆，摘果、移栽和中途离开均不触发。
        if !uproot && remove && (kind.is_tree() || timber.is_some())
            && let Some(item) = kind.landscape(&self.resources, self.biome).and_then(|p| p.felling_product)
        {
            let c = &self.citizens[i];
            self.drop_gathered_items(c.work_player(), c.cell_pos(), vec![(item, ItemQuality::Normal)]);
        }
        if harvested && kind.is_tree() && remove {
            self.drop_tree_hive(i, kind);
            if !self.harvest_nodes[idx].clear_permanently {
                self.leave_tree_stump(idx, self.citizens[i].work_player());
            }
        }
        if harvested && !self.resources.titles.harvest.is_empty() {
            let resources = self.resources.clone();
            let table = &resources.titles.harvest;
            let group = match kind {
                HarvestKind::BerryBush | HarvestKind::GiftBerry => "berry",
                k if k.uses_pickaxe() => "boulder",
                k if k.is_tree() => "tree",
                _ => "",
            };
            if let Some(key) = kind.landscape(&resources, self.biome)
                .and_then(|e| table.get(&e.uri)).or_else(|| table.get(group)) {
                self.record_stat(i, key, 1);
            }
        }
        if !chop && !kind.uses_pickaxe() {
            crate::world_gameplay::traits::plant_contact(self, i);
            if let Some(item) = item {
                let name = self.resources.get(item).display_name.clone();
                self.journal_note(i, JournalEvent::Gather, &name);
            }
        }
        let worker = &mut self.citizens[i];
        worker.held_tool = None;
        worker.task = CitizenTask::Idle;
        worker.idle_timer = 0.05;
        remove
    }

    //砍树留下同位置、朝向和品质的树桩，移栽和施工清障不占回刚腾出的地块。
    fn leave_tree_stump(&mut self, idx: usize, owner: u8) {
        let tree = &self.harvest_nodes[idx];
        let Some(alias) = tree.kind.landscape(&self.resources, self.biome).and_then(|node| node.stump.as_ref()) else { return };
        let catalog = &self.resources.vanilla.as_ref().unwrap().landmarks;
        let species = catalog.stumps[alias];
        let stump = &catalog.flora[species as usize];
        let kind = HarvestKind::flora(species, stump, tree.yaw);
        let (quality, planted) = (tree.quality, tree.planted_by);
        self.insert_harvest_node(kind, tree.cell, tree.yaw, stump.scale);
        let auto = self.town(owner).preferences.auto_harvest_tree_stumps;
        let node = self.harvest_nodes.last_mut().unwrap();
        node.quality = quality;
        node.planted_by = planted;
        if auto {
            node.auto_harvest = true;
            self.harvest_index.set_marked(node, Some(owner));
            self.labor_requests[owner as usize].harvest += 1;
        }
    }

    //伴生种子单独抽取，活力旗只降低产出木材时的耐久消耗。
    fn collect_harvest(&mut self, i: usize, idx: usize, timber: Option<crate::ResourceId>) -> f32 {
        let node = &self.harvest_nodes[idx];
        let owner = node.harvest_owner.expect_text("sim.harvest.collecting_tasks_require_order_town");
        let kind = node.kind;
        let stand = self.citizens[i].cell_pos();
        let renewable = timber.is_none() && node.renewal_period.is_some();
        let quality = node.quality;
        //普通植株和地标共用完整的掉落组，概率产物和固定产物分别落地。
        let resources = self.resources.clone();
        let mut first = None;
        if timber.is_none() && let Some(table) = kind.landscape(&resources, self.biome).and_then(|e| e.loot.as_ref()) {
            let (mut items, _) = self.draw_owned_loot(owner, node.cell, table);
            for (_, grade) in &mut items { *grade = (*grade).max(quality); }
            first = items.first().copied();
            self.drop_gathered_items(owner, stand, items);
        }
        let Some(item) = timber.or_else(|| kind.drop_resource(&self.resources, self.biome)) else {
            if renewable && let Some(item) = first { self.extra_renewable_product(i, item); }
            return 1.0;
        };
        let p = if renewable {
            if self.terrain.get(stand.x, stand.y, stand.z).is_air() && self.harvest_space_free(stand) { stand }
            else { self.harvest_drop_cell(stand, 0, 2) }
        } else {
            self.harvest_drop_cell(stand, 0, 4)
        };
        place_owned_resource(self, item, p, quality, Some(owner));
        if renewable { self.extra_renewable_product(i, (item, quality)); }
        if (kind.is_tree() || timber.is_some()) && self.town(owner).has_banner(TownBannerBuff::Vitality)
            && self.resources.get(item).meta.material_mask.intersects(MaterialMask(MaterialMask::WOOD)) {
            1.0 / 1.3333
        } else {
            1.0
        }
    }

    //牧羊人的额外收获复制本次得到的单件主产物，不重复抽取伴生物。
    pub(crate) fn extra_renewable_product(&mut self, worker: usize, (item, quality): (crate::ResourceId, ItemQuality)) {
        let c = &self.citizens[worker];
        if !self.job_benefits(c).extra_harvest { return; }
        let (owner, stand) = (c.owner, c.cell_pos());
        for _ in 1..self.resources.careers.abundant_shearing {
            let cell = self.harvest_drop_cell(stand, 1, 5);
            place_owned_resource(self, item, cell, quality, Some(owner));
        }
    }

    //采矿和植株的额外产物散落在工人身边，归下达任务的城镇。
    pub(crate) fn drop_gathered_items(&mut self, owner: u8, stand: IVec3, items: Vec<(crate::ResourceId, ItemQuality)>) {
        for (item, quality) in items {
            let cell = self.harvest_drop_cell(stand, 1, 3);
            place_owned_resource(self, item, cell, quality, Some(owner));
            if self.resources.get(item).meta.equipment.is_some() { self.equipment_dirty = true; }
        }
    }

    //牧场和猎场可能位于营地边界，落点按作业位置选择，物品归属跟随作业城镇。
    pub(crate) fn drop_animal_product(&mut self, owner: u8, stand: IVec3, kind: crate::ResourceId, quality: ItemQuality) {
        let cell = self.harvest_drop_cell(stand, 0, 2);
        place_owned_resource(self, kind, cell, quality, Some(owner));
    }

    //已经检查过站位，落货时再避开植株、散货和仓位。
    fn harvest_space_free(&self, p: IVec3) -> bool {
        !self.is_plot_blocked_by_obstacle(p)
            && !self.stockpile_lookup.contains_key(&p)
            && !self.dropped_items.iter().any(|d| d.cell == p)
    }

    //在工人能到达的同层地面上按产物范围分散放置，避开正在施工的格子。
    fn harvest_drop_cell(&mut self, stand: IVec3, min: i32, max: i32) -> IVec3 {
        let region = self.topology.region_of(stand);
        let mut first = None;
        for p in self.placement_cells(stand, min, max) {
            if (region != 0 && self.topology.region_of(p) != region)
                || !self.terrain.is_walkable(p.x, p.y, p.z)
                || !self.terrain.get(p.x, p.y, p.z).is_air() || self.construction_at(p) { continue; }
            first.get_or_insert(p);
            if self.harvest_space_free(p) { return p; }
        }
        //同层空地用尽后，从工人脚下沿台阶寻找可达的干地。
        crate::scheduler::drop_cells(self, stand, 1, None).into_iter()
            .find(|&p| (region == 0 || self.topology.region_of(p) == region) && self.harvest_space_free(p))
            .or(first).unwrap_or(stand)
    }
}

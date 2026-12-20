use sh_assets::i18n::{self as lang, ExpectText as _};
use crate::{GameWorld, PartyOrder, combat::CombatTarget};

//同一轮清剿里，暂时绕过这名队员走不到的目标，其他队员仍可进攻。
#[derive(Debug, Clone)]
pub(super) struct SiegeBlock {
    camp: u32,
    failed: Vec<CombatTarget>,
    retry_at: u64,
    nav: u64,
    notified: bool,
}

impl GameWorld {
    //房主解析真实位置，客机不能借地点命令绕过迷雾、停战或构件检查。
    pub(crate) fn issue_siege(&mut self, owner: u8, index: u8, citizen: Option<u32>, camp: u32, part: Option<usize>) {
        if index as usize >= crate::PARTY_COUNT { return; }
        let Some(position) = self.siege_position_for_order(camp, part) else { return };
        if !self.terrain_explored_for(owner, position.into()) {
            //只探索到外围建筑时，仍允许从已发现的构件发起整营清剿。
            if part.is_some() || !self.camp_scenery().filter(|c| c.id == camp).any(|c| {
                let data = self.resources.vanilla.as_ref().expect_text("sim.orders.camp_needs_battle_data");
                (0..c.props.len()).any(|p| c.attackable_piece(data, p)
                    && self.terrain_explored_for(owner, c.prop_world_pos(&self.terrain, p)))
            }) { return; }
        }
        self.assign_order(owner, index, citizen, PartyOrder::Siege { camp, part, position }, None);
    }

    //有些事件在营火熄灭时移除营地，仍留在地图上的敌对守军继续计入清剿。
    pub(crate) fn camp_defenders(&self, id: u32) -> impl Iterator<Item = &crate::HostileUnit> {
        self.hostiles.iter().filter(move |h| h.camp_id == Some(id) && h.hp > 0.0
            && h.kind != crate::MonsterKind::TitanGary && !self.hostile_at_truce(h))
    }

    //单点命令只跟随原构件。整营命令在最后一座建筑和最后一名守军消失后结束。
    pub(super) fn siege_position_for_order(&self, id: u32, part: Option<usize>) -> Option<[f32; 3]> {
        let camp = self.camp_scenery().find(|c| c.id == id && !c.peaceful_truce)?;
        let data = self.resources.vanilla.as_ref().expect_text("sim.orders.camp_needs_battle_data");
        if let Some(part) = part {
            return camp.attackable_piece(data, part).then(|| camp.prop_world_pos(&self.terrain, part).to_array());
        }
        let active = (0..camp.props.len()).any(|p| camp.attackable_piece(data, p))
            || self.camp_defenders(id).next().is_some();
        active.then_some(camp.center)
    }

    //只有实际搜索失败才记入冷却，行走中和等待攻击动作不算受阻。
    pub(crate) fn block_siege_target(&mut self, i: usize, target: CombatTarget) {
        let c = &self.citizens[i];
        let (PartyOrder::Siege { camp, .. }, _) = self.current_order(c) else { return };
        let blocks = &mut self.towns[c.owner as usize].orders.siege_blocks;
        let block = blocks.entry(c.id).or_insert_with(|| SiegeBlock {
            camp, failed: Vec::new(), retry_at: 0, nav: self.terrain.nav_revision, notified: false,
        });
        if block.failed.is_empty() {
            block.retry_at = self.tick_count + crate::nav::FAILED_TARGET_COOLDOWN_TICKS;
        }
        block.failed.push(target);
    }

    //临时无路时保留命令。地形变化立即重选，静态障碍按寻路冷却再次检查。
    pub(super) fn refresh_siege_blocks(&mut self, owner: u8) {
        let mut blocks = std::mem::take(&mut self.towns[owner as usize].orders.siege_blocks);
        blocks.retain(|&id, block| {
            let Some(c) = self.citizens.iter().find(|c| c.id == id) else { return false };
            if !matches!(self.current_order(c).0, PartyOrder::Siege { camp, .. } if camp == block.camp) { return false; }
            if block.nav != self.terrain.nav_revision || self.tick_count >= block.retry_at {
                block.nav = self.terrain.nav_revision;
                block.failed.clear();
            }
            true
        });
        self.towns[owner as usize].orders.siege_blocks = blocks;
    }

    //按队员排除已尝试过的构件和守军。
    pub(crate) fn siege_exclusions(&self, c: &crate::Citizen) -> &[CombatTarget] {
        self.town(c.owner).orders.siege_blocks.get(&c.id).map_or(&[], |b| &b.failed)
    }

    //一座营地在同一轮受阻时只向发令城镇提示一次。
    pub(crate) fn report_siege_block(&mut self, i: usize) {
        let (owner, id) = (self.citizens[i].owner, self.citizens[i].id);
        let blocks = &mut self.towns[owner as usize].orders.siege_blocks;
        let Some(block) = blocks.get_mut(&id) else { return };
        if block.notified || block.failed.is_empty() { return; }
        block.notified = true;
        let camp = block.camp;
        if blocks.iter().any(|(&other, b)| other != id && b.camp == camp && b.notified) { return; }
        let site = self.camp_scenery().find(|c| c.id == camp).map_or(lang::tr("sim.orders.rest_guards"), |c| c.name.as_str());
        let text = lang::trf("sim.orders.some_crew_t_get_command", &[format_args!("{site}")]);
        self.push_bulletin_for(owner, crate::BulletinKind::Info, "i18n(sim.orders.attack_blocked)".into(), text, None, Vec::new());
    }
}

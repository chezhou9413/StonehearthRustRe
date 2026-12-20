use glam::{IVec3, Vec3};

use crate::{AnimState, Citizen, CitizenRace, CitizenTask, GameWorld, SimEvent};

//五段男女动画使用相同的帧数，动作播放结束后才切换位置。
const ACTIONS: [(AnimState, u16); 5] = [
    (AnimState::WatchUp, 150),
    (AnimState::DanceHandsUp, 100),
    (AnimState::DanceShuffle, 95),
    (AnimState::DanceMonkey, 105),
    (AnimState::Reservation, 150),
];

impl Citizen {
    //解困仅供无任务、无路径且未失去行动能力的居民使用。
    pub fn can_teleport(&self) -> bool {
        self.race != CitizenRace::Construct && matches!(self.task, CitizenTask::Idle)
            && self.path.is_empty() && self.conversation.is_none() && !self.is_incapacitated()
            && !self.buffs.has(crate::buffs::BuffKind::Lightning)
    }
}

impl GameWorld {
    //客户端与服务端共用落点判定。水平范围在居民六十四格视野之内，不要求与脚下连通。
    pub fn teleport_target(&self, owner: u8, id: u32, cell: IVec3) -> Option<usize> {
        let i = self.citizens.iter().position(|c| c.id == id && c.owner == owner)?;
        let c = &self.citizens[i];
        if !c.can_teleport() || self.campaigns.titan.snared(id) || c.teleport_day == Some(self.calendar.elapsed_days)
            || !self.terrain.in_bounds(cell.x, cell.y, cell.z) { return None; }
        let delta = (c.cell_pos() - cell).abs();
        (delta.x.max(delta.z) <= 20 && self.teleport_standable(cell)).then_some(i)
    }

    //目标脚下必须有实心顶面，不能悬在梯子或深水中。
    pub(crate) fn teleport_standable(&self, cell: IVec3) -> bool {
        self.terrain.is_solid_support(cell.x, cell.y - 1, cell.z)
            && self.terrain.is_walkable(cell.x, cell.y, cell.z)
    }

    //确认选点时开始当天的冷却，右键取消选择不会消耗次数。
    pub(crate) fn begin_teleport(&mut self, owner: u8, id: u32, cell: IVec3) {
        let Some(i) = self.teleport_target(owner, id, cell) else { return; };
        let (action, frames) = ACTIONS[self.next_rand_u32() as usize % ACTIONS.len()];
        let c = &mut self.citizens[i];
        let duration = frames as f32 / 30.0;
        c.teleport_day = Some(self.calendar.elapsed_days);
        c.task = CitizenTask::Teleport { cell, duration };
        c.set_anim(action, true);
        if action == AnimState::WatchUp {
            self.events.push(SimEvent::CitizenEmote { pos: c.pos, citizen_id: id, action });
        }
    }

    //动作期间若落点被建造或挖掘改变，保留原位并退回次数。
    pub(crate) fn finish_teleport(&mut self, i: usize, cell: IVec3) {
        let valid = self.teleport_standable(cell);
        let c = &mut self.citizens[i];
        if valid {
            let from = c.pos;
            c.pos = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
            self.events.push(SimEvent::Teleported { citizen_id: c.id, from, to: c.pos });
        } else {
            c.teleport_day = None;
        }
        c.task = CitizenTask::Idle;
        c.set_anim(AnimState::Idle, true);
        if valid { self.record_stat(i, "totals/teleportation", 1); }
    }
}

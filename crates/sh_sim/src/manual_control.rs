use crate::{Citizen, CitizenTask, GameWorld, multiplayer::CitizenControl, scheduler::interrupt_citizen_task};

impl GameWorld {
    //不能中断离城、换装、救护和已经坐下或躺下的居民。
    pub fn can_control_citizen(&self, owner: u8, c: &Citizen) -> bool {
        c.owner == owner && self.can_join_party(c) && !c.is_incapacitated()
            && c.conversation.is_none() && c.working_for.is_none()
            && !self.campaigns.titan.snared(c.id) && !c.buffs.has(crate::buffs::BuffKind::Lightning)
            && !matches!(c.task, CitizenTask::Rescue { .. } | CitizenTask::HealPatient { .. }
                | CitizenTask::Sleep { .. } | CitizenTask::Eat { .. } | CitizenTask::AwaitExit { .. }
                | CitizenTask::Teleport { .. } | CitizenTask::Farewell { .. } | CitizenTask::Panic { .. })
    }

    //主机只接受方向输入。接管时归还原工作的预约，交还控制时恢复自动派工。
    pub(crate) fn control_citizen(&mut self, owner: u8, id: u32, input: CitizenControl) {
        let Some(i) = self.owned_citizen_index(owner, id) else { return };
        let active = matches!(self.citizens[i].task, CitizenTask::Manual { .. });
        let direction = match input {
            CitizenControl::Begin if !active && self.can_control_citizen(owner, &self.citizens[i]) => {
                if let Some(prev) = self.citizens.iter().position(|c| c.owner == owner && matches!(c.task, CitizenTask::Manual { .. })) {
                    interrupt_citizen_task(self, prev, false);
                }
                interrupt_citizen_task(self, i, false);
                [0; 3]
            }
            CitizenControl::Move(dir) if active && dir.iter().all(|v| (-1..=1).contains(v))
                && (dir[1] == 0 || dir[0] == 0 && dir[2] == 0) => dir,
            CitizenControl::End if active => {
                interrupt_citizen_task(self, i, false);
                return;
            }
            _ => return,
        };
        self.citizens[i].task = CitizenTask::Manual { direction, expires: self.tick_count + 40 };
    }

    //每次只走向一个相邻格。台阶、转角和梯子沿用寻路器的净空及碰撞判定。
    pub(crate) fn step_controlled_citizen(&mut self, i: usize, direction: [i8; 3], expires: u64) {
        if self.tick_count >= expires {
            interrupt_citizen_task(self, i, false);
            return;
        }
        let c = &self.citizens[i];
        if direction == [0; 3] || !c.path.is_empty() { return; }
        let start = c.cell_pos();
        let [x, y, z] = direction.map(i32::from);
        //正交邻格也要参与净空检查，否则导航器会把所有对角方向判成不可走。
        let accepts = |to: glam::IVec3| {
            let offset = to - start;
            offset.x == x && offset.z == z && (y == 0 || offset.y == y)
        };
        if let Some(path) = crate::pathfinder::nearby_path(&self.terrain, start, |from, _| from == start, accepts) {
            self.citizens[i].path = path.into();
        }
    }
}

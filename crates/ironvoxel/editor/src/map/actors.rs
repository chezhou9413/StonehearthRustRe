use super::{Level, Project, routes::Ground};
use glam::IVec3;
use ironvoxel::{
    ecs::{EntityId, Phase, Schedule, Step},
    navigation::Navigation,
    stream::RegionKey,
};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

//里程和朝向属于角色，迁移地图后依然保留。
#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Traveler {
    pub name: String,
    pub fields: ironvoxel_io::sdk::Fields,
    pub lamp: f32,
    pub tint: [f32; 3],
    pub steps: u64,
    pub heading: f32,
}

//存档保留目标和步内进度，读档后按实际加载的地形重新规划。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Motion {
    pub target: IVec3,
    pub progress: f32,
    #[serde(skip)]
    pub path: VecDeque<IVec3>,
}

ironvoxel::component_set! {
    pub struct Parts { travelers: Traveler, motions: Motion }
}

//在同一张地图中先解决路径，再按编号提交位移。
pub(super) fn schedule() -> Schedule<Level> {
    let mut systems = Schedule::default();
    systems.add(Phase::Prepare, plan);
    systems.add(Phase::Simulate, walk);
    systems.add(Phase::Finish, super::objects::simulate);
    systems
}

//每步限制新搜索数，等待分区时不预支行走进度。
fn plan(level: &mut Level, _: Step) {
    level.route_tick += 1;
    let ground = Ground(level.stream.loaded());
    let requested = level.stream.requested_regions();
    let depth = level.is_depth();
    let actors = &level.actors;
    let batch = level.planning.plan(level.route_tick, &mut level.routes, |id, routes| {
        let start = actors.positions()[&id];
        let goal = actors.column::<Motion>()[&id].target;
        if !RegionKey::at(start).around(1, 1).iter().all(|k| requested.contains(k) && ground.0.contains(*k)) {
            return None;
        }
        Some(routes.plan(&ground, start, goal, depth).unwrap_or_default())
    });
    for (id, result) in batch {
        let Some(path) = result else {
            level.planning.schedule(id, level.route_tick + 1);
            continue;
        };
        if !path.is_empty() {
            level.actors.get_mut::<Motion>(id).unwrap().path = path.into();
        } else {
            level.actors.detach::<Motion>(id);
            level.notice = format!("实体 {id} 找不到可通行路线");
            level.dirty = true;
        }
    }
}

//每一步都检查占位，不越过尚未接入的区域。
fn walk(level: &mut Level, step: Step) {
    if level.actors.column::<Motion>().is_empty() {
        return;
    }
    let mut occupied = None;
    let ids = level.actors.column::<Motion>().keys().copied().collect::<Vec<_>>();
    for id in ids {
        let mut pos = level.actors.position(id).unwrap();
        let motion = level.actors.get_mut::<Motion>(id).unwrap();
        if motion.path.is_empty() {
            continue;
        }
        motion.progress += step.seconds * 5.0;
        level.dirty = true;
        if motion.progress < 1.0 { continue; }
        let occupied = occupied.get_or_insert_with(|| {
            level.actors.positions().values().copied().collect::<ironvoxel::coords::FastSet<_>>()
        });
        loop {
            let motion = level.actors.get_mut::<Motion>(id).unwrap();
            let Some(&to) = motion.path.front() else { break };
            if motion.progress < 1.0 {
                break;
            }
            if !level.stream.requested(RegionKey::at(to)) || !level.stream.loaded().contains(RegionKey::at(to)) {
                motion.path.clear();
                level.planning.schedule(id, level.route_tick + 1);
                break;
            }
            motion.progress -= 1.0;
            motion.path.pop_front();
            let arrived = to == motion.target;
            let segment_end = motion.path.is_empty();
            if !occupied.insert(to) {
                level.actors.detach::<Motion>(id);
                level.notice = format!("实体 {id} 前方有其他实体，已停止");
                break;
            }
            let traveler = level.actors.get_mut::<Traveler>(id).unwrap();
            traveler.steps += 1;
            traveler.heading = ((to.x - pos.x) as f32).atan2((to.z - pos.z) as f32);
            occupied.remove(&pos);
            level.actors.relocate(id, to);
            pos = to;
            if arrived {
                let traveler = level.actors.get_mut::<Traveler>(id).unwrap();
                level.registry.emit(&mut traveler.fields, "arrive", traveler.steps as i64);
                level.actors.detach::<Motion>(id);
                break;
            }
            if segment_end {
                level.planning.schedule(id, level.route_tick + 1);
                break;
            }
        }
    }
}

impl Level {
    //占位按落脚格判定。
    pub fn at(&self, cell: IVec3) -> Option<EntityId> {
        self.actors.positions().iter().find_map(|(&id, &p)| (p == cell).then_some(id))
    }

    //地形变化后重新验证路线，不允许挖掉实体脚下地块或向身体内放置体素。
    pub(super) fn editable(&mut self, cell: IVec3, value: u8) -> bool {
        if self
            .actors
            .positions()
            .values()
            .any(|&at| if value == 0 { cell == at - IVec3::Y } else { cell == at || cell == at + IVec3::Y })
        {
            self.notice = "该位置有实体占用".into();
            return false;
        }
        true
    }

    //临时路径没有存档成本，地图编辑后下一步重新计算。
    pub(super) fn invalidate_paths(&mut self) {
        let ids = self.actors.column::<Motion>().keys().copied().collect::<Vec<_>>();
        for id in ids {
            self.actors.get_mut::<Motion>(id).unwrap().path.clear();
            self.planning.wake(id, self.route_tick);
        }
    }

    //跨图转移和放置共用落脚条件。
    fn available(&self, pos: IVec3) -> bool {
        self.stream.requested(RegionKey::at(pos))
            && self.at(pos).is_none()
            && Ground(self.stream.loaded()).walk_costs(pos).is_some()
    }
}

impl Project {
    //只返回当前地图可见的选中编号。
    pub fn local_selection(&self) -> Option<EntityId> {
        self.selected.filter(|(map, _)| *map == self.active).map(|(_, id)| id)
    }

    //鼠标指向已有角色时切换选择，空地上才创建。
    pub fn place(&mut self, pos: IVec3) -> Result<(), String> {
        let level = self.maps.get_mut(self.active).unwrap();
        let id = if let Some(id) = level.at(pos) {
            id
        } else {
            if !level.available(pos) {
                return Err("请选择有两格净空的已加载地面".into());
            }
            let id = level.actors.spawn(&mut self.ids, pos);
            let body = Traveler {
                name: format!("勘探员 {id}"), fields: level.registry.spawn(), tint: [1.0; 3], ..Default::default()
            };
            level.actors.attach(id, body).unwrap();
            level.dirty = true;
            id
        };
        self.selected = Some((self.active, id));
        Ok(())
    }

    //改派目标时丢弃原路线。点脚下可停止当前移动。
    pub fn go(&mut self, pos: IVec3) -> Result<(), String> {
        let id = self.local_selection().ok_or("请先在当前地图用 E 选择实体")?;
        let level = self.level_mut();
        if level.actors.position(id) == Some(pos) {
            level.actors.detach::<Motion>(id);
            level.planning.cancel(id);
        } else {
            if !level.available(pos) {
                return Err("目的地不可站立或已被占用".into());
            }
            level.actors.attach(id, Motion { target: pos, progress: 0.0, path: VecDeque::new() }).unwrap();
            level.planning.wake(id, level.route_tick);
        }
        level.dirty = true;
        Ok(())
    }

    //跨图失败不取消旧路线。成功后只清空绑定原地图的移动指令。
    pub fn transfer(&mut self, pos: IVec3) -> Result<(), String> {
        let (from, id) = self.selected.ok_or("请先用 E 选择实体，再用 Tab 切换地图")?;
        if from == self.active { return Err("请先用 Tab 切换到目的地图".into()); }
        self.systems.flush(&mut self.maps, from);
        self.systems.flush(&mut self.maps, self.active);
        let (a, b) = self.maps.pair_mut(from, self.active).ok_or("请先用 Tab 切换到目的地图")?;
        let valid = b.available(pos);
        a.actors
            .transfer(&mut b.actors, &[(id, pos)], |_, _| valid)
            .map_err(|id| format!("实体 {id} 无法迁移，请检查目标位置"))?;
        b.actors.detach::<Motion>(id);
        a.planning.cancel(id);
        let traveler = b.actors.get_mut::<Traveler>(id).unwrap();
        b.registry.emit(&mut traveler.fields, "transfer", self.active.0 as i64);
        a.dirty = true;
        b.dirty = true;
        self.selected = Some((self.active, id));
        Ok(())
    }

    //防止误删另一张地图上暂存的选中对象。
    pub fn remove(&mut self) -> Result<(), String> {
        let id = self.local_selection().ok_or("请先在当前地图选择要移除的实体")?;
        let level = self.level_mut();
        level.actors.despawn(id);
        level.planning.cancel(id);
        level.dirty = true;
        self.selected = None;
        Ok(())
    }
}

use crate::ecs::EntityId;
use serde::{Deserialize, Serialize};
use std::{collections::{BTreeMap, BTreeSet, VecDeque}, num::NonZeroUsize};

//经历由游戏定义类型，独立记录自身情绪和对当事人的信任变化。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Memory {
    pub kind: u32,
    pub other: Option<EntityId>,
    pub tick: u64,
    pub mood: i16,
    pub trust: i16,
    pub duration: u64,
}

impl Memory {
    //持续时间为零的经历保留期间不衰减，其余按世界步数线性淡化，无需逐帧改写。
    fn impact(&self, tick: u64, value: i16) -> i64 {
        let Some(age) = tick.checked_sub(self.tick) else { return 0 };
        if self.duration == 0 { return i64::from(value); }
        let remaining = self.duration.saturating_sub(age);
        (i128::from(value) * i128::from(remaining) / i128::from(self.duration)) as i64
    }
}

//只保存发生过的互动，空间上限由每个角色的记忆容量决定。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Memories {
    capacity: NonZeroUsize,
    history: VecDeque<Memory>,
}

impl Memories {
    //没有经历的角色不预分配记忆数组。
    pub fn new(capacity: NonZeroUsize) -> Self {
        Self { capacity, history: VecDeque::new() }
    }

    //空间用尽时先遗忘已失效的经历，再淘汰最早写入的一条。
    pub fn remember(&mut self, event: Memory) {
        if self.history.len() == self.capacity.get() {
            self.history.retain(|m| m.duration == 0 || event.tick.saturating_sub(m.tick) < m.duration);
            if self.history.len() == self.capacity.get() { self.history.pop_front(); }
        }
        self.history.push_back(event);
    }

    //人物面板可以查看事件来源和原始强度。
    pub fn history(&self) -> impl DoubleEndedIterator<Item = &Memory> { self.history.iter() }

    //按需计算情绪总影响，基础性格和需求分数由宿主叠加。
    pub fn mood(&self, tick: u64) -> i64 {
        self.history.iter().map(|m| m.impact(tick, m.mood)).sum()
    }

    //关系有方向，甲对乙的信任不会自动改变乙对甲的看法。
    pub fn trust(&self, other: EntityId, tick: u64) -> i64 {
        self.history.iter().filter(|m| m.other == Some(other)).map(|m| m.impact(tick, m.trust)).sum()
    }
}

//按岗位收集愿意加入的候选人，分数高者优先。岗位冲突时尝试为已选者寻找替补。
pub fn form_team(mut roles: Vec<Vec<(EntityId, i64)>>) -> Option<Vec<EntityId>> {
    //增广路径只在找到完整替换链后才写回，避免一人占据多个岗位。
    fn assign(role: usize, roles: &[Vec<(EntityId, i64)>], taken: &mut BTreeMap<EntityId, usize>,
        seen: &mut BTreeSet<EntityId>) -> bool {
        for &(id, _) in &roles[role] {
            if !seen.insert(id) { continue; }
            if let Some(&previous) = taken.get(&id)
                && !assign(previous, roles, taken, seen) { continue; }
            taken.insert(id, role);
            return true;
        }
        false
    }
    for candidates in &mut roles {
        candidates.sort_unstable_by_key(|&(id, score)| (std::cmp::Reverse(score), id));
    }
    let mut taken = BTreeMap::new();
    let mut team = vec![0; roles.len()];
    for role in 0..roles.len() {
        if !assign(role, &roles, &mut taken, &mut BTreeSet::new()) { return None; }
    }
    for (id, role) in taken { team[role] = id; }
    Some(team)
}

mod decisions;
mod social;
pub use decisions::Decisions;
pub use social::{Memories, Memory, form_team};

//响应式行为树每次从根重新检查条件，长任务的进度由执行动作的组件保存。
pub enum Behavior<'a, A> {
    Leaf(A),
    Sequence(&'a [Self]),
    Select(&'a [Self]),
}

//运行中的动作会阻断本次遍历，下一步能被更重要的条件打断。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Failed,
    Running,
    Done,
}

impl<A: Copy> Behavior<'_, A> {
    //树可以静态共享，遍历不分配堆内存。
    pub fn tick(&self, act: &mut impl FnMut(A) -> Status) -> Status {
        match self {
            Self::Leaf(action) => act(*action),
            Self::Sequence(nodes) => nodes.iter().map(|node| node.tick(act))
                .find(|s| *s != Status::Done).unwrap_or(Status::Done),
            Self::Select(nodes) => nodes.iter().map(|node| node.tick(act))
                .find(|s| *s != Status::Failed).unwrap_or(Status::Failed),
        }
    }
}

//任务按优先级、距离和登记顺序决胜。只对可能胜出的候选执行寻路。
pub struct Task<T> {
    pub payload: T,
    pub priority: f32,
    distance: f32,
    order: usize,
}

impl<T> Task<T> {
    //不可达的候选不替换原任务。
    pub fn offer(best: &mut Option<Self>, priority: f32, distance: f32, order: usize,
        prepare: impl FnOnce() -> Option<T>) {
        if !priority.is_finite() || !distance.is_finite()
            || best.as_ref().is_some_and(|t| (-priority, distance, order) >= (-t.priority, t.distance, t.order)) {
            return;
        }
        if let Some(payload) = prepare() {
            *best = Some(Self { payload, priority, distance, order });
        }
    }
}

//预约直接保存在目标组件内，重复提交相同持有者不会重复扣除资源。
pub fn claim<T: Copy + Eq>(slot: &mut Option<T>, owner: T) -> bool {
    *slot.get_or_insert(owner) == owner
}

//取消过期任务时不释放后来者的预约。
pub fn release<T: Eq>(slot: &mut Option<T>, owner: T) -> bool {
    slot.take_if(|current| *current == owner).is_some()
}

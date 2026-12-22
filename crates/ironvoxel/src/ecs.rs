mod column;
mod dense;
mod schedule;

pub use column::Column;
pub use dense::Dense;
use glam::IVec3;
pub use schedule::{Phase, Schedule, Step};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub type EntityId = u64;

//各地图共用一个只增不减的序号，实体离开驻留区后不会复用其编号。
#[derive(Default, Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Ids(u64);

impl Ids {
    //存档时连同全部已卸载区域保留高水位。
    pub fn last(&self) -> EntityId {
        self.0
    }

    //耗尽编号时拒绝生成，不覆盖已有实体。
    fn allocate(&mut self) -> EntityId {
        self.0 = self.0.checked_add(1).expect("实体编号已用尽");
        self.0
    }
}

//组件布局由游戏在编译时声明，迁移与销毁遍历同一组列。
pub trait Columns: Default {
    fn take(&mut self, id: EntityId, destination: Option<&mut Self>);
    fn valid(&self, positions: &Column<IVec3>) -> bool;
}

//同一布局中每种类型只有一列，组件访问不需要字符串或运行时类型转换。
pub trait Access<T> {
    fn read(&self) -> &Column<T>;
    fn write(&mut self) -> &mut Column<T>;
}

//声明带序列化字段名的列，自动实现成组移动、移除与所有权检查。
#[macro_export]
macro_rules! component_set {
    ($visibility:vis struct $name:ident { $($field:ident : $kind:ty),+ $(,)? }) => {
        #[derive(Default, Clone, Debug, serde::Serialize, serde::Deserialize)]
        $visibility struct $name { $($field: $crate::ecs::Column<$kind>),+ }
        impl $crate::ecs::Columns for $name {
            fn take(&mut self, id: u64, mut destination: Option<&mut Self>) {
                $(if let Some(value) = self.$field.remove(&id)
                    && let Some(target) = destination.as_deref_mut() {
                    target.$field.insert(id, value);
                })+
            }
            fn valid(&self, positions: &$crate::ecs::Column<$crate::ecs::Cell>) -> bool {
                $(self.$field.keys().all(|k| positions.contains_key(k)))&&+
            }
        }
        $(impl $crate::ecs::Access<$kind> for $name {
            fn read(&self) -> &$crate::ecs::Column<$kind> { &self.$field }
            fn write(&mut self) -> &mut $crate::ecs::Column<$kind> { &mut self.$field }
        })+
    }
}

pub type Cell = IVec3;

//位置列决定实体是否存活，其余列均按需附加。
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Entities<C> {
    positions: Column<IVec3>,
    columns: C,
}

impl<C: Columns> Entities<C> {
    //从全局编号池分配身份并落到一格。
    pub fn spawn(&mut self, ids: &mut Ids, at: IVec3) -> EntityId {
        let id = ids.allocate();
        assert!(self.positions.insert(id, at).is_none(), "实体编号池与地图不一致");
        id
    }

    //列出所有当前驻留的实体。
    pub fn positions(&self) -> &Column<IVec3> {
        &self.positions
    }

    //位置不存在时上层可以取消悬空引用。
    pub fn position(&self, id: EntityId) -> Option<IVec3> {
        self.positions.get(&id).copied()
    }

    //移动现有实体，不为已销毁的编号创建位置。
    pub fn relocate(&mut self, id: EntityId, at: IVec3) -> bool {
        let Some(pos) = self.positions.get_mut(&id) else { return false };
        *pos = at;
        true
    }

    //拒绝为不存在的实体添加组件。
    pub fn attach<T>(&mut self, id: EntityId, value: T) -> Result<Option<T>, T>
    where
        C: Access<T>,
    {
        if !self.positions.contains_key(&id) {
            return Err(value);
        }
        Ok(self.columns.write().insert(id, value))
    }

    //分离组件并交还所有权。
    pub fn detach<T>(&mut self, id: EntityId) -> Option<T>
    where
        C: Access<T>,
    {
        self.columns.write().remove(&id)
    }

    //单列按编号查询，适合只处理拥有某组件的实体。
    pub fn column<T>(&self) -> &Column<T>
    where
        C: Access<T>,
    {
        self.columns.read()
    }

    //按实体编号交叉查询两个组件。
    pub fn query<A, B>(&self) -> impl Iterator<Item = (EntityId, &A, &B)>
    where
        C: Access<A> + Access<B>,
        A: 'static,
        B: 'static,
    {
        let other = self.column::<B>();
        self.column::<A>().iter().filter_map(move |(&id, a)| Some((id, a, other.get(&id)?)))
    }

    //原地更新组件，不允许通过写接口附加孤立组件。
    pub fn get_mut<T>(&mut self, id: EntityId) -> Option<&mut T>
    where
        C: Access<T>,
    {
        self.columns.write().get_mut(&id)
    }

    //销毁同时清除所有组件。
    pub fn despawn(&mut self, id: EntityId) -> bool {
        if self.positions.remove(&id).is_none() {
            return false;
        }
        self.columns.take(id, None);
        true
    }

    //先检查整组来源、目标、重复编号和落点，任何一项失败时两张图保持不变。
    pub fn transfer(
        &mut self,
        to: &mut Self,
        moves: &[(EntityId, IVec3)],
        mut accepts: impl FnMut(EntityId, IVec3) -> bool,
    ) -> Result<(), EntityId> {
        let mut seen = BTreeSet::new();
        for &(id, at) in moves {
            if !self.positions.contains_key(&id)
                || to.positions.contains_key(&id)
                || !seen.insert(id)
                || !accepts(id, at)
            {
                return Err(id);
            }
        }
        for &(id, at) in moves {
            self.positions.remove(&id);
            to.positions.insert(id, at);
            self.columns.take(id, Some(&mut to.columns));
        }
        Ok(())
    }

    //恢复或合并分区前检查编号范围、重复实体与孤立组件。
    pub fn validate(&self, ids: &Ids, seen: &mut BTreeSet<EntityId>) -> Result<(), String> {
        if !self.columns.valid(&self.positions) {
            return Err("存档包含无主组件".into());
        }
        for &id in self.positions.keys() {
            if id == 0 || id > ids.last() || !seen.insert(id) {
                return Err(format!("无效或重复的实体编号 {id}"));
            }
        }
        Ok(())
    }
}

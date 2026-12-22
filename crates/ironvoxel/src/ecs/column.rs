use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    ops::{Deref, DerefMut},
};

//按稳定编号顺序迭代的稀疏组件列，存档只包含实际附加的组件。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Column<T, K: Ord = u64>(BTreeMap<K, T>);

impl<T, K: Ord> Default for Column<T, K> {
    //空列不要求组件本身有默认值。
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<T, K: Ord> Deref for Column<T, K> {
    type Target = BTreeMap<K, T>;

    //查询和区间遍历直接使用有序索引。
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<T, K: Ord> DerefMut for Column<T, K> {
    //宿主可以原地编辑已有组件。
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl<T, K: Ord> Column<T, K> {
    //接收方按相同顺序重放写入与删除。
    pub fn apply(&mut self, edits: impl IntoIterator<Item = (K, Option<T>)>) {
        for (id, value) in edits {
            if let Some(value) = value {
                self.insert(id, value);
            } else {
                self.remove(&id);
            }
        }
    }
}

impl<T: Clone + PartialEq, K: Ord + Copy> Column<T, K> {
    //推进联机基线，只复制本次变化的记录，空值表示移除。
    pub fn changes(&mut self, current: &Self) -> Vec<(K, Option<T>)> {
        let mut edits = Vec::new();
        self.retain(|id, _| {
            if current.contains_key(id) {
                return true;
            }
            edits.push((*id, None));
            false
        });
        for (&id, value) in current.iter() {
            if self.get(&id) != Some(value) {
                self.insert(id, value.clone());
                edits.push((id, Some(value.clone())));
            }
        }
        edits
    }
}

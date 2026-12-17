use std::collections::{HashMap, HashSet};
use super::{Hook, Phase, Point, Result, invalid};

//明确的先后关系优先。无约束时前置从高到低，后置从低到高，同优先级保留玩家加载顺序。
pub(super) fn sort(groups: &mut [Vec<Hook>]) -> Result<()> {
    let mut owners = HashMap::new();
    for hook in groups.iter().flatten() {
        let d = &hook.def;
        if owners.insert(d.id.as_str(), (d.target, d.phase)).is_some() {
            return Err(invalid(format!("重复的原生 Def 标识 {}", d.id)));
        }
        if matches!(d.target, Point::Experience | Point::CareerThreshold | Point::Damage | Point::CraftTime | Point::MiningYield
            | Point::CraftYield | Point::Promotion | Point::AttackDamage) == (d.phase == Phase::Event) {
            return Err(invalid(format!("{} 的目标 {:?} 与阶段 {:?} 不匹配", d.id, d.target, d.phase)));
        }
    }
    for h in groups.iter().flatten() {
        let d = &h.def;
        for other in d.before.iter().chain(&d.after) {
            if let Some(pair) = owners.get(other.as_str()) {
                if *pair != (d.target, d.phase) { return Err(invalid(format!("{} 与 {other} 不在同一目标与阶段", d.id))); }
            } else if !other.contains(':') {
                return Err(invalid(format!("{} 的排序引用 {other} 缺少命名空间", d.id)));
            }
        }
    }
    drop(owners);
    for group in groups {
        let ids: Vec<_> = group.iter().map(|h| {
            let d = &h.def;
            PatchOrder { id: &d.id, before: &d.before, after: &d.after, priority: d.priority, post: d.phase == Phase::Postfix }
        }).collect();
        let order = patch_order(&ids)?;
        let mut left: Vec<_> = group.drain(..).map(Some).collect();
        for i in order { group.push(left[i].take().unwrap()); }
    }
    Ok(())
}

//原生和源码补丁共用同一约束算法。输入顺序即模组加载顺序和包内声明顺序。
pub struct PatchOrder<'a> {
    pub id: &'a str,
    pub before: &'a [String],
    pub after: &'a [String],
    pub priority: i32,
    pub post: bool,
}

//不存在的可选补丁不会影响独立安装，多个零入度节点始终使用稳定顺序。
pub fn patch_order(rows: &[PatchOrder<'_>]) -> Result<Vec<usize>> {
    let index: HashMap<_,_> = rows.iter().enumerate().map(|(i,d)| (d.id,i)).collect();
    let mut edges = vec![HashSet::new(); rows.len()];
    let mut pending = vec![0usize; rows.len()];
    let mut link = |from:usize, to:usize| {
        if edges[from].insert(to) { pending[to] += 1; }
    };
    for (i,d) in rows.iter().enumerate() {
        for name in d.before { if let Some(&j) = index.get(name.as_str()) { link(i,j); } }
        for name in d.after { if let Some(&j) = index.get(name.as_str()) { link(j,i); } }
    }
    let key = |i:usize| {
        let d = &rows[i];
        let p = i64::from(d.priority);
        (d.post, if d.post { p } else { -p }, i)
    };
    let mut ready = std::collections::BTreeSet::new();
    for (i,n) in pending.iter().enumerate() { if *n == 0 { ready.insert(key(i)); } }
    let mut order = Vec::with_capacity(rows.len());
    while let Some((_,_,i)) = ready.pop_first() {
        order.push(i);
        for &j in &edges[i] {
            pending[j] -= 1;
            if pending[j] == 0 { ready.insert(key(j)); }
        }
    }
    if order.len() != rows.len() {
        let names = rows.iter().enumerate().filter(|(i,_)| pending[*i] != 0)
            .map(|(_,d)| d.id).collect::<Vec<_>>().join("、");
        return Err(invalid(format!("补丁存在循环，无法排列 {names}")));
    }
    Ok(order)
}

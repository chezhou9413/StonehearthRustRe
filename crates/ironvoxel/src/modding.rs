use std::collections::{HashMap, HashSet};

//原生和源码补丁共用同一约束算法。输入顺序即模组加载顺序和包内声明顺序。
pub struct PatchOrder<'a> {
    pub id: &'a str,
    pub before: &'a [String],
    pub after: &'a [String],
    pub priority: i32,
    pub post: bool,
}

//不存在的可选补丁不会影响独立安装，多个零入度节点始终使用稳定顺序。
pub fn patch_order<'a>(rows: &[PatchOrder<'a>]) -> Result<Vec<usize>, Vec<&'a str>> {
    let index: HashMap<_, _> = rows.iter().enumerate().map(|(i, d)| (d.id, i)).collect();
    let mut edges = vec![HashSet::new(); rows.len()];
    let mut pending = vec![0usize; rows.len()];
    let mut link = |from: usize, to: usize| {
        if edges[from].insert(to) {
            pending[to] += 1;
        }
    };
    for (i, d) in rows.iter().enumerate() {
        for name in d.before {
            if let Some(&j) = index.get(name.as_str()) {
                link(i, j);
            }
        }
        for name in d.after {
            if let Some(&j) = index.get(name.as_str()) {
                link(j, i);
            }
        }
    }
    let key = |i: usize| {
        let d = &rows[i];
        let p = i64::from(d.priority);
        (d.post, if d.post { p } else { -p }, i)
    };
    let mut ready = std::collections::BTreeSet::new();
    for (i, n) in pending.iter().enumerate() {
        if *n == 0 {
            ready.insert(key(i));
        }
    }
    let mut order = Vec::with_capacity(rows.len());
    while let Some((_, _, i)) = ready.pop_first() {
        order.push(i);
        for &j in &edges[i] {
            pending[j] -= 1;
            if pending[j] == 0 {
                ready.insert(key(j));
            }
        }
    }
    if order.len() != rows.len() {
        let names = rows.iter().enumerate().filter(|(i, _)| pending[*i] != 0).map(|(_, d)| d.id).collect();
        return Err(names);
    }
    Ok(order)
}

use std::collections::HashMap;

use crate::ResourceId;

//记录一类需求的缺口。只有能调给别行的原料才需要记住去向。
#[derive(Clone, Default)]
struct Row {
    missing: u32,
    shared: Vec<(ResourceId, u32)>,
}

impl Row {
    //同种原料按件数合并，长订单不逐件展开。
    fn record(&mut self, id: ResourceId, units: u32) {
        if let Some((_, n)) = self.shared.iter_mut().find(|(kind, _)| *kind == id) {
            *n += units;
        } else {
            self.shared.push((id, units));
        }
    }
}

//工坊和工地共用整件库存，预计收获只能填补其中一处缺口。
#[derive(Default)]
pub(super) struct Materials {
    eligible: HashMap<ResourceId, Vec<usize>>,
    rows: Vec<Row>,
}

impl Materials {
    //一行表示一种配方材料或建材，候选由已加载的资源定义给出。
    pub(super) fn add(&mut self, kinds: impl IntoIterator<Item = ResourceId>, missing: u32) {
        if missing == 0 { return; }
        let index = self.rows.len();
        for kind in kinds {
            self.eligible.entry(kind).or_default().push(index);
        }
        self.rows.push(Row { missing, ..Row::default() });
    }

    //先使用用途少的货物，同等条件按资源编号稳定分配。留下的整篮仍能用于供餐。
    pub(super) fn allocate(&mut self, stock: &mut [u32]) {
        let mut kinds: Vec<_> = self.eligible.iter()
            .filter(|(id, _)| stock[id.0 as usize] > 0)
            .map(|(&id, rows)| (rows.len(), id)).collect();
        kinds.sort_unstable();
        for (_, id) in kinds {
            let free = &mut stock[id.0 as usize];
            *free -= self.consume(id, *free);
        }
    }

    //估算多采这种物品能补多少缺口。没有交叉用料时直接相加。
    pub(super) fn need(&self, id: ResourceId) -> u32 {
        let Some(indices) = self.eligible.get(&id) else { return 0 };
        let mut direct = 0u32;
        let mut shared = false;
        for &i in indices {
            direct = direct.saturating_add(self.rows[i].missing);
            shared |= !self.rows[i].shared.is_empty();
        }
        if !shared || indices.len() == self.rows.len() || !self.rows.iter().any(|row| row.missing > 0) {
            return direct;
        }
        Self::apply(&self.eligible, &mut self.rows.clone(), id, u32::MAX)
    }

    //实际安排采收后更新本轮缺口，不动仓库实物。
    pub(super) fn consume(&mut self, id: ResourceId, units: u32) -> u32 {
        Self::apply(&self.eligible, &mut self.rows, id, units)
    }

    //先直接填空，再用新货替换能调给其他需求的原料。
    fn apply(eligible: &HashMap<ResourceId, Vec<usize>>, rows: &mut [Row], id: ResourceId, units: u32) -> u32 {
        let Some(indices) = eligible.get(&id) else { return 0 };
        let mut left = units;
        for &i in indices {
            let take = rows[i].missing.min(left);
            if take == 0 { continue; }
            rows[i].missing -= take;
            if indices.len() > 1 { rows[i].record(id, take); }
            left -= take;
            if left == 0 { return units; }
        }
        if indices.len() < rows.len() && indices.iter().any(|&i| !rows[i].shared.is_empty()) {
            while left > 0 && rows.iter().any(|row| row.missing > 0) {
                let n = Self::shift(eligible, rows, id, left);
                if n == 0 { break; }
                left -= n;
            }
        }
        units - left
    }

    //从能接收新货的行出发，按最短调配路径整批腾出原料，只有末行减少缺口。
    fn shift(eligible: &HashMap<ResourceId, Vec<usize>>, rows: &mut [Row], id: ResourceId, limit: u32) -> u32 {
        let mut parent = vec![None; rows.len()];
        let mut queue = Vec::new();
        for &i in &eligible[&id] {
            parent[i] = Some((i, 0));
            queue.push((i, limit));
        }
        let mut cursor = 0;
        while cursor < queue.len() {
            let (i, capacity) = queue[cursor];
            cursor += 1;
            for (slot, &(held, n)) in rows[i].shared.iter().enumerate() {
                if n == 0 { continue; }
                for &next in &eligible[&held] {
                    if parent[next].is_some() { continue; }
                    parent[next] = Some((i, slot));
                    let amount = capacity.min(n);
                    if rows[next].missing == 0 {
                        queue.push((next, amount));
                        continue;
                    }
                    let amount = amount.min(rows[next].missing);
                    rows[next].missing -= amount;
                    let mut to = next;
                    while let Some((from, slot)) = parent[to] {
                        if from == to { break; }
                        let (kind, count) = &mut rows[from].shared[slot];
                        *count -= amount;
                        let kind = *kind;
                        rows[to].record(kind, amount);
                        to = from;
                    }
                    if eligible[&id].len() > 1 { rows[to].record(id, amount); }
                    return amount;
                }
            }
        }
        0
    }
}

use super::{GameWorld, PlacedFurniture, ResourceId, Storage, rule};

//同步端不需要缓存连线，直接按上次分配到的网络编号查询本城库存。
impl GameWorld {
    //只统计完整、未过期、未被搬运或工单占用的实物。
    pub fn network_units(&self, machine: &PlacedFurniture, kind: ResourceId, shared: bool) -> u64 {
        let Some(d) = &machine.mechanical else { return 0 };
        if d.network == 0 { return 0; }
        self.ready_box_units(machine.owner).filter(|lot| {
            if lot.kind != kind { return false; }
            let f = &self.furniture[lot.furniture];
            if !f.mechanical.as_ref().is_some_and(|m| m.network == d.network) { return false; }
            let role = rule(self, lot.furniture).storage;
            if shared { f.id != machine.id && role == Some(Storage::Shared) }
            else { matches!(role, Some(Storage::Input | Storage::Shared)) }
        }).map(|lot| u64::from(lot.units)).sum()
    }

    //出料箱保留在途货位，按查询物品检验接收筛选。
    pub fn network_room(&self, machine: &PlacedFurniture, kind: ResourceId) -> usize {
        let Some(d) = &machine.mechanical else { return 0 };
        if d.network == 0 { return 0; }
        self.furniture.iter().enumerate().filter_map(|(i, f)| {
            if !f.built || f.should_restock || f.owner != machine.owner || f.mechanical.as_ref()?.network != d.network
                || !matches!(rule(self, i).storage, Some(Storage::Output | Storage::Shared))
                || self.dismantling_fixture(f) || self.fixture_relocating(f.id) { return None; }
            let st = f.storage.as_ref()?;
            st.accepts(kind, &self.resources).then(|| st.free_slots())
        }).sum()
    }

    //共享箱按原物品实例调拨。若刚移动或拆除设备，等待下次分网，不能经旧连线越过断点。
    fn pull_destination(&self, owner: u8, id: u32, kind: ResourceId, count: u16) -> Option<usize> {
        let grid = self.mechanical.grids.get(&owner)?;
        let net = grid.circuits.iter().find(|net| net.sources.iter().any(|&i|
            self.furniture.get(i).is_some_and(|f| f.id == id)))?;
        for &i in &net.members {
            let f = self.furniture.get(i)?;
            let old = grid.nodes.binary_search_by_key(&i, |n| n.index).ok()?;
            let node = grid.nodes[old];
            if !f.built || f.owner != owner || f.id != node.id || f.cell != node.cell || f.yaw != node.yaw
                || f.mechanical.as_ref()?.network != net.id || f.should_restock
                || self.dismantling_fixture(f) || self.fixture_relocating(f.id) { return None; }
        }
        let i = *net.sources.iter().find(|&&i| self.furniture[i].id == id)?;
        let st = self.furniture[i].storage.as_ref()?;
        (count != 0 && st.free_slots() >= usize::from(count) && st.accepts(kind, &self.resources)).then_some(i)
    }

    //预览和提交共享可达网络、目标容量与原料检查。
    pub fn can_pull_storage(&self, owner: u8, id: u32, kind: ResourceId, count: u16) -> bool {
        self.pull_destination(owner, id, kind, count).is_some_and(|i|
            self.network_units(&self.furniture[i], kind, true) >= u64::from(count))
    }

    //先凑齐全部货位再实际移动，按下标倒序取件以保留单件品质、署名、组件和保鲜时间。
    pub fn pull_storage(&mut self, owner: u8, id: u32, kind: ResourceId, count: u16) -> bool {
        let Some(dst) = self.pull_destination(owner, id, kind, count) else { return false };
        let net = self.furniture[dst].mechanical.as_ref().unwrap().network;
        let mut left = u32::from(count);
        let mut taking = Vec::new();
        for lot in self.ready_box_units(owner) {
            let src = lot.furniture;
            if src == dst || lot.kind != kind || !self.furniture[src].mechanical.as_ref().is_some_and(|d| d.network == net)
                || rule(self, src).storage != Some(Storage::Shared) { continue; }
            let amount = left.min(lot.units);
            taking.push((src, lot.slot, amount));
            left -= amount;
            if left == 0 { break; }
        }
        if left != 0 { return false; }
        for (src, slot, amount) in taking.into_iter().rev() {
            for _ in 0..amount {
                let item = self.furniture[src].storage.as_mut().unwrap().take_unit_at(slot, &self.resources);
                self.furniture[dst].storage.as_mut().unwrap().items.push(item);
            }
            self.cabinet_opened(src);
        }
        self.workshop_stock_added(owner, kind);
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        true
    }
}

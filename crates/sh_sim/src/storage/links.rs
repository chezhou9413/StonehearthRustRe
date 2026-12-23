use std::collections::HashSet;

use super::ContainerStorage;
use crate::{GameWorld, building::PlacedFurniture};

impl GameWorld {
    //只允许本城普通公共箱柜加入链接，专用仓位保留自身的进出货规则。
    pub fn linkable_cabinet(&self, owner: u8, f: &PlacedFurniture) -> bool {
        f.built && f.owner == owner && !f.should_restock && !f.is_bed
            && f.storage.as_ref().is_some_and(|s| !s.is_input_bin && !s.is_output_box && !s.single_filter && s.fuel.is_none())
            && self.resources.find(&f.uri).is_some_and(|id| {
                let meta = &self.resources.get(id).meta;
                !meta.player_market_stall && meta.storage.as_ref().is_some_and(|s| s.public)
            }) && !self.dismantling_fixture(f)
    }

    //普通箱只访问自身。链接组按实际建成的箱柜统计，搬迁中的蓝图不重复计数。
    pub fn storage_members<'a>(&'a self, f: &'a PlacedFurniture, st: &'a ContainerStorage)
        -> impl Iterator<Item = (&'a PlacedFurniture, &'a ContainerStorage)> {
        std::iter::once((f, st)).chain(st.link_group.into_iter().flat_map(move |group| {
            self.furniture.iter().filter_map(move |other| {
                let storage = other.storage.as_ref()?;
                (other.built && other.owner == f.owner && other.id != f.id && storage.link_group == Some(group))
                    .then_some((other, storage))
            })
        }))
    }

    //只剩一个箱子时解除组号，保留该箱当前过滤条件。
    pub(crate) fn clear_lone_storage(&mut self, owner: u8, group: u32) {
        let mut members = self.furniture.iter_mut().filter(|f| f.owner == owner)
            .filter_map(|f| f.storage.as_mut()).filter(|st| st.link_group == Some(group));
        if let Some(last) = members.next() && members.next().is_none() { last.link_group = None; }
    }

    //房主先核对整份名单，再一次性改组。不能抢走其他组的箱子或改动其他玩家的仓库。
    pub(crate) fn link_storage(&mut self, owner: u8, anchor: u32, members: Vec<u32>) {
        let Some(index) = self.furniture.iter().position(|f| f.id == anchor && self.linkable_cabinet(owner, f)) else { return };
        let source = self.furniture[index].storage.as_ref().unwrap();
        let (old, mask, all) = (source.link_group, source.filter_mask, source.all_allowed);
        if members.is_empty() {
            let Some(group) = old else { return };
            self.furniture[index].storage.as_mut().unwrap().link_group = None;
            self.clear_lone_storage(owner, group);
        } else {
            if members.len() > self.furniture.len() || !members.contains(&anchor) { return; }
            let chosen: HashSet<_> = members.into_iter().collect();
            let valid = self.furniture.iter().filter(|f| chosen.contains(&f.id) && self.linkable_cabinet(owner, f)
                && f.storage.as_ref().unwrap().link_group.is_none_or(|g| Some(g) == old)).count();
            if valid != chosen.len() { return; }
            let group = (chosen.len() > 1).then(|| old.unwrap_or_else(|| self.alloc_entity_id()));
            for f in self.furniture.iter_mut().filter(|f| f.owner == owner) {
                let Some(st) = &mut f.storage else { continue };
                if chosen.contains(&f.id) { st.link_group = group; }
                else if old.is_some() && st.link_group == old { st.link_group = None; }
            }
            self.apply_storage_mask(owner, anchor, group, mask, all);
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //过滤器全部生效后再让在途工人重查目的地，避免改送到即将拒收的同组箱柜。
    fn apply_storage_mask(&mut self, owner: u8, anchor: u32, group: Option<u32>, mask: u64, all: bool) {
        let mut changed = Vec::new();
        for f in self.furniture.iter_mut().filter(|f| f.owner == owner) {
            let Some(st) = &mut f.storage else { continue };
            if f.id != anchor && (group.is_none() || st.link_group != group) { continue; }
            if (st.filter_mask, st.all_allowed) == (mask, all) { continue; }
            st.filter_mask = mask;
            st.all_allowed = all;
            changed.push(f.id);
        }
        for id in changed { crate::hauling::filter_changed(self, id); }
    }

    //燃料仓独立选择燃料，输入箱单选原料，普通箱的分类随链接同步。
    pub(crate) fn set_storage_filter(&mut self, owner: u8, id: u32, mask: u64, option: u16) {
        let Some(index) = self.furniture.iter().position(|f| f.id == id && f.owner == owner && f.built) else { return };
        let Some(st) = self.furniture[index].storage.as_mut() else { return };
        if st.fuel.is_some() {
            if option > 1 || (option == 1) != (mask == u64::MAX) { return; }
            self.set_fuel_filter(index, mask);
            return;
        } else if st.single_filter {
            let selected = option.checked_sub(1);
            if mask != 0 || selected.is_some_and(|i| self.resources.vanilla.as_ref()
                .is_none_or(|v| v.materials.input_box_filter(i).is_none())) { return; }
            st.input_filter = selected;
            crate::hauling::filter_changed(self, id);
        } else {
            let group = st.link_group;
            self.apply_storage_mask(owner, id, group, mask, option != 0);
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }
}

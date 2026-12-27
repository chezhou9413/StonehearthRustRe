use std::collections::HashSet;

use super::ContainerStorage;
use crate::{GameWorld, building::PlacedFurniture};

impl ContainerStorage {
    //存档、联机快照和玩家操作共用目录边界及单选限制。
    fn valid_categories(&self, world: &GameWorld, categories: Option<&[u16]>) -> bool {
        let Some(list) = world.resources.vanilla.as_ref().and_then(|v| v.materials.storage_lists.get(self.filter_list as usize))
            else { return false };
        let Some(ids) = categories else { return !self.single_filter };
        ids.len() <= list.indices.len() && (!self.single_filter || ids.len() <= 1)
            && ids.iter().all(|id| list.indices.contains(id)) && ids.windows(2).all(|pair| pair[0] < pair[1])
    }
}

impl PlacedFurniture {
    //容器的分类表由实体定义指定，不允许快照把专用箱换成普通箱。
    pub(crate) fn valid_storage(&self, world: &GameWorld) -> bool {
        let Some(st) = &self.storage else { return true };
        if st.fuel.is_some() { return true; }
        let Some(spec) = world.resources.find(&self.uri).and_then(|id| world.resources.get(id).meta.storage.as_ref())
            else { return false };
        st.filter_list == spec.filter_list && st.limit_all == spec.limit_all && st.single_filter == spec.single_filter
            && st.is_pet_bowl == spec.is_pet_bowl && st.is_output_box == spec.is_output_box && st.is_input_bin == spec.is_input_bin
            && st.valid_categories(world, st.categories.as_deref())
    }
}

impl GameWorld {
    //普通公共箱柜和成品工作架可以分别链接，补给架和燃料槽仍独立补货。
    pub fn linkable_cabinet(&self, owner: u8, f: &PlacedFurniture) -> bool {
        f.built && f.owner == owner && !f.should_restock && !f.is_bed
            && f.storage.as_ref().is_some_and(|s| (s.filter_list == 0 || s.is_output_box) && !s.is_input_bin && !s.single_filter && s.fuel.is_none())
            && self.resources.find(&f.uri).is_some_and(|id| {
                let meta = &self.resources.get(id).meta;
                !meta.player_market_stall && meta.storage.as_ref().is_some_and(|s| s.public && !s.fixed_filter)
            }) && !self.dismantling_fixture(f)
    }

    //地图、列表和房主都按相同的进出货规则、分类编号和分组校验。
    pub fn can_link_storage(&self, owner: u8, source: &ContainerStorage, f: &PlacedFurniture) -> bool {
        self.linkable_cabinet(owner, f) && f.storage.as_ref().is_some_and(|s|
            s.is_output_box == source.is_output_box && s.filter_list == source.filter_list
                && s.limit_all == source.limit_all && s.link_group.is_none_or(|g| Some(g) == source.link_group))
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
        let old = source.link_group;
        if members.is_empty() {
            let Some(group) = old else { return };
            self.furniture[index].storage.as_mut().unwrap().link_group = None;
            self.clear_lone_storage(owner, group);
        } else {
            if members.len() > self.furniture.len() || !members.contains(&anchor) { return; }
            let chosen: HashSet<_> = members.into_iter().collect();
            let valid = self.furniture.iter().filter(|f| chosen.contains(&f.id)
                && self.can_link_storage(owner, source, f)).count();
            if valid != chosen.len() { return; }
            let categories = source.categories.clone();
            let group = (chosen.len() > 1).then(|| old.unwrap_or_else(|| self.alloc_entity_id()));
            for f in self.furniture.iter_mut().filter(|f| f.owner == owner) {
                let Some(st) = &mut f.storage else { continue };
                if chosen.contains(&f.id) { st.link_group = group; }
                else if old.is_some() && st.link_group == old { st.link_group = None; }
            }
            self.apply_storage_categories(owner, anchor, group, &categories);
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //过滤器全部生效后再让在途工人重查目的地，避免改送到即将拒收的同组箱柜。
    fn apply_storage_categories(&mut self, owner: u8, anchor: u32, group: Option<u32>, categories: &Option<Vec<u16>>) {
        let mut changed = Vec::new();
        for f in self.furniture.iter_mut().filter(|f| f.owner == owner) {
            let Some(st) = &mut f.storage else { continue };
            if f.id != anchor && (group.is_none() || st.link_group != group) { continue; }
            if &st.categories == categories { continue; }
            st.categories.clone_from(categories);
            changed.push(f.id);
        }
        for id in changed { crate::hauling::filter_changed(self, id); }
    }

    //专用固定容器只展示库存和预设物资。
    pub fn fixed_storage_filter(&self, f: &PlacedFurniture) -> bool {
        self.resources.find(&f.uri).and_then(|id| self.resources.get(id).meta.storage.as_ref())
            .is_some_and(|s| s.fixed_filter)
    }

    //房主按当前箱柜的目录核对编号，单选箱允许清空，但不能全选。
    pub(crate) fn set_storage_categories(&mut self, owner: u8, id: u32, categories: Option<Vec<u16>>) {
        let Some(f) = self.furniture.iter().find(|f| f.id == id && f.owner == owner && f.built) else { return };
        let Some(st) = &f.storage else { return };
        if st.fuel.is_some() || self.fixed_storage_filter(f) || categories == st.categories
            || !st.valid_categories(self, categories.as_deref()) { return; }
        self.apply_storage_categories(owner, id, st.link_group, &categories);
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }
}

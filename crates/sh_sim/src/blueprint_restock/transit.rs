use std::collections::{BTreeMap, HashSet};
use crate::entity::HaulSource;
use crate::storage::ItemQuality;
use crate::{BuildWorkKind, CitizenTask, GameWorld, ResourceId};

//清点本城尚未入库的实物。已领到工地的物资由各工地自行抵扣。
pub(crate) struct Transit {
    pub units: Vec<u32>,
    pub fragments: Vec<u32>,
    pub items: BTreeMap<ResourceId, [u32; 4]>,
}

impl Transit {
    //余料只能抵扣剩下的格数，不能再当作整件配件。
    fn add(&mut self, world: &GameWorld, kind: ResourceId, grade: ItemQuality, voxels: u16, count: u32) {
        if voxels == 0 {
            self.items.entry(kind).or_default()[grade as usize - 1] += count;
        }
        for mat in world.resources.materials_for_item(kind) {
            if voxels > 0 {
                self.fragments[mat.slot()] += u32::from(voxels);
            } else {
                self.units[mat.slot()] += count;
            }
        }
    }

    //工地在清点途中物资时同时汇总品质和可抵扣的建材格数。
    pub fn collect(world: &GameWorld, owner: u8) -> Self {
        let slots = world.resources.building_materials().len();
        let mut moving = Self { units: vec![0; slots], fragments: vec![0; slots], items: BTreeMap::new() };
        Self::visit(world, owner, |kind, grade, voxels, count| moving.add(world, kind, grade, voxels, count));
        moving
    }

    //预约、拿到手上和装进背包三个阶段互斥。跨城雇工按实际雇主归账。
    pub(crate) fn visit(world: &GameWorld, owner: u8, mut add: impl FnMut(ResourceId, ItemQuality, u16, u32)) {
        let mut ground = HashSet::new();
        for c in world.citizens.iter().filter(|c| c.work_player() == owner) {
            match c.task {
                CitizenTask::HaulPickup { .. } | CitizenTask::PickingUp { .. }
                | CitizenTask::HaulDeliver { .. } | CitizenTask::PuttingDown { .. }
                | CitizenTask::HaulLoose { .. } | CitizenTask::DropHarvest { .. } => {}
                CitizenTask::BuildWork { kind: BuildWorkKind::ClearSiteItem { item_id, .. }, .. } => {
                    if c.carrying.is_none() { ground.insert((item_id, c.id)); }
                }
                CitizenTask::Idle if c.carrying.is_some() || !c.backpack.is_empty() => {}
                _ => continue,
            }
            //同趟送往箱柜的主件和顺路件共用一个收货柜。
            if world.delivering_fuel(c) { continue; }
            for source in c.haul_sources() {
                match source {
                    HaulSource::Ground(id) => { ground.insert((id, c.id)); }
                    HaulSource::Box { kind, quality, voxels, .. } => add(kind, quality, voxels, 1),
                    //收起家具可能被取消，真正拿到之后才作为在途成品。
                    HaulSource::Deployed { .. } => {}
                }
            }
            for item in c.hand_cargo().iter().chain(&c.backpack) {
                if item.build_voxels > 0 {
                    add(item.resource_id(), item.quality, item.build_voxels, 1);
                } else {
                    let n = world.intact_stack_units(item);
                    if n > 0 { add(item.resource_id(), item.quality, 0, n); }
                }
            }
        }
        if !ground.is_empty() {
            for item in &world.dropped_items {
                if item.reserved_by.is_some_and(|who| ground.contains(&(item.id, who)))
                    && world.drop_owner(item) == Some(owner) && (item.build_voxels > 0 || world.intact_unit(item)) {
                    add(item.kind, item.quality, item.build_voxels, 1);
                }
            }
        }
        //台面和工匠背包中的成品已经定级，和普通搬运中的货物按相同规则分配。
        for item in world.finished_workshop_items(owner) {
            let n = world.intact_stack_units(item);
            if n > 0 { add(item.resource_id(), item.quality, 0, n); }
        }
    }
}

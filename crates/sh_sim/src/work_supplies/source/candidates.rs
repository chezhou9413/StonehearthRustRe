use super::Source;
use crate::shop::StoredLot;
use crate::storage::ItemQuality;
use crate::{GameWorld, ResourceId};
use glam::IVec3;

//表示一笔待筛选的地面或箱柜可取货源。
#[derive(Clone, Copy)]
pub(crate) struct Offer {
    pub source: Source,
    pub kind: ResourceId,
    pub grade: ItemQuality,
    pub cell: IVec3,
    pub expiry_order: u64,
    //工坊按可领整件数配料，余料只供建筑使用。
    pub units: u32,
    pub voxels: u16,
    pub lot: StoredLot,
}

impl Offer {
    //返回货源对应的地面物品或箱柜编号。
    pub(crate) fn id(self) -> u32 {
        match self.source {
            Source::Ground(id) | Source::Container(id, _) => id,
        }
    }

    //返回拾取或取出该货源时可站立的格位列表。
    pub(crate) fn stands(self, world: &GameWorld) -> Vec<IVec3> {
        match self.lot {
            StoredLot::Box(idx, _) => world.installation_stands(&world.furniture[idx]),
            StoredLot::Ground(_) => crate::scheduler::adjacent_or_self_cells(&world.terrain, self.cell),
        }
    }
}

//按原顺序遍历指定城镇未预约且匹配的货源，回调返回 true 时立即结束。
pub(crate) fn visit(
    world: &GameWorld,
    owner: u8,
    fragments: bool,
    accepts: impl Fn(ResourceId, ItemQuality) -> bool,
    mut offer: impl FnMut(Offer) -> bool,
) {
    for (idx, d) in world.dropped_items.iter().enumerate() {
        if d.reserved_by.is_none()
            && accepts(d.kind, d.quality)
            && world.drop_owner(d) == Some(owner)
            && (world.intact_unit(d) || (fragments && d.build_voxels > 0))
            && offer(Offer {
                source: Source::Ground(d.id),
                kind: d.kind,
                grade: d.quality,
                cell: d.cell,
                expiry_order: d.food.expiry_order(),
                units: u32::from(d.build_voxels == 0),
                voxels: d.build_voxels,
                lot: StoredLot::Ground(idx),
            })
        {
            return;
        }
    }

    let closed = world.unavailable_cabinets();
    for lot in world.free_box_items(owner) {
        if (lot.units > 0 || (fragments && lot.build_voxels > 0))
            && accepts(lot.kind, lot.quality)
        {
            let f = &world.furniture[lot.furniture];
            if closed.contains(&f.id) { continue; }
            if offer(Offer {
                source: Source::Container(f.id, lot.quality),
                kind: lot.kind,
                grade: lot.quality,
                cell: f.cell,
                expiry_order: f.storage.as_ref().unwrap().items[lot.slot].food.expiry_order(),
                units: lot.units,
                voxels: lot.build_voxels,
                lot: StoredLot::Box(lot.furniture, lot.slot),
            })
            {
                return;
            }
        }
    }
}

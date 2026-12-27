use crate::nav::FailureCooldowns;
use crate::storage::{CarriedItem, ItemQuality};
use crate::world::GameWorld;
use glam::IVec3;
use sh_assets::defs::ResourceId;

mod candidates;
pub(crate) use candidates::visit as visit_sources;
pub(crate) use candidates::Offer;

//货源使用实体编号，搬运途中仓库和地上物资都可能发生变化。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) enum Source {
    Ground(u32),
    Container(u32, ItemQuality),
}

impl Source {
    //按箱柜、物品和品质扣除预约，地面物品由实体本身记录预约人。
    pub(crate) fn box_pickup(self, kind: ResourceId) -> Option<(u32, ResourceId, ItemQuality)> {
        match self {
            Self::Container(id, quality) => Some((id, kind, quality)),
            Self::Ground(_) => None,
        }
    }

    //交接前按现有货源的实际占地复核站位，搬迁前的旧坐标不能继续取件。
    pub(crate) fn contact(self, world: &GameWorld, owner: u8, feet: IVec3) -> Option<glam::Vec3> {
        match self {
            Self::Ground(id) => world.dropped_items.by_id(id)
                .filter(|d| world.drop_owner(d) == Some(owner) && crate::scheduler::within_reach(feet, d.cell))
                .map(|d| d.pos),
            Self::Container(id, _) => world.furniture.iter()
                .find(|f| f.id == id && f.built && f.owner == owner && !f.should_restock
                    && !world.dismantling_fixture(f) && !world.fixture_relocating(id) && world.installation_stands(f).contains(&feet))
                .map(|f| f.pos),
        }
    }
}

//材料交接时只从抵达的单个货源取一单位，并保留其品质。
pub(crate) fn take_unit(world: &mut GameWorld, source: Source, kind: ResourceId, who: u32) -> Option<CarriedItem> {
    take_unit_of_quality(world, source, kind, who, None, 0)
}

//到达后核对预约的品质和余量，防止同箱的整料与余料互换。
pub(crate) fn take_unit_of_quality(
    world: &mut GameWorld, source: Source, kind: ResourceId, who: u32, quality: Option<ItemQuality>, build_voxels: u16,
) -> Option<CarriedItem> {
    let item = move_unit(world, source, kind, who, quality, build_voxels)?;
    world.ledger.mark_dirty();
    Some(item)
}

//运往同城工地的货物仍计入在途库存，只在开封或实际消耗时记账。
pub(super) fn move_unit(
    world: &mut GameWorld, source: Source, kind: ResourceId, who: u32, quality: Option<ItemQuality>, build_voxels: u16,
) -> Option<CarriedItem> {
    let item = match source {
        Source::Ground(id) => {
            let at = world.dropped_items.index_of(id)?;
            let d = &world.dropped_items[at];
            if d.kind != kind || d.reserved_by != Some(who) || quality.is_some_and(|q| q != d.quality)
                || d.build_voxels != build_voxels || (build_voxels == 0 && !world.intact_unit(d)) {
                return None;
            }
            world.remove_ground_item(at).as_carried()
        }
        Source::Container(id, grade) => {
            if quality.is_some_and(|q| q != grade) { return None; }
            let meta = &world.resources.get(kind).meta;
            let st = world
                .furniture
                .iter_mut()
                .find(|f| f.id == id && f.built)?
                .storage
                .as_mut()?;
            let mut matching = st.items.iter().enumerate().filter(|(_, it)| {
                it.resource_id() == kind && it.stacks_left > 0 && grade == it.quality
                    && it.build_voxels == build_voxels && !it.food.expired(world.tick_count)
                    && (it.stacks_left > 1 || meta.food.as_ref().is_none_or(|spec| it.food.portions == it.food.full_portions(spec)))
            });
            //同柜同品质的预约按件核销。临期货先出，耐久物品仍取首个匹配货位。
            let (at, _) = if meta.decay.is_some() {
                matching.min_by_key(|(_, it)| it.food.expiry_order())
            } else {
                matching.next()
            }?;
            st.take_unit_at(at, &world.resources)
        }
    };
    Some(item)
}

//在本城寻找符合要求的最近货源，只有实际派发时才执行寻路。
pub(crate) fn route_to_source(
    world: &mut GameWorld,
    i: usize,
    accepts: impl Fn(ResourceId) -> bool,
) -> Option<(Source, ResourceId, Vec<IVec3>)> {
    route_with_quality(world, i, world.citizens[i].owner, None, false, accepts).map(|(s, k, _, _, path)| (s, k, path))
}

//建材先用余料。配件只在可达货源中优先用普通品，选定后锁定实物的品质。
pub(crate) fn route_with_quality(
    world: &mut GameWorld, i: usize, owner: u8, grades: Option<[u32; 4]>, allow_fragments: bool,
    accepts: impl Fn(ResourceId) -> bool,
) -> Option<(Source, ResourceId, u16, ItemQuality, Vec<IVec3>)> {
    route_preferred(world, i, owner, grades, allow_fragments, |id, _| accepts(id).then_some(0))
}

//工地和农田共用一次货源扫描，先按物资偏好排序，同档再比较距离。
pub(crate) fn route_preferred(
    world: &mut GameWorld, i: usize, owner: u8, grades: Option<[u32; 4]>, allow_fragments: bool,
    preference: impl Fn(ResourceId, ItemQuality) -> Option<u16>,
) -> Option<(Source, ResourceId, u16, ItemQuality, Vec<IVec3>)> {
    route_matching(world, i, owner, grades, allow_fragments, preference, |_, _| true)
}

//粉碎机只取公共库存，优先使用低品质成品，不能从私人箱柜或散落的物品中拿货。
pub(crate) fn route_public(world: &mut GameWorld, i: usize, item: ResourceId) -> Option<(Source, ResourceId, Vec<IVec3>)> {
    route_matching(world, i, world.citizens[i].owner, None, false,
        |id, quality| (id == item).then_some(quality as u16),
        |world, lot| match lot {
            crate::shop::StoredLot::Ground(n) => world.dropped_items[n].stored_slot.is_some(),
            crate::shop::StoredLot::Box(n, _) => world.public_stock_storage(&world.furniture[n].uri),
        }).map(|(s, k, _, _, path)| (s, k, path))
}

//先按物资偏好排序，再在合格货位中确定路径。
fn route_matching(
    world: &mut GameWorld, i: usize, owner: u8, grades: Option<[u32; 4]>, allow_fragments: bool,
    preference: impl Fn(ResourceId, ItemQuality) -> Option<u16>, allowed: impl Fn(&GameWorld, crate::shop::StoredLot) -> bool,
) -> Option<(Source, ResourceId, u16, ItemQuality, Vec<IVec3>)> {
    //转职可在睡眠或用餐时发起，路径起点要与离开床椅后的站位一致。
    let start = world.departure_cell(i)?;
    let who = world.citizens[i].id;
    let mut best = None;
    visit_sources(world, owner, allow_fragments, |kind, grade| {
        grades.is_none_or(|allowed| allowed[grade as usize - 1] > 0) && preference(kind, grade).is_some()
    }, |offer| {
        if !allowed(world, offer.lot) { return false; }
        let distance = (offer.voxels == 0, preference(offer.kind, offer.grade), grades.map(|_| offer.grade), (offer.cell - start).length_squared());
        let id = offer.id();
        if best.as_ref().is_some_and(|(d, _, _, _, _, _, _)| *d <= distance)
            || world.cooldowns.is_cooling(FailureCooldowns::pack_id(8, id), world.tick_count) {
            return false;
        }
        let mut goals = offer.stands(world);
        goals.retain(|p| world.topology.are_connected(start, *p));
        if !goals.is_empty() {
            best = Some((distance, offer.source, offer.kind, goals, id, offer.voxels, offer.grade));
        }
        false
    });
    let (_, source, kind, goals, id, voxels, grade) = best?;
    let Some(path) = world.site_path(start, &goals) else {
        world
            .cooldowns
            .mark_failed(FailureCooldowns::pack_id(8, id), world.tick_count);
        return None;
    };
    if let Source::Ground(id) = source {
        world.dropped_items.by_id_mut(id)?.reserved_by = Some(who);
    }
    Some((source, kind, voxels, grade, path))
}

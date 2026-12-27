use super::{Destination, Supply, begin};
use crate::building::BuildWorkKind;
use crate::entity::CitizenTask;
use crate::scheduler::interrupt_citizen_task;
use crate::world::GameWorld;
use glam::{IVec3, Vec3};
use sh_assets::building_template::BuildMaterial;

impl crate::entity::Citizen {
    //领料、取药和取餐在拾取时交接实物，按交接高度选动作。
    pub(crate) fn pick_up_item(&mut self, item: crate::storage::CarriedItem, pos: Vec3) {
        self.carrying = Some(item.resource_id());
        self.carrying_quality = item.quality;
        self.carrying_maker = item.maker;
        self.carrying_component = item.component_id;
        self.carrying_food = item.food;
        self.carrying_voxels = item.build_voxels;
        self.held_tool = None;
        super::face(self, pos);
        self.set_anim(super::carry_animation(pos.y.floor() as i32 - self.cell_pos().y, true), true);
    }

    //整件未开封时按定义换算。余料只能使用手中实际剩下的格数。
    pub(crate) fn build_capacity(&self, per_unit: u32) -> u32 {
        if self.carrying.is_none() { 0 }
        else if self.carrying_voxels == 0 { per_unit }
        else { u32::from(self.carrying_voxels) }
    }

    //施工和取药在交接帧后再离开货位，工坊和普通搬运单独计时。
    pub fn picking_supply(&self) -> bool {
        (self.carrying.is_some() || self.carrying_reserve.is_some()) && self.anim_time < super::TRANSFER_TIME
            && self.anim_state.is_pickup()
            && matches!(self.task, CitizenTask::WorkSupply(_) | CitizenTask::BuildWork { .. }
                | CitizenTask::HealPatient { pickup: None, .. })
    }
}

impl GameWorld {
    //整件和余料共用材质匹配，替代木料用剩后仍属于原来的物种。
    pub fn matches_build_material(&self, kind: crate::ResourceId, mat: BuildMaterial) -> bool {
        self.resources.materials_for_item(kind).contains(&mat)
    }

    //按施工目标清点预约和手持建材。取走一件时从预约转入手持，不重复抵扣。
    pub fn site_materials(&self, site: &crate::building::ConstructionSite) -> SiteMaterials {
        let mut supply = SiteMaterials::new(site.remaining_voxels(&self.resources));
        if site.free_build { return supply; }
        for c in &self.citizens {
            let Some((BuildWorkKind::BuildVoxel { site_id, idx }, _)) = c.build_stand() else { continue; };
            if site.id != site_id || site.owner != c.work_player() { continue; }
            let Some(v) = site.voxels.get(idx).filter(|v| !v.placed && v.reserved_by == Some(c.id)) else { continue; };
            let mat = v.mat.slot();
            let per_unit = self.resources.building_resource(v.mat).stacks;
            if let Some(kind) = c.carrying {
                if self.matches_build_material(kind, v.mat) { supply.held[mat] += c.build_capacity(per_unit); }
            } else if let CitizenTask::WorkSupply(trip) = c.task {
                supply.collecting[mat] += trip.material_amount(per_unit);
            }
        }
        supply
    }
}

//造价和缺料提示共用同一份格数，只有最终件数才向上取整。
pub struct SiteMaterials {
    pub remaining: Vec<u32>,
    pub collecting: Vec<u32>,
    pub held: Vec<u32>,
}

impl SiteMaterials {
    //按当前建材表给预约和手持数量分配相同的槽位。
    pub fn new(remaining: Vec<u32>) -> Self {
        Self { collecting: vec![0; remaining.len()], held: vec![0; remaining.len()], remaining }
    }

    //扣掉已锁定货源的供给，未取货的普通派工不占材料。
    pub fn unpaid(&self) -> Vec<u32> {
        self.remaining.iter().enumerate().map(|(i, &n)| n.saturating_sub(self.collecting[i] + self.held[i])).collect()
    }
}

//只统计本城尚未被预约的实物，包括地面和箱柜。
pub fn material_stock(world: &GameWorld, owner: u8, mat: BuildMaterial) -> u32 {
    world.owned_units(owner, |id| world.matches_build_material(id, mat))
}

impl GameWorld {
    //工地警示只判断本城尚可领取的整件和余料，与造价单、派工和仓柜预约一致。
    pub fn building_material_presence(&self, owner: u8) -> Vec<bool> {
        let (units, fragments) = self.building_material_stock(owner);
        units.iter().zip(fragments).map(|(&n, extra)| n > 0 || extra > 0).collect()
    }

    //建筑面板一次清点全部建材，整件和余料分别计数，箱内预约只结算一次。
    pub fn building_material_stock(&self, owner: u8) -> (Vec<u32>, Vec<u32>) {
        let mut units = vec![0; self.resources.building_materials().len()];
        let mut fragments = vec![0; units.len()];
        let mut count = |kind, whole: u32, voxels: u16| {
            for mat in self.resources.materials_for_item(kind) {
                fragments[mat.slot()] += u32::from(voxels);
                units[mat.slot()] += whole;
            }
        };
        for item in &self.dropped_items {
            if item.reserved_by.is_none() && self.drop_owner(item) == Some(owner) {
                count(item.kind, u32::from(self.intact_unit(item)), item.build_voxels);
            }
        }
        for lot in self.free_box_items(owner) {
            count(lot.kind, lot.units, lot.build_voxels);
        }
        (units, fragments)
    }

    //把实收的格数分成整件和最后一件余料，保留现场全部建材。
    pub(crate) fn drop_build_material(&mut self, owner: u8, center: IVec3, mat: BuildMaterial, voxels: usize) {
        let kind = self.resources.building_resource(mat).id;
        let size = self.resources.building_resource(mat).stacks as usize;
        let count = voxels.div_ceil(size);
        let cells = crate::scheduler::drop_cells(self, center, count, Some(owner));
        for n in 0..count {
            let cell = cells.get(n).copied().unwrap_or(center);
            let mut item = crate::storage::CarriedItem::new(kind, Default::default(), 1);
            if n + 1 == count { item.build_voxels = (voxels % size) as u16; }
            crate::scheduler::place_owned_item(self, item, cell, None, Some(owner));
        }
    }
}

//派工时检查该工序的实物是否已经送达。
pub(crate) fn needs_build_delivery(world: &GameWorld, kind: BuildWorkKind) -> bool {
    match kind {
        BuildWorkKind::BuildVoxel { site_id, .. } => world.building(site_id).is_some_and(|s| !s.free_build),
        BuildWorkKind::PlaceSiteFixture { site_id, idx } => world.building(site_id).is_some_and(|s| {
            !s.free_build && s.fixtures.get(idx).is_some_and(|f| !f.delivered_to_site())
        }),
        _ => false,
    }
}

//工人先用手上符合本工序的材料，空手时才从实物或账本领取。
pub(crate) fn prepare_build(
    world: &mut GameWorld,
    i: usize,
    site: usize,
    kind: BuildWorkKind,
    stand: IVec3,
    target: Vec3,
    remaining: f32,
    budget: &mut usize,
) -> bool {
    let site = &world.buildings[site];
    if let BuildWorkKind::PlaceSiteFixture { idx, .. } = kind {
        let fixture = &site.fixtures[idx];
        if site.free_build || fixture.delivered_to_site() {
            return true;
        }
        if world.citizens[i].carrying.is_some() || world.citizens[i].carrying_reserve.is_some() {
            interrupt_citizen_task(world, i, false);
            return false;
        }
        let uri = &fixture.uri;
        if *budget == 0 { return false; }
        //从派工到领取之间可能有其他人取走物资，按最新余额重新分配品质。
        let Some((exact, allowed)) = world.resources.find(uri).and_then(|id| {
            let allowed = world.fixture_supply(site.owner, None).available(id, fixture.requested_quality());
            (allowed != [0; 4]).then_some((id, allowed))
        }) else {
            interrupt_citizen_task(world, i, true);
            return false;
        };
        let supply = Supply::Fixture(exact, allowed);
        begin(
            world,
            i,
            Destination::Building {
                stand,
                kind,
                target,
                remaining,
            },
            supply,
            budget,
        );
        return false;
    }
    let BuildWorkKind::BuildVoxel { idx, .. } = kind else {
        return true;
    };
    let mat = site.voxels[idx].mat;
    if site.free_build { return true; }
    if let Some(held) = world.citizens[i].carrying {
        if world.matches_build_material(held, mat) { return true; }
        interrupt_citizen_task(world, i, false);
        return false;
    }
    //同批工人依次锁定货源，前面的人已带够收尾材料时让出目标，无需再从仓库取一整件。
    let supply = world.site_materials(site);
    let slot = mat.slot();
    if supply.held[slot] + supply.collecting[slot] >= supply.remaining[slot] {
        interrupt_citizen_task(world, i, false);
        return false;
    }
    if *budget == 0 { return false; }
    begin(
        world,
        i,
        Destination::Building {
            stand,
            kind,
            target,
            remaining,
        },
        Supply::Building(mat),
        budget,
    );
    false
}

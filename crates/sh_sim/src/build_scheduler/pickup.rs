use std::collections::HashMap;

use crate::storage::ItemQuality;
use crate::work_supplies::{camp_pickup, visit_sources};
use crate::{FixtureSupply, GameWorld, ResourceId};
use glam::IVec3;
use sh_assets::building_template::BuildMaterial;

//派工需要领取的建材或配件需求。
#[derive(Copy, Clone, Hash, Eq, PartialEq)]
pub(super) enum Need {
    Material(BuildMaterial),
    Fixture(ResourceId, Option<ItemQuality>),
}

impl Need {
    //返回需求对应的显示名称，指定品质时附带品质前缀。
    pub(super) fn label(self, world: &GameWorld) -> String {
        match self {
            Self::Material(mat) => world.resources.building_resource(mat).name.clone(),
            Self::Fixture(id, grade) => {
                let name = &world.resources.get(id).display_name;
                match grade {
                    Some(q) => format!("{}{name}", q.label()),
                    None => name.to_string(),
                }
            }
        }
    }
}

//区分可取货、缺货和取货受阻。
#[derive(Copy, Clone, Eq, PartialEq)]
pub(super) enum Access {
    Ready,
    Empty,
    Blocked(IVec3),
}

//同一次派工内，每个连通区的同种需求只查一次货源。
pub(super) struct Pickups {
    owner: u8,
    cache: HashMap<(Need, u32), Access>,
    fixtures: Option<FixtureSupply>,
}

impl Pickups {
    //为本城工人准备取货查询。
    pub(super) fn new(owner: u8) -> Self {
        Self {
            owner,
            cache: HashMap::new(),
            fixtures: None,
        }
    }

    //查询并缓存指定连通区对目标需求的取货可达状态。
    pub(super) fn access(&mut self, world: &GameWorld, region: u32, need: Need) -> Access {
        if let Some(&cached) = self.cache.get(&(need, region)) {
            return cached;
        }
        let access = match need {
            Need::Material(mat) => scan_sources(world, self.owner, region, true, |kind, _| {
                world.matches_build_material(kind, mat)
            }),
            Need::Fixture(id, grade) => self.check_fixture(world, region, id, grade),
        };
        self.cache.insert((need, region), access);
        access
    }

    //检查配件在营地账面与实体货源中的取货可达状态。
    fn check_fixture(
        &mut self,
        world: &GameWorld,
        region: u32,
        id: ResourceId,
        grade: Option<ItemQuality>,
    ) -> Access {
        let supply = self
            .fixtures
            .get_or_insert_with(|| world.fixture_supply(self.owner, None));
        let allowed = supply.available(id, grade);
        if allowed == [0; 4] {
            return Access::Empty;
        }

        //允许普通品质且营地有可用账面时先检查营地邻格，不通再查实物。
        let mut camp_blocked = None;
        if allowed[0] > 0 && world.free_fixture_account(self.owner, id).is_some()
            && let Some((cell, stands)) = camp_pickup(world, self.owner)
        {
            if stands_reachable(world, region, &stands) {
                return Access::Ready;
            }
            camp_blocked = Some(cell);
        }

        match scan_sources(world, self.owner, region, false, |kind, q| {
            kind == id && allowed[q as usize - 1] > 0
        }) {
            Access::Empty => camp_blocked.map_or(Access::Empty, Access::Blocked),
            access => access,
        }
    }
}

//遍历符合要求的实体货源，返回可达状态或首个不可达货源坐标。
fn scan_sources(
    world: &GameWorld,
    owner: u8,
    region: u32,
    fragments: bool,
    accepts: impl Fn(ResourceId, ItemQuality) -> bool,
) -> Access {
    let mut access = Access::Empty;
    visit_sources(world, owner, fragments, accepts, |offer| {
        if access == Access::Empty { access = Access::Blocked(offer.cell); }
        if region == 0 { return true; }
        if stands_reachable(world, region, &offer.stands(world)) {
            access = Access::Ready;
            return true;
        }
        false
    });
    access
}

//判断站位列表中是否存在属于目标连通区的格子。
fn stands_reachable(world: &GameWorld, region: u32, stands: &[IVec3]) -> bool {
    region != 0
        && stands
            .iter()
            .any(|&cell| world.topology.region_of(cell) == region)
}

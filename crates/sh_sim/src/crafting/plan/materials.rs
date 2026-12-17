use crate::blueprint_restock::transit::Transit;
use crate::storage::ItemQuality;
use crate::{ConstructionSite, FixtureSupply, GameWorld, ResourceId};
use sh_assets::building_template::BuildMaterial;
use std::collections::BTreeMap;

//工地备料收集到的原始建材、配件与人工处理缺口
#[derive(Default)]
pub(super) struct Demands {
    pub(super) sites: usize,
    pub(super) materials: [u32; 4],
    pub(super) fixtures: BTreeMap<ResourceId, u32>,
    pub(super) manual: Vec<(String, u32)>,
}

//收集工地完整备料的原始缺口并同步抵扣已占用库存
pub(super) fn collect(
    world: &GameWorld,
    site: &ConstructionSite,
    town: bool,
    stock: &mut [u32],
) -> Demands {
    let moving = Transit::collect(world, site.owner);
    //工坊成品和在途整件按品质并入库存，余料单独折算未付建材格数。
    for (&id, counts) in &moving.items {
        let slot = &mut stock[id.0 as usize];
        *slot = counts.iter().fold(*slot, |acc, &n| acc.saturating_add(n));
    }

    let (sites, unpaid, grouped) = world.restock_totals(site, town);

    let mut demands = Demands {
        sites,
        ..Demands::default()
    };
    collect_fixtures(world, site, town, &moving, grouped, stock, &mut demands);
    collect_materials(world, site, unpaid, moving.fragments, stock, &mut demands);
    demands
}

//按物品合并配件需求、核对分档库存并抵扣已满足数量
fn collect_fixtures(
    world: &GameWorld,
    site: &ConstructionSite,
    town: bool,
    moving: &Transit,
    grouped: BTreeMap<&str, [u32; 5]>,
    stock: &mut [u32],
    demands: &mut Demands,
) {
    let mut merged: BTreeMap<ResourceId, [u32; 5]> = BTreeMap::new();
    for (uri, needs) in grouped {
        let Some(item) = world.resources.find(uri) else {
            push_unknown_manual(&mut demands.manual, uri, &needs);
            continue;
        };
        let entry = merged.entry(item).or_default();
        for idx in 0..5 {
            entry[idx] = entry[idx].saturating_add(needs[idx]);
        }
    }
    if merged.is_empty() {
        return;
    }

    let stock_by_grade = if town {
        FixtureSupply::for_town(world, site.owner)
    } else {
        world.fixture_supply(site.owner, Some(site.id))
    };
    for (item, needs) in merged {
        let transit = moving.items.get(&item).copied().unwrap_or_default();
        let covered = stock_by_grade.for_restock(item, &needs, transit);
        //各档实物合计减去不限品质可用量，正好是当前与其他在建工地需保留的指定品质。
        let protected = covered[1..].iter().sum::<u32>() - covered[0];
        let used = protected + needs[0].min(covered[0]);
        let slot = &mut stock[item.0 as usize];
        *slot = slot.saturating_sub(used);
        let any_short = needs[0].saturating_sub(covered[0]);
        if any_short > 0 {
            demands.fixtures.insert(item, any_short);
        }
        for idx in 2..=4 {
            let short = needs[idx].saturating_sub(covered[idx]);
            if short > 0 {
                let label = quality_label(&world.resources.get(item).display_name, idx);
                demands.manual.push((label, short));
            }
        }
    }
}

//按余料折算建材整件需求并依次抵扣主材与替代材库存
fn collect_materials(
    world: &GameWorld,
    site: &ConstructionSite,
    unpaid: [u32; 4],
    moving_fragments: [u32; 4],
    stock: &mut [u32],
    demands: &mut Demands,
) {
    let salvage = world.building_material_stock(site.owner).1;
    let remaining_voxels = std::array::from_fn(|i| {
        unpaid[i]
            .saturating_sub(salvage[i])
            .saturating_sub(moving_fragments[i])
    });
    let units = world.resources.building_costs(remaining_voxels);
    for mat in BuildMaterial::ALL {
        let i = mat as usize;
        let primary = world.resources.building_resource(mat).id;
        demands.materials[i] = world.take_build_output(stock, primary, Some(mat), units[i]);
    }
}

//将未识别配件的各档需求记入人工处理列表
fn push_unknown_manual(manual: &mut Vec<(String, u32)>, uri: &str, needs: &[u32; 5]) {
    if needs[0] > 0 {
        manual.push((uri.to_string(), needs[0]));
    }
    for idx in 2..=4 {
        if needs[idx] > 0 {
            manual.push((quality_label(uri, idx), needs[idx]));
        }
    }
}

//拼接物品名称与指定品质标签
fn quality_label(name: &str, idx: usize) -> String {
    format!("{name} ({})", ItemQuality::from_u8(idx as u8).label())
}

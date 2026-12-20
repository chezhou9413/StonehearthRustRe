use sh_assets::i18n as lang;
use super::{CARGO_LIMIT, GOLD_BAG, GOLD_PER_BAG, ReEmbarkItem};
use crate::storage::ItemQuality;
use crate::{GameWorld, ResourceId, TownBannerBuff};
use std::collections::BTreeMap;

//让建城旗帜以信物形态随行，转化目标来自旗帜实体自己的配置。
fn banner_token(world: &GameWorld, owner: u8) -> Option<ResourceId> {
    let uri = match world.town(owner).banner_buff {
        TownBannerBuff::None => return None,
        TownBannerBuff::Vitality => "stonehearth:banner:vitality",
        TownBannerBuff::Strength => "stonehearth:banner:strength",
        TownBannerBuff::Cunning => "stonehearth:banner:cunning",
    };
    let banner = world.resources.get(world.resources.find(uri)?);
    world.resources.find(banner.meta.reembark_version.as_deref()?)
}

//按物品栏将可出售货物、金币和特殊传承合并。每种特殊传承同档最多列一件。
pub fn crew_supplies(world: &GameWorld, owner: u8) -> BTreeMap<(String, ItemQuality), u32> {
    let mut items: BTreeMap<_, _> = world.sale_counts(owner).into_iter()
        .map(|((key, quality), n)| ((key.to_owned(), quality), n)).collect();
    let bags = world.shop_gold(owner) / GOLD_PER_BAG;
    if bags > 0 { items.insert((GOLD_BAG.to_owned(), ItemQuality::Normal), bags); }
    if let Some(token) = banner_token(world, owner) {
        //保留已有可出售信物的库存数量，避免被本城旗帜覆盖回一件。
        let entry = items.entry((world.resources.get(token).key.clone(), ItemQuality::Normal)).or_insert(0);
        *entry = (*entry).max(1);
    }
    world.visit_inventory(|player, id, quality, count, _| {
        if player != owner || count == 0 { return; }
        let item = world.resources.get(id);
        if let Some(target) = item.meta.reembark_version.as_deref().and_then(|uri| world.resources.find(uri)) {
            let target_def = world.resources.get(target);
            //转换后的传承物品不支持多品质时统一落为普通品质。
            let target_quality = if target_def.meta.variable_quality { quality } else { ItemQuality::Normal };
            let entry = items.entry((target_def.key.clone(), target_quality)).or_insert(0);
            *entry = (*entry).max(1);
        }
    });
    items
}

//确认时校验选择在本城是否有效。欢送期间居民可以继续用餐、搬运和交易。
pub(super) fn validate(world: &GameWorld, owner: u8, items: &[ReEmbarkItem]) -> Result<(), String> {
    let mut remaining = CARGO_LIMIT;
    let mut stock = crew_supplies(world, owner);
    for row in items {
        if row.count == 0 {
            return Err(lang::trf("sim.reembark.invalid_quantity_goods_accompanying", &[format_args!("{}", row.key)]));
        }
        remaining = remaining.checked_sub(row.count).ok_or(lang::tr("sim.reembark.carrying_up_ten_pieces_material"))?;
        let available = stock.remove(&(row.key.clone(), row.quality)).unwrap_or(0);
        if available < row.count {
            let name = world.resources.find(&row.key).map_or(row.key.as_str(), |id| world.resources.get(id).display_name.as_str());
            return Err(lang::trf("sim.reembark.quality_s_good_items", &[format_args!("{}", row.quality.label()),
                format_args!("{name}"),
                format_args!("{}", row.count - available)]));
        }
    }
    Ok(())
}

//在散场后按清单重新查找可出售库存。旗帜和友谊锣本体不在此清单中。
pub(super) fn settle(world: &mut GameWorld, owner: u8, items: Vec<ReEmbarkItem>) {
    for row in items {
        if row.key == GOLD_BAG {
            let gold = world.shop_gold(owner);
            world.set_player_gold(owner, gold.saturating_sub(row.count.saturating_mul(GOLD_PER_BAG)));
        } else if world.withdraw_sale_stock(owner, &row.key, row.quality, row.count, true) == 0 {
            log::debug!("{}", lang::trf("sim.reembark.end_joy_town_inventory_deducted", &[format_args!("{owner}"),
                            format_args!("{}", row.key),
                            format_args!("{}", row.quality.label()),
                            format_args!("{}", row.count)]));
        } else if world.resources.find(&row.key).is_some_and(|id| world.resources.get(id).meta.equipment.is_some()) {
            world.equipment_dirty = true;
        }
    }
    world.ledger.mark_dirty();
    world.refresh_player_summaries();
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
}

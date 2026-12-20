use crate::i18n as lang;
use std::{collections::BTreeSet, num::NonZeroU16};
use serde::{Deserialize, Serialize};
use crate::{defs::{ResourceCatalog, ResourceId}, error::{AssetError, Result}};
use super::ExclusiveOffer;

//每一级摊位的货架主体和实物展示挂点，坐标以千分之一格计。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Exhibit {
    pub parts: Vec<DisplayPart>,
    pub slots: Vec<DisplaySlot>,
}

//货架、灯和招牌按 QB 矩阵拆开，原始缩放保留到万分之一格。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DisplayPart {
    pub key: String,
    pub offset: [i16; 3],
    pub scale: NonZeroU16,
}

//挂点坐标与缩放以千分之一计，旋转以毫弧度计。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DisplaySlot {
    pub offset: [i16; 3],
    pub turn: i16,
    pub size: NonZeroU16,
    pub quality: u8,
    pub rarity: u8,
}

impl Exhibit {
    //矩阵名用于客户端拆出指定款式，不能直接把整张招牌模型贴上去。
    pub(super) fn valid(&self, vfs: &crate::vfs::ModVfs) -> bool {
        !self.parts.is_empty() && self.parts.iter().all(|p| p.key.rsplit_once('#')
            .is_some_and(|(file, matrix)| !matrix.is_empty() && vfs.contains_file(file)))
            && self.slots.iter().all(|s| (1..=4).contains(&s.quality))
    }
}

//一条求购条件可涵盖一类物品，所有品质和品种共用剩余配额。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Wanted {
    pub items: BTreeSet<ResourceId>,
    pub price_percent: u16,
    pub chance: Option<u8>,
    pub quantity: u32,
}

//指定实物或多个同时满足的材料标签，未写概率时必选。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    item: Option<String>,
    material: Option<String>,
    price_percent: NonZeroU16,
    chance: Option<u8>,
    quantity: Option<NonZeroU16>,
}

impl Request {
    //把目录中可售的实物预编译成集合，成交时只比较资源编号。
    pub(super) fn compile(self, resources: &ResourceCatalog) -> Result<Wanted> {
        if self.item.is_some() == self.material.is_some() || self.chance.is_some_and(|n| n > 100) {
            return Err(AssetError::InvalidEvent(lang::tr("assets.encounters.probability_purchase_specified_items_materials").into()));
        }
        let mut items = BTreeSet::new();
        if let Some(key) = self.item && let Some(id) = resources.find(&key) && resources.get(id).meta.shop_sellable {
            items.insert(id);
        }
        if let Some(material) = self.material
            && let Some((mask, tags)) = resources.vanilla.as_ref().unwrap().materials.query_mask(&material) {
            items.extend(resources.ids().filter(|&id| {
                let m = &resources.get(id).meta;
                m.shop_sellable && m.material_mask.contains_all(mask) && tags.iter().all(|t| m.extra_tags.contains(t))
            }));
        }
        Ok(Wanted { items, price_percent: self.price_percent.get(), chance: self.chance,
            quantity: self.quantity.map_or(u32::MAX, |n| u32::from(n.get())) })
    }
}

//沿用本体商店目录过滤，只对模板中实际可售的商品抽取限量种类。
pub(super) fn template(id: &str, doc: &serde_json::Value, resources: &ResourceCatalog) -> Result<Vec<ExclusiveOffer<ResourceId>>> {
    let materials = &resources.vanilla.as_ref().unwrap().materials;
    let shop = crate::vanilla::monsters_gm::parse_shop_encounter("", id, doc, resources, materials)
        .ok_or_else(|| AssetError::InvalidEvent(lang::trf("assets.encounters.businessman_lack_store_manifests", &[format_args!("{id}")])))?;
    let rows = &doc["shop_info"]["inventory"]["entries"];
    let mut out = Vec::new();
    for (i, rule) in shop.entries.into_iter().enumerate() {
        let qty = &rows[i]["quantity"];
        let limit = qty["max_unique"].as_u64().unwrap_or(rule.items.len() as u64).min(rule.items.len() as u64);
        if limit == 0 || rule.max_qty == 0 { continue; }
        let percent = (rule.price_multiplier * 100.0).round() as u16;
        let fine = rows[i]["fine_item_chance"].as_f64();
        if fine.is_some_and(|chance| !(0.0..=1.0).contains(&chance)) {
            return Err(AssetError::InvalidEvent(lang::trf("assets.encounters.businessman_i_don_t_think_2", &[format_args!("{id}"), format_args!("{}", i + 1)])));
        }
        if percent == 0 || rule.max_qty > u32::from(u16::MAX) {
            return Err(AssetError::InvalidEvent(lang::trf("assets.encounters.businessman_i_don_t_think", &[format_args!("{id}"), format_args!("{}", i + 1)])));
        }
        out.push(ExclusiveOffer { items: rule.items, count: [rule.min_qty as u16, rule.max_qty as u16],
            max_unique: NonZeroU16::new(limit as u16).unwrap(), price_percent: NonZeroU16::new(percent).unwrap(),
            fine_percent: fine.map(|chance| (chance * 100.0).round() as u8) });
    }
    Ok(out)
}

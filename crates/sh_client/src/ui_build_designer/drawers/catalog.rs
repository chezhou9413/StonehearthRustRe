use super::{FixtureChoices, stock::{Availability, DraftStock}};
use sh_assets::{AssetDatabase, catalog::CatalogEntry, gameplay::FixtureGroup};

//保留物品、品质和本次核算结果，搜索、图标及悬停提示共用一份数据。
#[derive(Clone, Copy)]
pub(super) struct Choice<'a> {
    pub item: &'a CatalogEntry,
    pub quality: Option<u8>,
    pub quantity: u32,
    pub available: Availability,
}

impl Choice<'_> {
    //未指定品质和普通品质共享同一项，补货后仍能指向对应的实物。
    pub(super) fn matches(self, id: sh_sim::ResourceId, quality: Option<u8>) -> bool {
        self.item.resource_id == Some(id) && self.quality.filter(|&q| q > 1) == quality
    }
}

impl FixtureChoices<'_> {
    //普通品质与无指定品质共用一个入口，指定品质只列出真实库存。
    pub(super) fn group<'a>(
        &self, assets: &'a AssetDatabase, group: &FixtureGroup, draft: &DraftStock,
        query: &str, stock_only: bool, free: bool,
    ) -> Vec<Choice<'a>> {
        let mut items = Vec::new();
        let category = (!query.is_empty()).then(|| group.label.to_lowercase());
        for &(index, id) in &group.items {
            let meta = &assets.resources.get(id).meta;
            if meta.golem.is_some() || meta.summon_stone || meta.open_loot { continue; }
            let item = &assets.catalog.entries[index];
            let stock = self.supply.counts()[id.0 as usize];
            let craftable = self.craftable[id.0 as usize];
            if stock == [0; 4] && (stock_only || !craftable) { continue; }
            let names = (!query.is_empty()).then(|| (item.display_name.to_lowercase(), item.uri.to_lowercase()));
            let mut add = |quality: Option<u8>, quantity: u32| {
                let available = draft.assess(self.supply, id, quality);
                if let Some((name, uri)) = &names {
                    let grade = quality.unwrap_or(1);
                    let quality_name = sh_sim::storage::ItemQuality::from_u8(grade).label();
                    let enough = free || available.spare > 0;
                    let matched = query.split_whitespace().all(|word| {
                        name.contains(word) || uri.contains(word) || quality_name.contains(word)
                            || category.as_ref().is_some_and(|s| s.contains(word))
                            || (quantity > 0 && "有库存 现货".contains(word))
                            || (enough && "可再放".contains(word))
                            || (!enough && ("需补".contains(word) || (available.displaced() && "占用".contains(word))))
                            || (grade == 1 && ("任意品质".contains(word) || (craftable && "可制作".contains(word))))
                    });
                    if !matched { return; }
                }
                items.push(Choice { item, quality, quantity, available });
            };
            if !stock_only && craftable && stock[0] == 0 { add(None, 0); }
            for (i, amount) in stock.into_iter().enumerate() {
                if amount > 0 { add(Some((i + 1) as u8), amount); }
            }
        }
        items
    }
}

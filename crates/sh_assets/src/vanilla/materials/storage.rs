use super::{MaterialRegistry, StockpileFilterCategory, StockpileFilterGroup, load_filter_groups};
use crate::{defs::ResourceDef, error::{AssetError, Result}, i18n as lang, manifest::ModRegistry, vfs::ModVfs};
use std::ops::Range;

pub(in crate::vanilla) const DEFAULT: &str = "stonehearth:ui:stockpile:filters";

//每种箱柜共用一段连续的分类编号，图标和名称保留原表分组。
#[derive(Debug, Clone)]
pub struct StorageFilters {
    uri: String,
    pub groups: Vec<StockpileFilterGroup>,
    pub indices: Range<u16>,
}

impl StorageFilters {
    //按分类编号查找选中的补货物资。
    pub fn category(&self, index: u16) -> Option<&StockpileFilterCategory> {
        self.groups.iter().flat_map(|g| &g.categories).nth(index.checked_sub(self.indices.start)? as usize)
    }
}

impl MaterialRegistry {
    //按物品目录的固定顺序为每张表分配编号，普通箱使用第零张表。
    pub(in crate::vanilla) fn storage_list(&mut self, vfs: &ModVfs, registry: &ModRegistry, uri: &str) -> Result<u16> {
        if let Some(id) = self.storage_lists.iter().position(|list| list.uri == uri) {
            return Ok(id as u16);
        }
        let groups = load_filter_groups(vfs, registry, self, uri)?;
        let start = self.storage_lists.last().map_or(0, |list| list.indices.end);
        let end = usize::from(start) + groups.iter().map(|g| g.categories.len()).sum::<usize>();
        if end > u16::MAX as usize || self.storage_lists.len() > u16::MAX as usize {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.enter_box_filter_directory_exceeding").into()));
        }
        let id = self.storage_lists.len() as u16;
        self.storage_lists.push(StorageFilters { uri: uri.into(), groups, indices: start..end as u16 });
        Ok(id)
    }

    //堆场按位筛选，箱柜只记录物品命中的分类。搬运途中无需再次匹配材质。
    pub(crate) fn compile_storage_filters(&self, items: &mut [ResourceDef]) -> Result<()> {
        let classes: Vec<_> = self.stockpile_groups.iter().flat_map(|g| &g.categories).collect();
        if classes.len() >= u128::BITS as usize {
            return Err(AssetError::Definition(format!("堆场筛选表有 {} 类，最多支持 127 类", classes.len())));
        }
        let inputs: Vec<_> = self.storage_lists.iter().flat_map(|list| &list.groups).flat_map(|g| &g.categories).collect();
        let other = classes.iter().position(|cat| cat.filter_tag == "stockpile_other");
        let rotten = self.extra_tag_ids.get("stockpile_rotten");
        for item in items {
            let meta = &mut item.meta;
            if meta.decay.as_ref().is_some_and(|d| d.flies) && let Some(&tag) = rotten
                && !meta.extra_tags.contains(&tag) { meta.extra_tags.push(tag); }
            let matches = |cat: &StockpileFilterCategory| cat.matches(meta.material_mask, &meta.extra_tags);
            let mut bits = 0;
            for (idx, cat) in classes.iter().enumerate() {
                if matches(cat) { bits |= 1u128 << idx; }
            }
            //未命中公开分类的实物仍可单独指定去向，专用输入箱只接收自己列出的类别。
            let unclassified = bits == 0 && !classes.is_empty();
            if unclassified { bits = 1u128 << other.unwrap_or(classes.len()); }
            meta.stockpile_mask = bits;
            meta.input_filters = inputs.iter().enumerate()
                .filter_map(|(idx, cat)| (matches(cat) || unclassified && cat.filter_tag == "stockpile_other")
                    .then_some(idx as u16)).collect();
        }
        Ok(())
    }
}

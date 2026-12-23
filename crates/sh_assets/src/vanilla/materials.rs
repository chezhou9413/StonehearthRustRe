use crate::i18n as lang;
use std::collections::HashMap;

use serde_json::Value;

use crate::i18n::resolve_text;
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;

// 64 位高频材质标签位掩码（支持 O(1) 配方原料校验、仓储过滤与商人选货）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct MaterialMask(pub u64);

impl MaterialMask {
    pub const EMPTY: Self = Self(0);

    pub const WOOD: u64 = 1 << 0;
    pub const STONE: u64 = 1 << 1;
    pub const CLAY: u64 = 1 << 2;
    pub const CLAY_BRICK: u64 = 1 << 3;
    pub const RESOURCE: u64 = 1 << 4;
    pub const FIBER: u64 = 1 << 5;
    pub const THREAD: u64 = 1 << 6;
    pub const CLOTH: u64 = 1 << 7;
    pub const LEATHER: u64 = 1 << 8;
    pub const PELT: u64 = 1 << 9;
    pub const ORE: u64 = 1 << 10;
    pub const COPPER: u64 = 1 << 11;
    pub const TIN: u64 = 1 << 12;
    pub const BRONZE: u64 = 1 << 13;
    pub const IRON: u64 = 1 << 14;
    pub const STEEL: u64 = 1 << 15;
    pub const SILVER: u64 = 1 << 16;
    pub const GOLD: u64 = 1 << 17;
    pub const COAL: u64 = 1 << 18;
    pub const INGOT: u64 = 1 << 19;
    pub const HERB: u64 = 1 << 20;
    pub const HEALING_ITEM: u64 = 1 << 21;
    pub const FOOD: u64 = 1 << 22;
    pub const FOOD_CONTAINER: u64 = 1 << 23;
    pub const RAW_FOOD: u64 = 1 << 24;
    pub const PREPARED_FOOD: u64 = 1 << 25;
    pub const VEGETARIAN: u64 = 1 << 26;
    pub const MEAT: u64 = 1 << 27;
    pub const ANIMAL_FEED: u64 = 1 << 28;
    pub const SEED: u64 = 1 << 29;
    pub const FURNITURE: u64 = 1 << 30;
    pub const DECORATION: u64 = 1 << 31;
    pub const CONSTRUCTION: u64 = 1 << 32;
    pub const PORTAL: u64 = 1 << 33;
    pub const LIGHT_SOURCE: u64 = 1 << 34;
    pub const STORAGE: u64 = 1 << 35;
    pub const TOOL: u64 = 1 << 36;
    pub const TALISMAN: u64 = 1 << 37;
    pub const WEAPON: u64 = 1 << 38;
    pub const MELEE_WEAPON: u64 = 1 << 39;
    pub const RANGED_WEAPON: u64 = 1 << 40;
    pub const ARMOR: u64 = 1 << 41;
    pub const SHIELD: u64 = 1 << 42;
    pub const WEALTH: u64 = 1 << 43;
    pub const TROPHY: u64 = 1 << 44;
    pub const GIZMO: u64 = 1 << 45;
    pub const STOCKPILE_WOOD: u64 = 1 << 46;
    pub const STOCKPILE_STONE: u64 = 1 << 47;
    pub const STOCKPILE_CLAY: u64 = 1 << 48;
    pub const STOCKPILE_ORE: u64 = 1 << 49;
    pub const STOCKPILE_PLANT: u64 = 1 << 50;
    pub const STOCKPILE_ANIMAL_PART: u64 = 1 << 51;
    pub const STOCKPILE_EQUIPMENT: u64 = 1 << 52;
    pub const STOCKPILE_FURNITURE: u64 = 1 << 53;
    pub const STOCKPILE_DECORATION: u64 = 1 << 54;
    pub const STOCKPILE_PORTAL: u64 = 1 << 55;
    pub const STOCKPILE_CONSUMABLE: u64 = 1 << 56;
    pub const STOCKPILE_WEALTH: u64 = 1 << 57;
    pub const REFINED: u64 = 1 << 58;
    pub const EGG: u64 = 1 << 59;
    pub const FLOUR: u64 = 1 << 60;
    pub const SUGAR: u64 = 1 << 61;
    pub const GEAR: u64 = 1 << 62;
    pub const DIRT: u64 = 1 << 63;

    #[inline]
    pub fn contains_all(self, required: Self) -> bool {
        (self.0 & required.0) == required.0
    }

    #[inline]
    pub fn intersects(self, query: Self) -> bool {
        (self.0 & query.0) != 0
    }
}

// 单个堆场/箱柜二级过滤条目（从 stockpile_filters.json 读取）
#[derive(Debug, Clone)]
pub struct StockpileFilterCategory {
    pub key: String,
    pub display_name: String,
    pub icon_path: Option<String>,
    pub filter_tag: String,
    pub mask: MaterialMask,
    pub extra_tag_ids: Vec<u16>,
}

impl StockpileFilterCategory {
    //一个过滤项内的全部标签必须同时满足，例如铜矿要求铜、矿石和资源。
    pub fn matches(&self, mask: MaterialMask, extra: &[u16]) -> bool {
        (self.mask.0 != 0 || !self.extra_tag_ids.is_empty())
            && mask.contains_all(self.mask)
            && self.extra_tag_ids.iter().all(|id| extra.contains(id))
    }
}

// 堆场/箱柜一级过滤大类
#[derive(Debug, Clone)]
pub struct StockpileFilterGroup {
    pub key: String,
    pub display_name: String,
    pub icon_path: Option<String>,
    pub filter_tag: String,
    pub categories: Vec<StockpileFilterCategory>,
}

// 全局材质标签词典与堆场/输入箱过滤目录
#[derive(Debug, Clone, Default)]
pub struct MaterialRegistry {
    core_bits: HashMap<String, u64>,
    extra_tag_ids: HashMap<String, u16>,
    extra_tag_names: Vec<String>,
    pub stockpile_groups: Vec<StockpileFilterGroup>,
    pub input_box_groups: Vec<StockpileFilterGroup>,
}

impl MaterialRegistry {
    //初始化 64 位高频材质映射并加载堆场与输入箱过滤表
    pub fn load(vfs: &ModVfs, registry: &ModRegistry) -> Self {
        let mut reg = Self::default();
        reg.register_core_bits();
        reg.stockpile_groups = load_filter_groups(vfs, registry, &mut reg, "stonehearth/ui/data/stockpile_filters.json");
        reg.input_box_groups = load_filter_groups(vfs, registry, &mut reg, "stonehearth/ui/data/input_box_filters.json");
        reg
    }

    //资源加载时匹配一次所有仓储分类，派工和途中复核只查询位掩码或输入箱序号。
    pub(crate) fn compile_storage_filters(&self, items: &mut [crate::defs::ResourceDef]) -> crate::error::Result<()> {
        let classes: Vec<_> = self.stockpile_groups.iter().flat_map(|group| &group.categories).take(63).collect();
        let inputs: Vec<_> = self.input_box_groups.iter().flat_map(|group| &group.categories).collect();
        if inputs.len() > u16::MAX as usize {
            return Err(crate::error::AssetError::Definition(lang::tr("assets.vanilla.enter_box_filter_directory_exceeding").into()));
        }
        for item in items {
            let meta = &mut item.meta;
            let matches = |cat: &StockpileFilterCategory| cat.matches(meta.material_mask, &meta.extra_tags);
            let mut bits = 0u64;
            for (idx, cat) in classes.iter().enumerate() {
                if matches(cat) { bits |= 1u64 << idx; }
            }
            if bits == 0 && !classes.is_empty() { bits = 1u64 << classes.len(); }
            meta.stockpile_mask = bits;
            meta.input_filters = inputs.iter().enumerate()
                .filter_map(|(idx, cat)| matches(cat).then_some(idx as u16)).collect();
        }
        Ok(())
    }

    //输入箱在界面分组显示，存档与联机仍按原目录的连续序号选择。
    pub fn input_box_filter(&self, index: u16) -> Option<&StockpileFilterCategory> {
        let mut offset = index as usize;
        for group in &self.input_box_groups {
            if let Some(cat) = group.categories.get(offset) { return Some(cat); }
            offset -= group.categories.len();
        }
        None
    }

    fn register_core_bits(&mut self) {
        let pairs: [(&str, u64); 64] = [
            ("wood", MaterialMask::WOOD),
            ("stone", MaterialMask::STONE),
            ("clay", MaterialMask::CLAY),
            ("clay_brick", MaterialMask::CLAY_BRICK),
            ("resource", MaterialMask::RESOURCE),
            ("fiber", MaterialMask::FIBER),
            ("thread", MaterialMask::THREAD),
            ("cloth", MaterialMask::CLOTH),
            ("leather", MaterialMask::LEATHER),
            ("pelt", MaterialMask::PELT),
            ("ore", MaterialMask::ORE),
            ("copper", MaterialMask::COPPER),
            ("tin", MaterialMask::TIN),
            ("bronze", MaterialMask::BRONZE),
            ("iron", MaterialMask::IRON),
            ("steel", MaterialMask::STEEL),
            ("silver", MaterialMask::SILVER),
            ("gold", MaterialMask::GOLD),
            ("coal", MaterialMask::COAL),
            ("ingot", MaterialMask::INGOT),
            ("herb", MaterialMask::HERB),
            ("healing_item", MaterialMask::HEALING_ITEM),
            ("food", MaterialMask::FOOD),
            ("food_container", MaterialMask::FOOD_CONTAINER),
            ("raw_food", MaterialMask::RAW_FOOD),
            ("prepared_food", MaterialMask::PREPARED_FOOD),
            ("vegetarian", MaterialMask::VEGETARIAN),
            ("meat", MaterialMask::MEAT),
            ("animal_feed", MaterialMask::ANIMAL_FEED),
            ("seed", MaterialMask::SEED),
            ("furniture", MaterialMask::FURNITURE),
            ("decoration", MaterialMask::DECORATION),
            ("construction", MaterialMask::CONSTRUCTION),
            ("portal", MaterialMask::PORTAL),
            ("light_source", MaterialMask::LIGHT_SOURCE),
            ("storage", MaterialMask::STORAGE),
            ("tool", MaterialMask::TOOL),
            ("talisman", MaterialMask::TALISMAN),
            ("weapon", MaterialMask::WEAPON),
            ("melee_weapon", MaterialMask::MELEE_WEAPON),
            ("ranged_weapon", MaterialMask::RANGED_WEAPON),
            ("armor", MaterialMask::ARMOR),
            ("shield", MaterialMask::SHIELD),
            ("wealth", MaterialMask::WEALTH),
            ("trophy", MaterialMask::TROPHY),
            ("gizmo", MaterialMask::GIZMO),
            ("stockpile_wood", MaterialMask::STOCKPILE_WOOD),
            ("stockpile_stone", MaterialMask::STOCKPILE_STONE),
            ("stockpile_clay", MaterialMask::STOCKPILE_CLAY),
            ("stockpile_ore", MaterialMask::STOCKPILE_ORE),
            ("stockpile_plant", MaterialMask::STOCKPILE_PLANT),
            ("stockpile_animal_part", MaterialMask::STOCKPILE_ANIMAL_PART),
            ("stockpile_equipment", MaterialMask::STOCKPILE_EQUIPMENT),
            ("stockpile_furniture", MaterialMask::STOCKPILE_FURNITURE),
            ("stockpile_decoration", MaterialMask::STOCKPILE_DECORATION),
            ("stockpile_portal", MaterialMask::STOCKPILE_PORTAL),
            ("stockpile_consumable", MaterialMask::STOCKPILE_CONSUMABLE),
            ("stockpile_wealth", MaterialMask::STOCKPILE_WEALTH),
            ("refined", MaterialMask::REFINED),
            ("egg", MaterialMask::EGG),
            ("flour", MaterialMask::FLOUR),
            ("sugar", MaterialMask::SUGAR),
            ("gear", MaterialMask::GEAR),
            ("dirt", MaterialMask::DIRT),
        ];
        for (name, bit) in pairs {
            self.core_bits.insert(name.to_string(), bit);
        }
    }

    // 解析材质表达式（如 "wood resource" 或 ["wood", "resource"]）为掩码与扩展标签列表
    pub fn compile_tags<'a>(&mut self, tags: impl IntoIterator<Item = &'a str>) -> (MaterialMask, Vec<u16>) {
        let mut mask = 0u64;
        let mut extras = Vec::new();
        for raw in tags {
            for tok in raw.split_whitespace() {
                let low = tok.trim().to_ascii_lowercase();
                if low.is_empty() {
                    continue;
                }
                if let Some(&bit) = self.core_bits.get(&low) {
                    mask |= bit;
                } else {
                    let tid = self.intern_extra(&low);
                    if !extras.contains(&tid) {
                        extras.push(tid);
                    }
                }
            }
        }
        (MaterialMask(mask), extras)
    }

    //未知标签表示没有物品能够满足整条配方条件，不能静默丢弃。
    pub fn query_mask(&self, expr: &str) -> Option<(MaterialMask, Vec<u16>)> {
        let mut mask = 0u64;
        let mut extras = Vec::new();
        for tok in expr.split_whitespace() {
            let low = tok.to_ascii_lowercase();
            if let Some(&bit) = self.core_bits.get(&low) {
                mask |= bit;
            } else {
                extras.push(*self.extra_tag_ids.get(&low)?);
            }
        }
        (mask != 0 || !extras.is_empty()).then_some((MaterialMask(mask), extras))
    }

    pub fn intern_extra(&mut self, tag: &str) -> u16 {
        let low = tag.to_ascii_lowercase();
        if let Some(&id) = self.extra_tag_ids.get(&low) {
            return id;
        }
        let id = self.extra_tag_names.len() as u16;
        self.extra_tag_ids.insert(low.clone(), id);
        self.extra_tag_names.push(low);
        id
    }
}

//按资源表的序号和原图组织分组，保留输入箱的大类图标。
pub(crate) fn load_filter_groups(
    vfs: &ModVfs,
    registry: &ModRegistry,
    mat_reg: &mut MaterialRegistry,
    uri: &str,
) -> Vec<StockpileFilterGroup> {
    let Ok(doc) = registry.load_merged_json(vfs, uri) else {
        return Vec::new();
    };
    let Some(map) = doc.get("stockpile").and_then(|v| v.as_object()) else {
        return Vec::new();
    };
    let mut groups: Vec<(i32, StockpileFilterGroup)> = Vec::new();
    for (gkey, gval) in map {
        let ord = gval.get("ordinal").and_then(|v| v.as_i64()).unwrap_or(99) as i32;
        let raw_name = gval.get("display_name").and_then(|v| v.as_str()).unwrap_or(gkey);
        let icon_path = gval.get("icon").and_then(Value::as_str)
            .and_then(|s| registry.resolve_uri(s, uri).ok()).filter(|p| vfs.contains_file(p));
        let filter_tag = gval.get("filter").and_then(|v| v.as_str()).unwrap_or(gkey).to_string();
        let mut cats: Vec<(i32, StockpileFilterCategory)> = Vec::new();
        if let Some(cmap) = gval.get("categories").and_then(|v| v.as_object()) {
            for (ckey, cval) in cmap {
                cats.push(parse_filter_cat(vfs, registry, mat_reg, ckey, cval, uri));
            }
        }
        cats.sort_by_key(|(o, _)| *o);
        groups.push((
            ord,
            StockpileFilterGroup {
                key: gkey.clone(),
                display_name: resolve_text(raw_name),
                icon_path,
                filter_tag,
                categories: cats.into_iter().map(|(_, c)| c).collect(),
            },
        ));
    }
    groups.sort_by_key(|(o, _)| *o);
    groups.into_iter().map(|(_, g)| g).collect()
}

//二级过滤按小数序号排序，组内通用项排在具体品种前。
fn parse_filter_cat(
    vfs: &ModVfs,
    registry: &ModRegistry,
    mat_reg: &mut MaterialRegistry,
    ckey: &str,
    cval: &Value,
    base_uri: &str,
) -> (i32, StockpileFilterCategory) {
    let ord = (cval.get("ordinal").and_then(|v| v.as_f64()).unwrap_or(99.0) * 100.0) as i32;
    let raw_name = cval.get("display_name").and_then(|v| v.as_str()).unwrap_or(ckey);
    let filter_tag = cval.get("filter").and_then(|v| v.as_str()).unwrap_or(ckey).to_string();
    let icon_path = cval
        .get("icon")
        .and_then(|v| v.as_str())
        .and_then(|s| registry.resolve_uri(s, base_uri).ok())
        .filter(|p| vfs.contains_file(p));
    let (mask, extras) = mat_reg.compile_tags([filter_tag.as_str()]);
    (
        ord,
        StockpileFilterCategory {
            key: ckey.to_string(),
            display_name: resolve_text(raw_name),
            icon_path,
            filter_tag,
            mask,
            extra_tag_ids: extras,
        },
    )
}

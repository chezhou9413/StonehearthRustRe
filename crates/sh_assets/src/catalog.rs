use crate::i18n as lang;
use std::collections::HashMap;

use glam::{IVec3, Vec3};

use crate::defs::{ResourceCatalog, ResourceId};

//家具、门窗、围栏与装饰物件分类（用于放置目录筛选）
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CatalogCategory {
    Bed,
    ChairTable,
    DoorWindow,
    Light,
    Storage,
    Fence,
    Workshop,
    Decor,
}

impl CatalogCategory {
    pub const ALL: [CatalogCategory; 8] = [
        CatalogCategory::Bed,
        CatalogCategory::ChairTable,
        CatalogCategory::DoorWindow,
        CatalogCategory::Light,
        CatalogCategory::Storage,
        CatalogCategory::Fence,
        CatalogCategory::Workshop,
        CatalogCategory::Decor,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CatalogCategory::Bed => lang::tr("assets.catalog.bed"),
            CatalogCategory::ChairTable => lang::tr("assets.catalog.table_chairs"),
            CatalogCategory::DoorWindow => lang::tr("assets.catalog.doors_windows"),
            CatalogCategory::Light => lang::tr("assets.catalog.lighting"),
            CatalogCategory::Storage => lang::tr("assets.catalog.box"),
            CatalogCategory::Fence => lang::tr("assets.catalog.fence"),
            CatalogCategory::Workshop => lang::tr("assets.catalog.workshops"),
            CatalogCategory::Decor => lang::tr("assets.catalog.decorations"),
        }
    }
}

//单个可放置家具/建筑配件的动态元数据
#[derive(Debug, Clone)]
pub struct CatalogEntry {
    pub resource_id: Option<ResourceId>,
    pub uri: String,
    pub display_name: String,
    pub category: CatalogCategory,
    pub qb_path: String,
    pub icon_path: Option<String>,
    pub scale: f32,
    pub model_origin: Vec3,
    pub model_yaw: f32,
    pub is_chair: bool,
    pub is_portal: bool,
    pub is_wall_mounted: bool,
    pub blocks_walk: bool,
    pub footprint_xz: IVec3,
}

// 从统一物品目录筛选出的可放置家具/门窗/容器/工坊列表
#[derive(Debug, Default)]
pub struct EntityCatalog {
    pub entries: Vec<CatalogEntry>,
    uri_to_index: HashMap<String, usize>,
}

impl EntityCatalog {
    //复用已合并的物品表构建可放置目录。
    pub fn from_resources(resources: &ResourceCatalog) -> Self {
        let mut entries = Vec::new();
        for def in &resources.items {
            let Some(furn) = &def.meta.furniture else {
                continue;
            };
            let cat = classify_category(&def.uri, &def.meta.raw_category, furn);
            //骨架按模型局部坐标减去挂点，先反向换算，避免磨坊、陶轮转向时偏出占地。
            let mut model_origin = furn.model_origin;
            if furn.workshop.as_ref().is_some_and(|w| w.animation_table.is_some()) {
                model_origin = glam::Quat::from_rotation_y(-furn.model_yaw) * model_origin;
            }
            entries.push(CatalogEntry {
                resource_id: Some(def.id),
                uri: def.uri.clone(),
                display_name: def.display_name.clone(),
                category: cat,
                qb_path: furn.placed_qb.clone(),
                icon_path: def.icon_path.clone(),
                scale: def.scale,
                model_origin,
                model_yaw: furn.model_yaw,
                is_chair: furn.is_chair,
                is_portal: furn.is_portal,
                is_wall_mounted: furn.placeable_on_walls && !furn.placeable_on_ground,
                blocks_walk: furn.blocks_walk,
                footprint_xz: furn.footprint,
            });
        }

        entries.sort_by(|a, b| {
            a.category
                .cmp(&b.category)
                .then_with(|| a.display_name.cmp(&b.display_name))
        });

        let mut uri_to_index = HashMap::with_capacity(entries.len());
        for (idx, e) in entries.iter().enumerate() {
            uri_to_index.insert(e.uri.clone(), idx);
        }

        Self {
            entries,
            uri_to_index,
        }
    }

    pub fn get(&self, uri: &str) -> Option<&CatalogEntry> {
        self.uri_to_index.get(uri).map(|&i| &self.entries[i])
    }
}

fn classify_category(
    alias: &str,
    cat_str: &str,
    furn: &crate::vanilla::items::FurnitureSpec,
) -> CatalogCategory {
    let lower = format!("{alias} {cat_str}").to_ascii_lowercase();
    if furn.workshop.is_some() || cat_str == "workshops" {
        CatalogCategory::Workshop
    } else if lower.contains("fence") || lower.contains("gate") || lower.contains("portcullis") {
        CatalogCategory::Fence
    } else if furn.is_portal || cat_str == "door" || cat_str == "window" {
        CatalogCategory::DoorWindow
    } else if furn.is_bed {
        CatalogCategory::Bed
    } else if furn.is_chair || furn.is_table {
        CatalogCategory::ChairTable
    } else if lower.contains("lantern")
        || lower.contains("lamp")
        || lower.contains("candle")
        || lower.contains("brazier")
        || lower.contains("firepit")
    {
        CatalogCategory::Light
    } else if lower.contains("chest")
        || lower.contains("crate")
        || lower.contains("dresser")
        || lower.contains("shelf")
        || lower.contains("bin")
        || lower.contains("storage")
        || cat_str == "storage"
    {
        CatalogCategory::Storage
    } else {
        CatalogCategory::Decor
    }
}

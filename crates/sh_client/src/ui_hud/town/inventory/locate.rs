use sh_assets::i18n as lang;
use crate::ui::{SelectedTarget, UiActions, UiState};
use egui::{Id, Ui};
use glam::Vec3;
use sh_sim::ResourceId;
use sh_sim::storage::ItemQuality;
use sh_sim::town::FoodLocation;

//标记可定位的本城货源实体，供再次点击时稳定轮换。
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) enum LocateEntity {
    Container(u32),
    StockpileZone(u32),
    Ground(u32),
}

//按仓柜、堆场和单件散货生成当前悬停物品的定位序列。
pub(super) fn targets(
    assets: &sh_assets::AssetDatabase, world: &sh_sim::GameWorld, owner: u8, line: &sh_sim::town::InventoryLine,
) -> Vec<LocateTarget> {
    let mut targets = Vec::new();
    for &(fi, units) in &line.containers {
        let f = &world.furniture[fi];
        let name = assets.catalog.get(&f.uri).map_or(f.uri.as_str(), |e| e.display_name.as_str());
        targets.push(LocateTarget {
            entity: LocateEntity::Container(f.id), selected: SelectedTarget::Furniture(f.id),
            soonest: line.first_food == Some(FoodLocation::Container(f.id)),
            pos: f.pos, units, label: format!("{name} ({}, {})", f.cell.x, f.cell.z),
        });
    }
    let mut zones = std::collections::HashMap::new();
    let soonest = |id| line.first_food == Some(FoodLocation::Ground(id));
    for &index in &line.drops {
        let d = &world.dropped_items[index];
        if let Some(slot) = d.stored_slot.and_then(|i| world.stockpile_slots.get(i)) {
            let entry = zones.entry(slot.zone_id).or_insert((0, d));
            entry.0 += 1;
            if (!soonest(d.id), d.id) < (!soonest(entry.1.id), entry.1.id) { entry.1 = d; }
        } else {
            targets.push(LocateTarget {
                entity: LocateEntity::Ground(d.id), selected: SelectedTarget::DroppedItem(d.id),
                soonest: soonest(d.id),
                pos: d.pos, units: 1, label: lang::trf("ui.hud.ground_bulk", &[format_args!("{}", d.cell.x), format_args!("{}", d.cell.z)]),
            });
        }
    }
    for z in world.stockpile_zones.iter().filter(|z| z.owner == owner) {
        if let Some(&(units, d)) = zones.get(&z.id) {
            targets.push(LocateTarget {
                entity: LocateEntity::StockpileZone(z.id), selected: SelectedTarget::DroppedItem(d.id),
                soonest: soonest(d.id),
                pos: d.pos, units, label: z.name.clone(),
            });
        }
    }
    targets.sort_unstable_by_key(|target| (!target.soonest, target.entity));
    targets
}

//点击物品后用于镜头定位与世界选中的单个本城货源。
#[derive(Clone, Debug)]
pub(super) struct LocateTarget {
    pub entity: LocateEntity,
    pub selected: SelectedTarget,
    pub pos: Vec3,
    pub units: u32,
    pub soonest: bool,
    pub label: String,
}

//记录最近一次从库存定位的物品与货源，再次操作时切到下一处。
#[derive(Clone, Copy, PartialEq, Eq)]
struct LocateCursor {
    owner: u8,
    kind: ResourceId,
    quality: ItemQuality,
    last_entity: LocateEntity,
}

//只保留最后一次定位，切换城镇或物品后从第一处开始。
fn cursor_id() -> Id {
    Id::new("town_inventory_locate_cursor")
}

//读取当前物品在轮换序列中的上一次定位下标。
pub(super) fn current_locate_index(
    ui: &Ui,
    owner: u8,
    kind: ResourceId,
    quality: ItemQuality,
    targets: &[LocateTarget],
) -> Option<usize> {
    let cursor = ui.data(|d| d.get_temp::<LocateCursor>(cursor_id()))?;
    if cursor.owner != owner || cursor.kind != kind || cursor.quality != quality {
        return None;
    }
    targets.iter().position(|t| t.entity == cursor.last_entity)
}

//按轮换游标选择下一个本城可领货源，并同步镜头和选中状态。
pub(super) fn locate_next(
    ui: &Ui,
    owner: u8,
    kind: ResourceId,
    quality: ItemQuality,
    targets: &[LocateTarget],
    state: &mut UiState,
    actions: &mut UiActions,
) {
    if targets.is_empty() {
        return;
    }
    let next_idx = current_locate_index(ui, owner, kind, quality, targets)
        .map_or(0, |idx| (idx + 1) % targets.len());
    let target = &targets[next_idx];
    ui.data_mut(|d| {
        d.insert_temp(
            cursor_id(),
            LocateCursor {
                owner,
                kind,
                quality,
                last_entity: target.entity,
            },
        );
    });
    actions.focus_pos = Some(target.pos);
    actions.select_target = Some(target.selected);
    if matches!(target.entity, LocateEntity::Container(_)) {
        state.stockpile_contents = true;
    }
    actions.small_click = true;
}

use sh_assets::i18n as lang;
use std::collections::{BTreeMap, HashSet};

use sh_sim::{ConstructionPhase, ConstructionSite, GameWorld};

//显示地基清理各类别处理进度及状态说明。
pub(super) fn hint(ui: &mut egui::Ui, world: &GameWorld, site: &ConstructionSite) {
    let mut counts: BTreeMap<&'static str, (u32, u32)> = BTreeMap::new();
    for (_, kind, worker) in world.site_ground_targets(site) {
        let entry = counts.entry(kind).or_default();
        if worker.is_some() {
            entry.0 += 1;
        } else {
            entry.1 += 1;
        }
    }

    ui.strong(lang::tr("ui.build_designer.base_cleaning"));
    if counts.is_empty() {
        ui.label(if site.phase == ConstructionPhase::Paused { lang::tr("ui.build_designer.targets_pending_clearance_have_processed") }
            else { lang::tr("ui.build_designer.clean_up_complete_waiting_next") });
    } else {
        for (kind, (active, pending)) in &counts {
            ui.label(lang::trf("ui.build_designer.appointment_made_unscheduled", &[format_args!("{kind}"), format_args!("{active}"), format_args!("{pending}")]));
        }
    }

    if site.phase == ConstructionPhase::Paused {
        ui.weak(lang::tr("ui.build_designer.still_click_location_during_stoppage"));
    } else if !counts.is_empty() {
        ui.weak(lang::tr("ui.build_designer.click_status_bar_rotate_cleanup"));
    }
}

//按坐标去重后的顺序轮换定位下一个地基清理目标。
pub(super) fn next(
    ctx: &egui::Context,
    world: &GameWorld,
    site: &ConstructionSite,
) -> Option<(glam::Vec3, String)> {
    let mut seen = HashSet::new();
    let targets: Vec<_> = world
        .site_ground_targets(site)
        .filter(|(cell, _, _)| seen.insert(*cell))
        .collect();
    if targets.is_empty() {
        return None;
    }

    let key = egui::Id::new((world.world_seed, site.owner, site.id, "ground_cycle"));
    let last = ctx.data(|d| d.get_temp::<glam::IVec3>(key));
    let idx = last
        .and_then(|prev| targets.iter().position(|(cell, _, _)| *cell == prev))
        .map_or(0, |pos| (pos + 1) % targets.len());

    let (cell, kind, worker) = targets[idx];
    ctx.data_mut(|d| d.insert_temp(key, cell));

    let pos = cell.as_vec3() + glam::Vec3::splat(0.5);
    let label = format!(
        "{kind} {} / {} · {}",
        idx + 1,
        targets.len(),
        worker_label(world, worker)
    );
    Some((pos, label))
}

//解析已预约工人的显示名称，缺失时给出状态说明。
fn worker_label(world: &GameWorld, worker: Option<u32>) -> &str {
    match worker {
        Some(id) => match world.citizens.iter().find(|c| c.id == id) {
            Some(c) => &c.name,
            None => lang::tr("ui.build_designer.appointment_made"),
        },
        None => lang::tr("ui.build_designer.unscheduled"),
    }
}

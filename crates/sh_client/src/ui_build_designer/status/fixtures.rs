use sh_assets::i18n as lang;
use std::collections::BTreeMap;

use sh_sim::storage::ItemQuality;
use sh_sim::{ConstructionSite, GameWorld};

const MAX_DELIVERED_GROUPS: usize = 6;

//展示原图中无法落位的家具及局部坐标，便于回到原图检查。
pub(super) fn conflicts(ui: &mut egui::Ui, world: &GameWorld, bp: &sh_assets::building_template::CompiledBlueprint) {
    let indices = &bp.meta.fixture_conflicts;
    ui.label(lang::trf("ui.build_designer.fixture_conflicts", &[format_args!("{}", indices.len())]));
    for &i in indices.iter().take(8) {
        let f = &bp.fixtures[i];
        ui.label(format!("{} · {}", fixture_name(world, &f.uri), f.local_pos));
    }
    if indices.len() > 8 { ui.label("…"); }
}

//显示施工配件各阶段统计、现场已交付分组明细及单击轮看指引。
pub(super) fn summary(ui: &mut egui::Ui, world: &GameWorld, site: &ConstructionSite) {
    if site.fixtures.is_empty() {
        return;
    }

    let (mut placed, mut delivered, mut on_way, mut pending) = (0u32, 0u32, 0u32, 0u32);
    let mut groups = BTreeMap::new();

    for (idx, f) in site.fixtures.iter().enumerate() {
        if f.placed {
            placed += 1;
        } else if f.delivered_to_site() {
            delivered += 1;
            let (quality, maker) = match f.delivered {
                Some(item) => (item.quality, item.maker),
                None => (ItemQuality::Normal, None),
            };
            let key = (world.fixture_group(&f.uri), quality, maker);
            *groups.entry(key).or_insert(0u32) += 1;
        } else if world.fixture_on_way(site.id, idx, f) {
            on_way += 1;
        } else {
            pending += 1;
        }
    }

    ui.separator();
    ui.label(lang::trf("ui.build_designer.installed_items_we_ll_ready", &[format_args!("{placed}"), format_args!("{delivered}")]));
    ui.label(lang::trf("ui.build_designer.organisation_items_received_items", &[format_args!("{on_way}"), format_args!("{pending}")]));

    if !groups.is_empty() {
        ui.strong(lang::tr("ui.build_designer.field_fittings"));
        for (&(uri, quality, maker), count) in groups.iter().take(MAX_DELIVERED_GROUPS) {
            let name = fixture_name(world, uri);
            let desc = crate::ui_hud::item::description(quality, world.maker_name(maker));
            ui.label(format!("{name} ×{count} · {desc}"));
        }
        if groups.len() > MAX_DELIVERED_GROUPS {
            ui.small(lang::trf("ui.build_designer.rest_group", &[format_args!("{}", groups.len() - MAX_DELIVERED_GROUPS)]));
        }
    }

    if delivered + on_way > 0 {
        ui.weak(lang::tr("ui.build_designer.click_status_bar_rotate_site"));
    }
}

//按图纸顺序轮换定位下一件未安装的已到场或送货中配件。
pub(super) fn next(
    ctx: &egui::Context,
    world: &GameWorld,
    site: &ConstructionSite,
) -> Option<glam::Vec3> {
    let len = site.fixtures.len();
    if len == 0 {
        return None;
    }

    let key = egui::Id::new((world.world_seed, site.owner, site.id, "delivery_cycle"));
    let last = ctx.data(|d| d.get_temp::<usize>(key));
    let start = last.map_or(0, |prev| (prev + 1) % len);
    for idx in (start..len).chain(0..start) {
        if let Some(pos) = target_pos(world, site, idx) {
            ctx.data_mut(|d| d.insert_temp(key, idx));
            return Some(pos);
        }
    }
    None
}

//查询配件显示名称，未登记时保留原标识。
fn fixture_name<'a>(world: &'a GameWorld, uri: &'a str) -> &'a str {
    match world.resources.find(uri) {
        Some(id) => &world.resources.get(id).display_name,
        None => uri,
    }
}

//计算未安装配件的现场中心或送货工人位置。
fn target_pos(world: &GameWorld, site: &ConstructionSite, idx: usize) -> Option<glam::Vec3> {
    let f = site.fixtures.get(idx)?;
    if f.placed {
        return None;
    }
    if f.delivered_to_site() {
        return Some(f.cell.as_vec3() + glam::Vec3::splat(0.5));
    }
    world.fixture_carrier(site.id, idx, f).map(|worker| worker.pos)
}

use super::{FurniturePreview, RunningState, ToolMode};
use crate::map_marks::{MapMarks, Paint};
use glam::{IVec2, IVec3, Vec3};
use sh_assets::i18n as lang;
use sh_sim::installation::{DeliveryPreview, StockSelection};

//灯具停在同一格时复用照明范围。工人和库存会变化，寻路结果只在短时间内复用。
pub(super) struct Preview {
    uri: String,
    cell: IVec3,
    yaw: f32,
    revision: u64,
    pub(super) marks: MapMarks,
    route: Option<(u64, Option<StockSelection>, Option<u32>, DeliveryPreview)>,
}

impl Preview {
    //拖动连续摆放时显示指针端的灯。
    pub(super) fn matches(&self, p: &FurniturePreview) -> bool {
        p.problem.is_none() && self.uri == p.uri && self.cell == p.extra.last().copied().unwrap_or(p.cell) && self.yaw == p.yaw
    }
}

//与居民的照明判定共用光源、视线和眼高，沿同一地面合并相邻的亮格。
fn coverage(world: &sh_sim::GameWorld, cell: IVec3, offset: Vec3, radius: f32) -> MapMarks {
    let terrain = &world.terrain;
    let light = cell.as_vec3() + Vec3::splat(0.5) + offset;
    let reach = IVec3::splat(sh_sim::GameWorld::LAMP_REACH);
    let lo = (cell - reach).max(IVec3::ZERO);
    let hi = (cell + reach + IVec3::ONE).min(IVec3::new(terrain.size_x(), terrain.size_y(), terrain.size_z()));
    let mut marks = MapMarks::default();
    let paint = Paint::new([255, 193, 75], 53, 0, 0.0);
    for z in lo.z..hi.z {
        let mut run = None;
        for x in lo.x..=hi.x {
            let y = if x == hi.x { None } else {
                //从灯脚向下找落地面，再检查较高的楼梯或坡地，墙后的暗格不着色。
                (lo.y..=cell.y.min(hi.y - 1)).rev().chain(cell.y + 1..hi.y).find(|&y| {
                    terrain.is_walkable(x, y, z) && world.illuminated(IVec3::new(x, y, z), false, light, radius)
                })
            };
            if let Some((start, floor)) = run {
                if y == Some(floor) { continue; }
                marks.ground(IVec2::new(start, z), IVec2::new(x - 1, z), floor as f32 + 0.045, 0, paint);
            }
            run = y.map(|h| (x, h));
        }
    }
    marks
}

//放置限制仍由原预览处理，暂时无法送达时允许先下单再架梯。
pub(super) fn update(state: &mut RunningState, f: &FurniturePreview, draft: bool) -> Option<(String, bool)> {
    if f.problem.is_some() { return None; }
    let world = &state.world;
    let kind = world.resources.find(&f.uri)?;
    let lamp = world.resources.get(kind).meta.lamp.as_ref().filter(|l| !l.is_firepit)?;
    let cell = f.extra.last().copied().unwrap_or(f.cell);
    let revision = world.terrain.nav_revision;
    if !state.lamp_preview.as_ref().is_some_and(|p| p.matches(f) && p.revision == revision) {
        state.lamp_preview = Some(Preview {
            uri: f.uri.clone(), cell, yaw: f.yaw, revision, route: None,
            marks: coverage(world, cell, lamp.light_origin, lamp.light_radius),
        });
    }
    let preview = state.lamp_preview.as_mut()?;
    let mut text = lang::trf("client.app.lamp_radius", &[format_args!("{:.1}", lamp.light_radius)]);
    let selected = state.ui_state.selected_furniture_source;
    if draft || state.tool == ToolMode::PlaceFurniture && state.ui_state.dev_god_mode && selected.is_none() {
        return Some((text, false));
    }
    let moving = match state.tool { ToolMode::MoveFurniture(id) => Some(id), _ => None };
    let stamp = world.tick_count / 10;
    let access = match preview.route {
        Some((t, s, m, result)) if (t, s, m) == (stamp, selected, moving) => result,
        _ => {
            let owner = state.remote_client.as_ref().map_or(0, |r| r.local_player_id);
            let result = world.preview_delivery(owner, kind, cell, f.yaw, selected, moving)?;
            preview.route = Some((stamp, selected, moving, result));
            result
        }
    };
    text.push_str(" · ");
    text.push_str(lang::tr(if access.reachable { "client.app.lamp_reachable" } else { "client.app.lamp_blocked" }));
    if access.missing {
        text.push_str(" · ");
        text.push_str(lang::tr("client.app.lamp_shortage"));
    }
    Some((text, access.missing || !access.reachable))
}

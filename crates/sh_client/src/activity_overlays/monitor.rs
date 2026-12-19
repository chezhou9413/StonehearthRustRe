use std::collections::HashMap;
use std::time::{Duration, Instant};

use sh_assets::AssetDatabase;
use sh_sim::{ConstructionPhase, ConstructionSite, GameWorld};

use crate::audio::AudioEngine;
use crate::map_marks::MapMarks;

//同一工地只有一个图标，断路时优先显示受阻区域。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Notice {
    Material,
    Blocked,
}

//清障、搬离散件、开挖和实际施工进度均可重置受阻计时，领料和换班不影响进度。
#[derive(Clone, Copy, PartialEq, Eq)]
struct Progress {
    phase: ConstructionPhase,
    remaining: u32,
    volume: usize,
    clearing: usize,
    clearance: usize,
    installed: usize,
    supports: (usize, usize),
}

//保留受阻格的外轮廓，视角移动时无需重新分析相邻格。
struct Observation {
    progress: Progress,
    since: Instant,
    seen: Instant,
    material: bool,
    blocked: bool,
    cells: Vec<glam::IVec3>,
    shell: MapMarks,
}

//只跟踪当前世界的在建工地，换图时与场景索引一同释放。
#[derive(Default)]
pub(crate) struct BuildingAlerts {
    last: Option<Instant>,
    sites: HashMap<u32, Observation>,
}

//拆房只监测撤离，等待碎块消散时及时移除旧提醒。
fn monitored(site: &ConstructionSite) -> bool {
    matches!(site.phase, ConstructionPhase::Clearing | ConstructionPhase::Building
        | ConstructionPhase::PlacingFixtures | ConstructionPhase::TeardownScaffolding)
        || site.phase == ConstructionPhase::Demolishing && !site.debris_settling()
}

impl BuildingAlerts {
    //按现实时间合并库存更新，同一城镇的所有工地共用本轮物资快照。
    pub fn update(&mut self, world: &GameWorld, assets: &AssetDatabase, now: Instant, audio: &AudioEngine) {
        if self.last.is_some_and(|last| now.duration_since(last) < Duration::from_millis(500)) { return; }
        self.last = Some(now);
        let delay = Duration::from_secs(u64::from(assets.building_monitor.blocked_seconds.get()));
        let mut inventory = HashMap::new();
        for site in world.unfinished_buildings().filter(|s| monitored(s)) {
            let clearing = site.phase == ConstructionPhase::Clearing;
            //清障和撤离阶段不检查砌筑缺料，避免未来建材缺口盖住当前受阻提示。
            let supply = (!clearing && !site.phase.evacuating()).then(|| world.site_materials(site));
            let unpaid = supply.as_ref().map(|s| s.unpaid()).unwrap_or_default();
            let missing = !site.free_build && unpaid.iter().any(|&n| n > 0) && {
                let stock = inventory.entry(site.owner).or_insert_with(|| world.building_material_presence(site.owner));
                unpaid.iter().zip(stock.iter()).any(|(&n, &present)| n > 0 && !present)
            };
            let progress = Progress {
                phase: site.phase,
                remaining: supply.map_or(0, |s| s.remaining.iter().sum()),
                volume: site.voxels.len(),
                clearing: site.clear_nodes.len() + site.excavation.iter().filter(|c| !c.done).count(),
                clearance: if clearing { world.clearance_count(site) } else { 0 },
                installed: site.placed_fixture_count(),
                supports: site.active_support_counts(),
            };
            let record = self.sites.entry(site.id).or_insert_with(|| Observation {
                progress, since: now, seen: now, material: false,
                blocked: false, cells: Vec::new(), shell: MapMarks::default(),
            });
            record.seen = now;
            if record.progress != progress || site.unreachable_cells.is_empty() {
                record.since = now;
                record.progress = progress;
            }
            let stalled = !site.unreachable_cells.is_empty() && now.duration_since(record.since) >= delay;
            if site.owner == world.viewer {
                if stalled && !record.blocked {
                    audio.building_notice(Notice::Blocked, site.center_world());
                } else if missing && !record.material && !stalled {
                    audio.building_notice(Notice::Material, site.center_world());
                }
            }
            record.material = missing;
            if stalled && (!record.blocked || record.cells != site.unreachable_cells) {
                record.cells.clone_from(&site.unreachable_cells);
                record.shell = MapMarks::blocked_site(&record.cells);
            } else if !stalled && record.blocked {
                record.cells.clear();
                record.shell = MapMarks::default();
            }
            record.blocked = stalled;
        }
        self.sites.retain(|_, record| record.seen == now);
    }

    //每帧按当前工地位置投影，断路恢复后仍缺料的工地保留无声标记。
    pub fn visible<'a>(&'a self, world: &'a GameWorld) -> impl Iterator<Item = (&'a ConstructionSite, Notice)> + 'a {
        world.unfinished_buildings().filter(|s| monitored(s)).filter_map(|site| {
            let record = self.sites.get(&site.id)?;
            if record.blocked && !site.unreachable_cells.is_empty() {
                Some((site, Notice::Blocked))
            } else {
                record.material.then_some((site, Notice::Material))
            }
        })
    }

    //已警示的工地始终显示受阻面，尚未到提醒时间的工地仍可手动选中检查。
    pub fn mark(&self, marks: &mut MapMarks, site: &ConstructionSite, now: Instant) -> bool {
        if !monitored(site) || site.unreachable_cells.is_empty() { return false; }
        let Some(record) = self.sites.get(&site.id).filter(|r| r.blocked) else { return false; };
        marks.flash_site(&record.shell, now.duration_since(record.since).as_secs_f32());
        true
    }
}

use sh_assets::i18n as lang;
use super::{Delivery, PlacementError};
use crate::{ConstructionPhase, GameWorld, ResourceId};
use sh_assets::vanilla::items::SiegeSlot;

//同一城镇各类机关的已用名额和职业提供的总名额。
#[derive(Default, Clone, Copy)]
pub struct SiegeSlots {
    turrets: (usize, usize),
    traps: (usize, usize),
    disposable_turrets: usize,
    disposable_traps: usize,
}

impl SiegeSlots {
    //普通机关使用在职居民提供的名额。
    pub fn counts(&self, turret: bool) -> (usize, usize) {
        if turret { self.turrets } else { self.traps }
    }

    //一次性机关独立统计，物品给出本城这一类别的上限。
    pub fn counts_for(&self, spec: SiegeSlot) -> (usize, usize) {
        let Some(limit) = spec.disposable_limit else { return self.counts(spec.is_turret) };
        (if spec.is_turret { self.disposable_turrets } else { self.disposable_traps }, limit)
    }

    //待安装的实物与已安装的实物各计一次。
    fn reserve(&mut self, turret: bool, disposable: bool) {
        if disposable {
            if turret { self.disposable_turrets += 1; } else { self.disposable_traps += 1; }
            return;
        }
        if turret { self.turrets.0 += 1; } else { self.traps.0 += 1; }
    }
}

impl GameWorld {
    //按在职居民登记名额，短暂昏迷不会清掉职业专长。
    pub fn siege_slots(&self, owner: u8) -> SiegeSlots {
        let mut slots = SiegeSlots::default();
        for c in &self.citizens {
            if c.owner != owner || c.working_for.is_some() || self.on_expedition(c) { continue; }
            let perks = self.job_benefits(c);
            slots.turrets.1 += usize::from(perks.turrets);
            slots.traps.1 += usize::from(perks.traps);
        }
        //搬迁开始时仍由原件占位。取走后原件销毁，改由在途订单占位。
        for f in &self.furniture {
            if f.owner == owner && (f.gizmo.is_some() || f.siege_is_turret) && !matches!(f.delivery, Delivery::Relocating(_)) {
                slots.reserve(f.siege_is_turret, f.gizmo.is_some_and(|g| g.disposable));
            }
        }
        //暂停保留原工序的预约。装好后交给家具计数，撤销或拆除释放未安装的部分。
        for site in self.unfinished_buildings() {
            if site.owner != owner || !matches!(site.work_phase(), ConstructionPhase::Clearing
                | ConstructionPhase::Building | ConstructionPhase::PlacingFixtures) { continue; }
            for f in &site.fixtures {
                if !f.placed && let Some(spec) = self.fixture_slot(&f.uri) {
                    slots.reserve(spec.is_turret, spec.disposable_limit.is_some());
                }
            }
        }
        slots
    }

    //建筑模板可以使用物品短键，按物品目录解析成同一放置类别。
    fn fixture_slot(&self, uri: &str) -> Option<SiegeSlot> {
        let id = self.resources.find(uri)?;
        self.resources.get(id).meta.siege_slot()
    }

    //开工前一次检查整张图纸，不占用草稿名额，也不在失败时留下部分工单。
    pub(crate) fn check_fixture_slots<'a>(&self, owner: u8, fixtures: impl Iterator<Item = &'a str>)
        -> Result<(), &'static str> {
        let mut slots = None;
        for spec in fixtures.filter_map(|uri| self.fixture_slot(uri)) {
            let slots = slots.get_or_insert_with(|| self.siege_slots(owner));
            let (used, max) = slots.counts_for(spec);
            if used >= max {
                return Err(match (spec.is_turret, spec.disposable_limit.is_some()) {
                    (true, true) => lang::tr("sim.installation.enough_one_time_cannons_please"),
                    (false, true) => lang::tr("sim.installation.enough_one_time_traps_please"),
                    (true, false) => lang::tr("sim.installation.please_reduce_number_cannons_drawings"),
                    (false, false) => lang::tr("sim.installation.number_traps_needed_construction_insufficient"),
                });
            }
            slots.reserve(spec.is_turret, spec.disposable_limit.is_some());
        }
        Ok(())
    }

    //本地预览和房主落单都按本城的当前名额判断，搬迁不占新名额。
    pub fn placement_limit(&self, owner: u8, kind: ResourceId) -> Option<PlacementError> {
        if self.golem_limit_reached(owner, kind) { return Some(PlacementError::GolemLimit); }
        let spec = self.resources.get(kind).meta.siege_slot()?;
        let (used, max) = self.siege_slots(owner).counts_for(spec);
        (used >= max).then_some(PlacementError::LimitReached)
    }
}

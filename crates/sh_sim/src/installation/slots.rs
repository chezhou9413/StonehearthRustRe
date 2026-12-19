use super::{Delivery, PlacementError};
use crate::{ConstructionPhase, GameWorld, ResourceId};

//同一城镇各类机关的已用名额和职业提供的总名额。
#[derive(Default, Clone, Copy)]
pub struct SiegeSlots {
    turrets: (usize, usize),
    traps: (usize, usize),
}

impl SiegeSlots {
    //同类成品无论型号、品质和来源都共用名额。
    pub fn counts(&self, turret: bool) -> (usize, usize) {
        if turret { self.turrets } else { self.traps }
    }

    //待安装的实物与已安装的实物各计一次。
    fn reserve(&mut self, turret: bool) {
        if turret { self.turrets.0 += 1; } else { self.traps.0 += 1; }
    }
}

impl GameWorld {
    //原版按在职居民登记名额，短暂昏迷不会清掉职业专长。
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
            if f.owner == owner && f.is_siege_gizmo() && !matches!(f.delivery, Delivery::Relocating(_)) {
                slots.reserve(f.siege_is_turret);
            }
        }
        //暂停保留原工序的预约。装好后交给家具计数，撤销或拆除释放未安装的部分。
        for site in self.unfinished_buildings() {
            if site.owner != owner || !matches!(site.work_phase(), ConstructionPhase::Clearing
                | ConstructionPhase::Building | ConstructionPhase::PlacingFixtures) { continue; }
            for f in &site.fixtures {
                if !f.placed && let Some(turret) = self.fixture_slot(&f.uri) { slots.reserve(turret); }
            }
        }
        if owner == 0 {
            for d in &self.defenses { slots.reserve(d.is_turret); }
        }
        slots
    }

    //建筑模板可以使用物品短键，按物品目录解析成同一放置类别。
    fn fixture_slot(&self, uri: &str) -> Option<bool> {
        let id = self.resources.find(uri)?;
        self.resources.get(id).meta.siege_gizmo.as_ref().map(|spec| spec.is_turret)
    }

    //开工前一次检查整张图纸，不占用草稿名额，也不在失败时留下部分工单。
    pub(crate) fn check_fixture_slots<'a>(&self, owner: u8, fixtures: impl Iterator<Item = &'a str>)
        -> Result<(), &'static str> {
        let mut needed = SiegeSlots::default();
        for turret in fixtures.filter_map(|uri| self.fixture_slot(uri)) { needed.reserve(turret); }
        if needed.turrets.0 == 0 && needed.traps.0 == 0 { return Ok(()); }
        let slots = self.siege_slots(owner);
        if needed.turrets.0 > slots.turrets.1.saturating_sub(slots.turrets.0) {
            return Err("建筑需要的炮台名额不足。请减少图纸中的炮台、收起现有炮台或增加工程师名额。");
        }
        if needed.traps.0 > slots.traps.1.saturating_sub(slots.traps.0) {
            return Err("建筑需要的陷阱名额不足。请减少陷阱、收起现有陷阱或增加工程师和捕兽者提供的名额。");
        }
        Ok(())
    }

    //本地预览和房主落单都按本城的当前名额判断，搬迁不占新名额。
    pub fn placement_limit(&self, owner: u8, kind: ResourceId) -> Option<PlacementError> {
        if self.golem_limit_reached(owner, kind) { return Some(PlacementError::GolemLimit); }
        let spec = self.resources.get(kind).meta.siege_gizmo.as_ref()?;
        let (used, max) = self.siege_slots(owner).counts(spec.is_turret);
        (used >= max).then_some(PlacementError::LimitReached)
    }
}

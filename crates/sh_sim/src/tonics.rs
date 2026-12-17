use sh_assets::vanilla::tonics::TonicKind;

use crate::buffs::BuffKind;
use crate::installation::StockSelection;
use crate::{Citizen, CitizenRace, GameWorld, ResourceCatalog, ResourceId, SimEvent};

//玩家可以从城镇概览、指定库存或已摆放的瓶子使用补剂。
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub enum TonicSource {
    Town,
    Stock(StockSelection),
    Placed(u32),
}

impl From<TonicKind> for BuffKind {
    //资源定义和居民状态分别使用物品用途与增益编号。
    fn from(kind: TonicKind) -> Self {
        match kind {
            TonicKind::Stamina => Self::StaminaTonic,
            TonicKind::Courage => Self::CourageTonic,
            TonicKind::Energy => Self::EnergyTonic,
            TonicKind::Strength => Self::StrengthTonic,
        }
    }
}

impl GameWorld {
    //待搬迁、正收起或随工地拆除的瓶子必须先解除预约。
    pub fn placed_tonic(&self, owner: u8, f: &crate::PlacedFurniture) -> Option<&sh_assets::vanilla::tonics::Tonic> {
        if !f.built || f.owner != owner || f.should_restock || f.reserved_by.is_some() { return None; }
        let tonic = self.resources.tonics().find(self.resources.find(&f.uri)?)?;
        (!self.fixture_relocating(f.id) && !self.dismantling_fixture(f)).then_some(tonic)
    }

    //概览允许使用未预约的普通账本库存，指定实物失效时不能改扣别处的药剂。
    fn consume_tonic(&mut self, owner: u8, item: ResourceId, source: TonicSource) -> bool {
        match source {
            TonicSource::Stock(selected) => return self.consume_selected_item(owner, item, selected),
            TonicSource::Placed(id) => {
                let Some(index) = self.furniture.iter().position(|f| f.id == id
                    && self.placed_tonic(owner, f).is_some_and(|t| t.item == item)) else { return false };
                self.remove_furniture_raw(index);
                self.ledger.mark_dirty();
                return true;
            }
            TonicSource::Town => {}
        }
        if self.take_owned_item(owner, item).is_some() { return true; }
        let Some((key, _)) = self.free_fixture_account(owner, item) else { return false };
        *self.reserve_entry(owner, &key) -= 1;
        self.ledger.mark_dirty();
        true
    }

    //房主按物品编号重新检查效果和归属。同类药剂刷新持续时间，不重复提高属性。
    pub(crate) fn use_town_tonic(&mut self, owner: u8, key: &str, source: TonicSource) {
        let Some(item) = self.resources.find(key) else { return };
        let Some(&tonic) = self.resources.tonics().find(item) else { return };
        let eligible = |c: &Citizen| c.owner == owner && c.race != CitizenRace::Construct;
        let success = self.citizens.iter().any(eligible) && self.consume_tonic(owner, item, source);
        self.events.push(SimEvent::TownTonicResult { owner, item, success });
        if !success { return; }
        let buff = BuffKind::from(tonic.kind);
        let duration = tonic.hours * crate::calendar::SIM_SECONDS_PER_HOUR;
        for i in 0..self.citizens.len() {
            if !eligible(&self.citizens[i]) { continue; }
            self.citizens[i].buffs.apply(buff, duration, 0);
            if buff == BuffKind::StaminaTonic { self.refresh_citizen_health(i); }
        }
        self.events.push(SimEvent::TonicUsed { pos: self.player_camp(owner), kind: tonic.kind as u8 });
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //升级和补剂失效时都按当前职业重新计算耐力。
    pub(crate) fn refresh_citizen_health(&mut self, i: usize) {
        let bonus = self.job_benefits(&self.citizens[i]).battle.stamina;
        self.citizens[i].refresh_health_limit(&self.resources, bonus);
    }

    //仅在耐力补剂到期的那一步查询职业加值。
    pub(crate) fn advance_citizen_buffs(&mut self, i: usize, dt: f32, suspended: bool) {
        if self.citizens[i].advance_buffs(&self.resources, dt, suspended) {
            self.refresh_citizen_health(i);
        }
    }
}

impl Citizen {
    //上限提高时保留原有生命比例，降低时只截掉超出部分，倒地居民不会因使用补剂起身。
    pub(crate) fn refresh_health_limit(&mut self, resources: &ResourceCatalog, bonus: f32) {
        let old = self.max_hp;
        self.max_hp = self.natural_max_hp(resources, bonus);
        if self.max_hp > old && self.hp > 0.0 && !self.is_incapacitated() {
            self.hp *= self.max_hp / old;
        }
        self.hp = self.hp.min(self.max_hp);
    }

    //倒地和暂时离场期间仍计算个人祝福、补剂和职业光环的剩余时长。
    fn advance_buffs(&mut self, resources: &ResourceCatalog, dt: f32, suspended: bool) -> bool {
        if self.buffs.active.is_empty() { return false; }
        let recalc = self.buffs.active.iter().any(|b| b.kind == BuffKind::StaminaTonic && b.remaining_secs <= dt);
        if suspended {
            self.buffs.active.retain_mut(|b| {
                if matches!(b.kind, BuffKind::Cheer(_) | BuffKind::StaminaTonic | BuffKind::EnergyTonic | BuffKind::StrengthTonic
                    | BuffKind::CourageTonic | BuffKind::KnightCourageAura | BuffKind::TownAlertCourage | BuffKind::UndeadInfection
                    | BuffKind::Furious | BuffKind::Winded | BuffKind::AmberstoneVisit
                    | BuffKind::ClericMinorMuscleAura | BuffKind::ClericMajorMuscleAura | BuffKind::ClericHealing(_)) {
                    b.elapse(dt, resources);
                    return b.remaining_secs > 0.0;
                }
                true
            });
        } else {
            self.advance_health_day(resources, dt);
            self.buffs.tick(dt, resources);
        }
        recalc
    }

    //保留实际累积的困意，活力补剂只在生效期间影响休息意愿和困倦提示。
    pub fn effective_sleepiness(&self, resources: &ResourceCatalog) -> f32 {
        if self.buffs.has(BuffKind::EnergyTonic) { self.sleepiness * resources.tonics().sleepiness }
        else { self.sleepiness }
    }
}

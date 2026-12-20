use sh_assets::i18n::ExpectText as _;
use crate::{CitizenTask, GameWorld, PlacedFurniture, ResourceCatalog, ResourceId};
use super::CarriedItem;
use sh_assets::fuel::FuelRule;

//未开封的燃料保留实物属性，已开封部分只记余量。燃料仓不向普通取料流程供货。
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FuelBin {
    pub station: ResourceId,
    pub(crate) items: Vec<CarriedItem>,
    remainder: u16,
}

impl FuelBin {
    //新工位等待本城搬运者按燃料表补货。
    pub(crate) fn new(station: ResourceId) -> Self {
        Self { station, items: Vec::new(), remainder: 0 }
    }

    //不足一件的余量优先抵扣下一批消耗。
    pub fn units(&self, rule: &FuelRule) -> u32 {
        u32::from(self.remainder) + self.items.iter()
            .map(|item| u32::from(rule.units[&item.resource_id()])).sum::<u32>()
    }

    //派工只需确认够用，不逐次统计整仓。
    fn ready(&self, rule: &FuelRule) -> bool {
        let mut left = rule.per_use.saturating_sub(self.remainder);
        for item in self.items.iter().rev() {
            if left == 0 { break; }
            left = left.saturating_sub(rule.units[&item.resource_id()]);
        }
        left == 0
    }

    //独占工位期间燃料只能增加，成功提交批次时才打开整件。
    fn burn(&mut self, rule: &FuelRule) {
        let mut left = rule.per_use;
        while left > self.remainder {
            left -= self.remainder;
            let item = self.items.pop().expect_text("sim.storage.we_ve_got_enough_fuel");
            self.remainder = rule.units[&item.resource_id()];
        }
        self.remainder -= left;
    }
}

impl PlacedFurniture {
    //普通设备沿用原有派工条件。
    pub fn has_fuel(&self, catalog: &ResourceCatalog) -> bool {
        self.storage.as_ref().and_then(|st| st.fuel.as_ref())
            .is_none_or(|bin| bin.ready(&catalog.fuels[&bin.station]))
    }
}

impl GameWorld {
    //已有的工位独占记录就是燃料预约，交接或读档时无需重建第二套锁。
    pub fn fuel_reserved(&self, f: &PlacedFurniture) -> u16 {
        let Some(bin) = f.storage.as_ref().and_then(|st| st.fuel.as_ref()) else { return 0 };
        let working = f.reserved_by.is_some_and(|id| self.citizens.iter().any(|c| c.id == id
            && matches!(c.task, CitizenTask::ModWork { activity, .. } if activity.station == Some(f.id))))
            || self.bench_claim(f.id, None).is_some_and(|order| order.products.is_empty());
        if working { self.resources.fuels[&bin.station].per_use } else { 0 }
    }

    //普通工单和分步工作都只在最后一次提交时调用。
    pub(crate) fn burn_station_fuel(&mut self, station: Option<u32>) -> u16 {
        if self.resources.fuels.is_empty() { return 0; }
        let Some(id) = station else { return 0 };
        let Some(index) = self.furniture.iter().position(|f| f.id == id) else { return 0 };
        let Some(bin) = self.furniture[index].storage.as_mut().and_then(|s| s.fuel.as_mut()) else { return 0 };
        let count = bin.items.len();
        let rule = &self.resources.fuels[&bin.station];
        let used = rule.per_use;
        bin.burn(rule);
        if bin.items.len() != count { self.cabinet_opened(index); }
        used
    }

    //燃料送达时唤醒使用该设备的工单，普通货物继续通知原有库存订阅者。
    pub(crate) fn cabinet_delivery(&mut self, index: usize, kind: ResourceId) {
        let f = &self.furniture[index];
        let owner = f.owner;
        if let Some(bin) = f.storage.as_ref().and_then(|st| st.fuel.as_ref()) {
            let uri = self.resources.get(bin.station).uri.clone();
            self.workshop_item_used(owner, kind);
            self.workshop_installed(owner, &uri);
        } else {
            self.workshop_stock_added(owner, kind);
        }
    }
}

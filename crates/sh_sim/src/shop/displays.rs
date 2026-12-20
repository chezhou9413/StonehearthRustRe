use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use crate::{GameWorld, ResourceId, campaigns_visitors::VisitorPose, resources::SimEvent};

//样品只在布置时抽取，货架和撤摊中的陈列都随城镇存档。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct StallDisplay {
    merchant: String,
    tier: u8,
    stall: u32,
    pos: [f32; 3],
    yaw: f32,
    wait: Option<f32>,
    samples: Vec<(usize, ResourceId)>,
}

impl GameWorld {
    //登记在集市的摊位由每日排班管理，不再同时呼叫普通商队。
    pub fn managed_stall(&self, f: &crate::PlacedFurniture) -> bool {
        let Some(market) = &self.resources.encounters.market else { return false };
        if market.stalls.contains_key(&f.uri) { return true; }
        self.resources.find(&f.uri).is_some_and(|kind| market.merchants.iter().any(|(id, m)|
            m.category.is_none() && self.resources.encounters.merchants[id].stall == Some(kind)))
    }

    //抵达与布置完成后，摊位才显示交易命令。
    pub fn stall_ready(&self, id: u32) -> bool {
        self.traders.iter().find(|t| t.stall == Some(id))
            .is_some_and(|t| t.exhibit.as_ref().is_none_or(|d| d.wait == Some(0.0)))
    }

    //按实际摊位选取陈列。指定高品质或稀有货物的挂点优先，能不重复就不重复。
    pub(super) fn prepare_stall(&mut self, visit: u32, key: &str, stall: u32) {
        let resources = self.resources.clone();
        let Some(market) = &resources.encounters.market else { return };
        let merchant = &resources.encounters.merchants[key];
        let f = self.furniture.iter().find(|f| f.id == stall).unwrap();
        let tier = match market.stalls.get(&f.uri) {
            Some(&tier) => tier,
            None if merchant.exhibits.len() == 1 => *merchant.exhibits.keys().next().unwrap(),
            None => return,
        };
        let Some(shelf) = merchant.exhibits.get(&tier) else { return };
        let mut display = StallDisplay {
            merchant: key.into(), tier, stall, pos: f.pos.to_array(), yaw: f.yaw, wait: None, samples: Vec::new(),
        };
        let ti = self.traders.iter().position(|t| t.id == visit).unwrap();
        let mut goods = std::collections::BTreeMap::new();
        for offer in &self.traders[ti].items {
            let Some(id) = resources.find(&offer.key) else { continue };
            let def = resources.get(id);
            if def.qb_path.is_empty() { continue; }
            let rank = market.rarities.iter().position(|r| r == &def.meta.rarity).unwrap_or(0);
            let row = goods.entry(id).or_insert((rank, 0));
            row.1 = row.1.max(offer.quality as u8);
        }
        let mut used = std::collections::BTreeSet::new();
        let mut pool = Vec::new();
        for (index, slot) in shelf.slots.iter().enumerate() {
            pool.clear();
            for (&id, &(rank, quality)) in &goods {
                if rank >= usize::from(slot.rarity) && quality >= slot.quality { pool.push(id); }
            }
            if pool.is_empty() { continue; }
            if pool.iter().any(|k| !used.contains(k)) { pool.retain(|k| !used.contains(k)); }
            let item = pool[self.next_rand_u32() as usize % pool.len()];
            display.samples.push((index, item));
            used.insert(item);
        }
        self.traders[ti].exhibit = Some(display);
    }

    //商人抵达摊位才播放开张效果。货物在扬尘消退后出现。
    pub(crate) fn open_stall(&mut self, id: u32) {
        let Some(display) = self.traders.iter_mut().find(|t| t.id == id).and_then(|t| t.exhibit.as_mut()) else { return };
        if display.wait.is_some() { return; }
        let market = self.resources.encounters.market.as_ref().unwrap();
        display.wait = Some(f32::from(market.stall_delays[usize::from(display.tier - 1)][0]) * 0.001);
        self.events.push(SimEvent::MarketStall { pos: display.pos.into(), effect: display.tier });
    }

    //被拆除的摊位立即清空，正常撤摊则等退场效果到达指定时间。
    pub(super) fn close_stall(&mut self, owner: u8, mut display: StallDisplay) {
        if display.wait != Some(0.0) || !self.furniture.iter().any(|f| f.id == display.stall && f.built
            && f.pos.to_array() == display.pos && !f.should_restock && !self.fixture_relocating(f.id)) { return; }
        let market = self.resources.encounters.market.as_ref().unwrap();
        display.wait = Some(f32::from(market.stall_delays[usize::from(display.tier - 1)][1]) * 0.001);
        self.events.push(SimEvent::MarketStall { pos: display.pos.into(), effect: 0 });
        self.town_mut(owner).caravans.closing.push(display);
    }

    //暂停与变速只影响模拟时钟，不依赖客户端帧率。
    pub(crate) fn step_stall_displays(&mut self, dt: f32) {
        if self.resources.encounters.market.is_none() { return; }
        for trader in &mut self.traders {
            if let Some(wait) = trader.exhibit.as_mut().and_then(|d| d.wait.as_mut()) && *wait > 0.0 {
                *wait = (*wait - dt).max(0.0);
            }
        }
        for town in &mut self.towns {
            town.caravans.closing.retain_mut(|d| {
                let time = d.wait.as_mut().unwrap();
                *time -= dt;
                *time > 0.0
            });
        }
    }

    //每件样品按对应骨骼的偏移、转角和缩放摆放，陈列不占用城镇库存。
    pub(crate) fn stall_poses(&self) -> impl Iterator<Item = (Option<u32>, VisitorPose<'_>)> {
        self.traders.iter().filter_map(|t| t.exhibit.as_ref()).filter(|d| d.wait == Some(0.0))
            .chain(self.towns.iter().flat_map(|town| &town.caravans.closing)).flat_map(move |d| {
                let shelf = &self.resources.encounters.merchants[&d.merchant].exhibits[&d.tier];
                let rotation = Quat::from_rotation_y(d.yaw);
                let point = move |offset: [i16; 3]| (Vec3::from_array(d.pos) + rotation * Vec3::from_array(offset.map(f32::from)) * 0.001).to_array();
                let stand = shelf.parts.iter().map(move |part| {
                    let mut pose = VisitorPose::standing(&part.key, point(part.offset), f32::from(part.scale.get()) * 0.0001);
                    pose.yaw = Some(d.yaw);
                    (None, pose)
                });
                let goods = d.samples.iter().map(move |&(index, id)| {
                    let slot = &shelf.slots[index];
                    let item = self.resources.get(id);
                    let mut pose = VisitorPose::standing(&item.qb_path, point(slot.offset), item.scale * f32::from(slot.size.get()) * 0.001);
                    pose.yaw = Some(d.yaw + f32::from(slot.turn) * 0.001);
                    (None, pose)
                });
                stand.chain(goods)
            })
    }
}

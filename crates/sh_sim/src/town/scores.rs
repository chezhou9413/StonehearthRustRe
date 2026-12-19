use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use super::TownState;
use crate::TownBannerBuff;
use crate::farming::FarmPlotState;
use crate::installation::Delivery;
use crate::storage::{CarriedItem, ItemQuality};
use crate::{ALL_RECIPES, CitizenRace, CitizenTask, CraftOutput, GameWorld, ResourceId};

//分城保存基础净值的三项来源。物品件数包含已摆放家具，箱柜只增加货位。
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct TownScores {
    pub inventory: f64,
    pub edibles: u32,
    pub buildings: u32,
    pub agriculture: u32,
    pub items: u32,
    //实物持有的信物与本城自选旗帜分开记录，售出或转交后随库存更新。
    banner_tokens: u8,
}

impl TownScores {
    //完整盘点和工地消耗按相同的品质与分类计算库存价值。
    pub(crate) fn add_item_worth(&mut self, resources: &sh_assets::defs::ResourceCatalog, id: ResourceId,
                                  quality: ItemQuality, count: u32) {
        let meta = &resources.get(id).meta;
        let value = quality.inventory_score(resources, meta);
        if meta.raw_category == "food" {
            self.edibles = self.edibles.saturating_add(value.saturating_mul(count));
        } else {
            self.inventory += f64::from(value) * f64::from(count);
        }
    }

    //与城镇页相同，先合计再取整。
    pub fn net_worth(self) -> u32 {
        (self.inventory + f64::from(self.buildings) + f64::from(self.agriculture)).floor() as u32
    }
}

impl TownState {
    //同一祝福来源再多也只生效一次，其他信物仍可同时提供加成。
    pub fn has_banner(&self, kind: TownBannerBuff) -> bool {
        kind != TownBannerBuff::None && (self.banner_buff == kind || self.scores.banner_tokens & (1 << kind as u8) != 0)
    }

    //人口减少、居民外派或箱柜拆除都不会降低城镇的历史上限。
    pub fn inventory_capacity(&self) -> u32 {
        (self.peak_population * 150).max(1200)
    }

    //满仓时保留已有任务和标记，腾出空间后可继续采收。
    pub fn inventory_full(&self) -> bool {
        self.scores.items >= self.inventory_capacity()
    }
}

//同一格可以有多篮食物，按实体编号记录最早到期的一篮。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FoodLocation {
    Ground(u32),
    Container(u32),
}

//同一物品按品质分格。已放置、搬运中或预约中的物品仍有价值，但不能重复领取。
#[derive(Default)]
pub struct InventoryLine {
    pub count: u32,
    pub deployed: u32,
    pub available: u32,
    pub physical_available: u32,
    pub in_transit: u32,
    pub opened_or_expired: u32,
    pub food_portions: u32,
    pub camp_portions: u32,
    pub expires_first: Option<u64>,
    pub first_food: Option<FoodLocation>,
    //下标仅供当前帧读取，选中和轮换使用实体编号。
    pub drops: Vec<usize>,
    pub containers: Vec<(usize, u32)>,
}

impl InventoryLine {
    //只有可取食的部分计入餐数，按最先过期的实物决定优先定位的位置。
    fn record_food(&mut self, portions: u32, expiry: u64, source: FoodLocation) {
        self.food_portions += portions;
        if expiry > 0 && self.expires_first.is_none_or(|first| expiry < first) {
            self.expires_first = Some(expiry);
            self.first_food = Some(source);
        }
    }

    //不足一小时仍显示剩余一小时内，过期货物在下一次库存刷新时移除。
    pub fn hours_left(&self, tick: u64) -> Option<u64> {
        self.expires_first.map(|end| end.saturating_sub(tick).div_ceil(crate::calendar::TICKS_PER_HOUR))
    }
}

impl GameWorld {
    //地面货物、容器、在途物和已部署家具共用一次归属判断。
    pub(crate) fn visit_inventory(&self, mut add: impl FnMut(u8, ResourceId, ItemQuality, u32, bool)) {
        for d in &self.dropped_items {
            if d.build_voxels == 0 {
                add(self.drop_owner(d), d.kind, d.quality, 1, false);
            }
        }
        for f in &self.furniture {
            if f.delivery == Delivery::OnSite && let Some(id) = self.resources.find(&f.uri) {
                //到场的成品已经离开工人手中，只有安装完毕才计入已摆放数量。
                add(f.owner, id, f.quality, 1, f.built);
            }
        }
        for c in &self.citizens {
            if c.carrying_voxels == 0 && let Some(id) = c.carrying {
                add(c.hand_owner(), id, c.carrying_quality, 1, false);
            }
        }
        let mut carried = |owner, it: &CarriedItem| {
            if it.build_voxels == 0 && it.stacks_left > 0 {
                add(owner, it.resource_id(), it.quality, u32::from(it.stacks_left), false);
            }
        };
        for f in &self.furniture {
            if let Some(st) = &f.storage {
                for it in st.items.iter().chain(st.installation_claims.iter().map(|(_, item)| item)) {
                    carried(f.owner, it);
                }
            }
        }
        for c in &self.citizens {
            for it in c.packed_items() { carried(c.work_player(), it); }
            //转职仪式前半段信物尚未生效，中断时会退回地面，期间仍计入本城库存。
            if let CitizenTask::Promoting { job, tool } = &c.task && c.job != *job {
                carried(c.owner, tool);
            }
        }
        for trader in &self.traders {
            for it in &trader.escrow { carried(trader.owner, it); }
        }
        for order in self.workshops.iter().flat_map(|q| &q.orders) {
            for (_, it) in &order.supplies { carried(order.owner, it); }
            for it in &order.products { carried(order.owner, it); }
        }
        for site in self.unfinished_buildings() {
            for it in site.fixtures.iter().filter_map(|f| f.delivered.as_ref()) { carried(site.owner, it); }
        }
    }

    //盘点未摆放的实物，包括已预约、工人带走和工坊暂存的物品，按物品实际归属计数。
    pub fn undeployed_units(&self, owner: u8, id: ResourceId) -> u32 {
        let mut count = 0;
        self.visit_inventory(|player, kind, _, units, deployed| {
            if player == owner && kind == id && !deployed { count += units; }
        });
        count
    }

    //未落地的成品和已为工序扣除的材料按各自所在位置计一次。
    fn visit_reserves(&self, mut add: impl FnMut(u8, &str, u32, bool)) {
        for (key, n) in &self.crafted_items { add(0, key, *n, true); }
        for p in self.players.iter().filter(|p| p.player_id != 0) {
            for (key, n) in &p.reserve_items { add(p.player_id, key, *n, true); }
        }
        for c in &self.citizens {
            if let Some(key) = &c.carrying_reserve { add(c.work_player(), key, 1, false); }
        }
        for order in self.workshops.iter().flat_map(|q| &q.orders) {
            for (key, n) in order.reserved_accounts() { add(order.owner, key, n, false); }
            for (_, key) in &order.reserve_supplies { add(order.owner, key, 1, false); }
        }
        for site in self.unfinished_buildings() {
            for key in site.fixtures.iter().filter_map(|f| f.delivered_reserve.as_deref()) {
                add(site.owner, key, 1, false);
            }
        }
    }

    //合并原物和可搬运形态，个人分工、商店和建造界面仍使用可预约件数。
    pub fn inventory_lines(&self, owner: u8) -> BTreeMap<(ResourceId, ItemQuality), InventoryLine> {
        let mut lines = BTreeMap::<_, InventoryLine>::new();
        self.visit_inventory(|player, id, q, n, deployed| {
            if player != owner { return; }
            let line = lines.entry((id, q)).or_default();
            line.count += n;
            if deployed { line.deployed += n; }
        });
        self.count_reserves(owner, |i, n| {
            if n > 0 { lines.entry((ResourceId(i as u16), ItemQuality::Normal)).or_default().available += n; }
        });
        self.visit_reserves(|player, key, n, stored| {
            if player != owner || n == 0 || key.starts_with("unlocked:") { return; }
            let resource = self.reserve_resource(key);
            if stored && let Some(kind) = self.camp_food_resource(key) {
                //营地可领数量在扣除取餐预约后单列，先移除通用账本中已经合计的同一笔。
                if let Some(id) = resource && let Some(line) = lines.get_mut(&(id, ItemQuality::Normal)) {
                    line.available = line.available.saturating_sub(n);
                }
                lines.entry((kind, ItemQuality::Normal)).or_default().count += n;
            } else if let Some(id) = resource {
                lines.entry((id, ItemQuality::Normal)).or_default().count += n;
            }
        });
        //可领数量和位置共用同一次预约核算。箱柜内相邻货位合并到同一位置。
        for (index, d) in self.dropped_items.iter().enumerate() {
            if d.build_voxels != 0 || self.drop_owner(d) != owner || d.reserved_by.is_some() { continue; }
            let line = lines.entry((d.kind, d.quality)).or_default();
            let intact = self.intact_unit(d);
            let edible = d.food.portions > 0 && !d.food.expired(self.tick_count)
                && self.resources.get(d.kind).meta.food.as_ref().is_some_and(|s| s.satisfaction > 0.0);
            if edible { line.record_food(u32::from(d.food.portions), d.food.expires_at, FoodLocation::Ground(d.id)); }
            if intact || edible { line.drops.push(index); }
            if intact {
                line.physical_available += 1;
            } else {
                line.opened_or_expired += 1;
            }
        }
        for lot in self.free_box_items(owner).filter(|l| l.units > 0 || l.portions > 0) {
            let line = lines.entry((lot.kind, lot.quality)).or_default();
            line.physical_available += lot.units;
            let f = &self.furniture[lot.furniture];
            let mut visible = lot.units;
            if lot.portions > 0 && !f.should_restock
                && let Some(spec) = self.resources.get(lot.kind).meta.food.as_ref().filter(|s| s.satisfaction > 0.0) {
                let food = f.storage.as_ref().unwrap().items[lot.slot].food;
                line.record_food(lot.portions, food.expires_at, FoodLocation::Container(f.id));
                visible = lot.portions.div_ceil(u32::from(food.full_portions(spec)));
            }
            if visible == 0 { continue; }
            if let Some((index, n)) = line.containers.last_mut() && *index == lot.furniture {
                *n += visible;
            } else {
                line.containers.push((lot.furniture, visible));
            }
        }
        self.camp_meal_stock(owner, |kind, count| {
            let line = lines.entry((kind, ItemQuality::Normal)).or_default();
            let portions = count.saturating_mul(u32::from(self.resources.get(kind).meta.food.as_ref().unwrap().servings));
            line.camp_portions += portions;
            line.food_portions += portions;
            line.available += count;
        });
        for f in self.furniture.iter().filter(|f| f.built && f.owner == owner) {
            let Some(st) = &f.storage else { continue };
            for it in &st.items {
                if it.build_voxels != 0 || it.stacks_left == 0 { continue; }
                let kind = it.resource_id();
                let opened = if it.food.expired(self.tick_count) {
                    u32::from(it.stacks_left)
                } else if let Some(spec) = &self.resources.get(kind).meta.food {
                    u32::from(it.food.portions < it.food.full_portions(spec))
                } else {
                    0
                };
                if opened > 0 {
                    lines.entry((kind, it.quality)).or_default().opened_or_expired += opened;
                }
            }
        }
        //正在搬迁的箱柜中未预约存货随箱移动，按在途货物归类。
        for f in self.furniture.iter().filter(|f| !f.built && f.owner == owner && matches!(f.delivery, Delivery::Carrying(_))) {
            let Some(st) = &f.storage else { continue };
            for it in st.items.iter().filter(|it| it.build_voxels == 0 && it.stacks_left > 0) {
                lines.entry((it.resource_id(), it.quality)).or_default().in_transit += u32::from(it.stacks_left);
            }
        }
        for c in &self.citizens {
            if c.carrying_voxels == 0 && c.hand_owner() == owner && let Some(id) = c.carrying {
                lines.entry((id, c.carrying_quality)).or_default().in_transit += 1;
            }
            if c.owner == owner && let CitizenTask::Promoting { job, tool } = &c.task
                && c.job != *job && tool.build_voxels == 0 && tool.stacks_left > 0
            {
                lines.entry((tool.resource_id(), tool.quality)).or_default().in_transit += u32::from(tool.stacks_left);
            }
            if c.work_player() != owner { continue; }
            for item in c.packed_items().filter(|it| it.build_voxels == 0 && it.stacks_left > 0) {
                lines.entry((item.resource_id(), item.quality)).or_default().in_transit += u32::from(item.stacks_left);
            }
            if let Some(key) = &c.carrying_reserve && let Some(id) = self.reserve_resource(key) {
                lines.entry((id, ItemQuality::Normal)).or_default().in_transit += 1;
            }
        }
        for line in lines.values_mut() { line.available += line.physical_available; }
        lines
    }

    //城镇概况、剧情条件和玩家列表读取同一份基础净值。
    pub(crate) fn town_scores(&self) -> [TownScores; 256] {
        let mut scores = [TownScores::default(); 256];
        for p in &self.players {
            let gold = self.shop_gold(p.player_id);
            let score = &mut scores[p.player_id as usize];
            score.inventory = f64::from(gold);
            score.items = gold.div_ceil(1000);
        }
        self.visit_inventory(|owner, id, q, n, _| {
            let score = &mut scores[owner as usize];
            score.items += n;
            score.add_item_worth(&self.resources, id, q, n);
            if n > 0 && let Some(uri) = self.resources.get(id).meta.town_bonus.as_deref() {
                let flag = match uri {
                    "stonehearth:town_bonus:vitality" => TownBannerBuff::Vitality,
                    "stonehearth:town_bonus:strength" => TownBannerBuff::Strength,
                    "stonehearth:town_bonus:cunning" => TownBannerBuff::Cunning,
                    _ => return,
                };
                score.banner_tokens |= 1 << flag as u8;
            }
        });
        self.visit_reserves(|owner, key, n, _| {
            if n == 0 || key.starts_with("unlocked:") { return; }
            let score = &mut scores[owner as usize];
            score.items += n;
            if let Some(id) = self.reserve_resource(key) {
                score.add_item_worth(&self.resources, id, ItemQuality::Normal, n);
            } else {
                let talisman = crate::reembark::cargo_talisman(&self.resources, key);
                let value = ALL_RECIPES.iter().find_map(|r| match r.output {
                    CraftOutput::Item { key: k, .. } if k == key => Some(f64::from(r.worth)),
                    CraftOutput::Talisman(j) if Some(j) == talisman => Some(f64::from(r.worth)),
                    _ => None,
                }).unwrap_or(0.0);
                score.inventory += value * f64::from(n);
            }
        });
        for (score, worth) in scores.iter_mut().zip(self.spatial.buildings.worth) { score.buildings = worth; }
        //原版取整块田当前选择的作物单价，换种时留在地里的植株仍计入数量。
        let mut fields: HashMap<_, _> = self.farm_zones.iter().filter_map(|z| {
            Some((z.id, (z.owner, self.crops.get(z.crop?).field_worth, 0u32)))
        }).collect();
        for plot in &self.farm_plots {
            if matches!(plot.state, FarmPlotState::Growing { .. } | FarmPlotState::Mature { .. }
                | FarmPlotState::Renewing { .. } | FarmPlotState::Withered { .. })
                && let Some((_, _, count)) = fields.get_mut(&plot.zone_id)
            {
                *count += 1;
            }
        }
        for (owner, value, count) in fields.into_values() {
            scores[owner as usize].agriculture += (value * f64::from(count)).round() as u32;
        }
        for animal in &self.livestock {
            let Some(zone) = self.pasture_zones.iter().find(|z| z.id == animal.pasture_id) else { continue; };
            scores[zone.owner as usize].agriculture += animal.stage(&self.resources).net_worth;
        }
        scores
    }

    //三种炉火的额外净值只在移民审核中参与达标判定。
    pub fn immigration_bonus(&self, owner: u8) -> u32 {
        let city = &self.town(owner).town_progression;
        match city.tier2_hearth {
            Some(0) => self.citizens.iter().filter(|c| c.owner == owner && c.race != CitizenRace::Construct)
                .map(|c| f64::from(c.happiness)).sum::<f64>().floor() as u32,
            Some(1) => self.shop_gold(owner) / 2,
            Some(2) => u32::from(city.glory_level) * 100,
            _ => 0,
        }
    }
}

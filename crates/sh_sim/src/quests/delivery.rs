use sh_assets::i18n::ExpectText as _;
use super::{ActiveQuest, BuildMaterial, GameWorld, QuestObjective, QuestRequirementKind as Need,
    RequirementProgress, ResourceCategory, ResourceId};

//一份清单只核算一次可领数量，预览和最终扣款沿用相同的选货次序。
#[derive(Default)]
pub(super) struct Delivery {
    pub rows: Vec<RequirementProgress>,
    pub ready: bool,
    items: Vec<(ResourceId, u32)>,
    reserve: Vec<(String, u32)>,
    gold: u32,
}

impl Delivery {
    //先留出指定品种，清单中后续的同名物品或大类只能使用剩余库存。
    fn take(&mut self, stock: &mut [u32], id: ResourceId, need: u32) -> u32 {
        let count = &mut stock[id.0 as usize];
        let used = need.min(*count);
        if used != 0 {
            *count -= used;
            self.items.push((id, used));
        }
        used
    }

    //结算与核算在同一条模拟指令内完成，期间没有其他工人能占用这批物品。
    pub fn pay(self, world: &mut GameWorld, owner: u8) {
        for (id, units) in self.items {
            for _ in 0..units {
                world.take_owned_item(owner, id).expect_text("sim.quests.delivery_inventory_inconsistent_accounting_resul");
            }
        }
        for (key, units) in self.reserve {
            world.consume_reserve(owner, &key, units);
        }
        if self.gold > 0 {
            world.set_player_gold(owner, world.player_gold(owner) - self.gold);
        }
    }
}

impl GameWorld {
    //委托指定的原料范围同时用于定位与交货，不能用其他食材充当蔬菜。
    fn matches_delivery_item(&self, item: ResourceId, kind: &Need) -> bool {
        match kind {
            Need::Wood(_) => self.matches_build_material(item, BuildMaterial::Wood),
            Need::Stone(_) => self.matches_build_material(item, BuildMaterial::Stone),
            Need::Clay(_) => self.matches_build_material(item, BuildMaterial::Clay),
            Need::Fiber(_) => self.resources.get(item).category == ResourceCategory::Fiber,
            Need::Vegetables(_) => self.is_vegetable_basket(item),
            Need::Food(_) => self.resources.get(item).category == ResourceCategory::Food,
            Need::OneOf(ids) | Need::StockGroup { items: ids, .. } => ids.contains(&item),
            Need::PreparedFood(_) => {
                use sh_assets::vanilla::MaterialMask;
                self.resources.get(item).meta.material_mask.intersects(MaterialMask(MaterialMask::PREPARED_FOOD))
            }
            _ => false,
        }
    }

    //从本城营地寻找能交付的天然原料，只查询，不替玩家标记采集点。
    pub fn quest_harvest(&self, owner: u8, kind: &Need) -> Result<&crate::HarvestNode, crate::HarvestBlock> {
        self.nearest_harvest_source(owner, self.player_camp(owner), |id| self.matches_delivery_item(id, kind))
    }

    //只允许本城交货和晋级，讨伐及外派任务由模拟端推进。
    pub(super) fn plan_delivery(&self, owner: u8, quest: &ActiveQuest) -> Delivery {
        if owner != quest.owner { return Delivery::default(); }
        let (needs, eligible) = match &quest.objective {
            QuestObjective::Deliver { requirements, elapsed_hours, deadline_hours } =>
                (requirements, deadline_hours.is_none_or(|limit| *elapsed_hours < limit)),
            QuestObjective::TownUpgradeTrial { target_tier, requirements, .. } =>
                (requirements, self.city_tier(owner) + 1 == *target_tier),
            _ => return Delivery::default(),
        };
        let mut plan = Delivery::default();
        let mut remaining = vec![None; needs.len()];
        if needs.iter().any(|r| !r.keep_items) {
            let mut stock = self.physical_stock(owner);
            let used = needs.iter().enumerate().filter(|(_, r)| !r.keep_items);
            for (i, r) in used.clone() {
                match &r.kind {
                    Need::CraftedItem { key, count, .. } => {
                        let mut needed = *count;
                        let mut available = 0u32;
                        let mut allocate = |entry: &str, total: u32| {
                            let taken: u32 = plan.reserve.iter().filter(|(k, _)| k == entry).map(|(_, n)| n).sum();
                            let free = total - taken;
                            available = available.saturating_add(free);
                            let book = free.min(needed);
                            if book > 0 { plan.reserve.push((entry.to_owned(), book)); }
                            needed -= book;
                        };
                        if let Some(id) = self.resources.find(key) {
                            self.visit_free_fixture_accounts(owner, id, allocate);
                            available = available.saturating_add(stock[id.0 as usize]);
                            plan.take(&mut stock, id, needed);
                        } else {
                            allocate(key, self.reserve_count(owner, key));
                        }
                        remaining[i] = Some(available);
                    }
                    Need::Gold(n) => {
                        let free = self.player_gold(owner) - plan.gold;
                        remaining[i] = Some(free);
                        plan.gold += free.min(*n);
                    }
                    _ => {}
                }
            }
            //蔬菜的范围比通用食物窄，按范围由小到大安排，显示仍保留定义中的次序。
            let mut groups = used.filter(|(_, r)| !matches!(r.kind, Need::CraftedItem { .. } | Need::Gold(_))).collect::<Vec<_>>();
            groups.sort_by_key(|(_, r)| match r.kind { Need::OneOf(_) => 0, Need::Food(_) => 2, _ => 1 });
            for (i, r) in groups {
                let mut required = match r.kind {
                    Need::Wood(n) | Need::Stone(n) | Need::Clay(n) | Need::Fiber(n) | Need::Vegetables(n) => n,
                    Need::Food(n) => n.div_ceil(4),
                    Need::OneOf(_) => 1,
                    Need::StockGroup { count, .. } => count,
                    Need::PreparedFood(n) => n,
                    _ => continue,
                };
                let mut available = 0u32;
                for id in self.resources.ids() {
                    let units = stock[id.0 as usize];
                    if units == 0 { continue; }
                    if self.matches_delivery_item(id, &r.kind) {
                        available += units;
                        required -= plan.take(&mut stock, id, required);
                    }
                }
                remaining[i] = Some(if matches!(r.kind, Need::Food(_)) {
                    available.saturating_mul(4).min(super::food_score_for(self, owner))
                } else { available });
            }
        }
        plan.rows = needs.iter().zip(remaining).map(|(r, available)| {
            self.evaluate_quest_requirement(owner, &quest.objective, r, available)
        }).collect();
        plan.ready = eligible && !self.awaiting_buyer(owner, quest.id) && plan.rows.iter().all(|row| row.met)
            && !(self.resources.encounters.quests.get(&quest.tag).is_some_and(|d| d.recruit) && self.population_full(owner));
        plan
    }

    //展示整份委托所能分配的数量，防止两行同时把最后一篮算在自己名下。
    pub fn quest_progress(&self, owner: u8, quest: &ActiveQuest) -> (Vec<RequirementProgress>, bool) {
        let plan = self.plan_delivery(owner, quest);
        (plan.rows, plan.ready)
    }
}

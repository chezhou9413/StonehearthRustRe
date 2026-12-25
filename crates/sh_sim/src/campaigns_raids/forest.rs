use sh_assets::i18n::ExpectText as _;
use serde::{Deserialize, Serialize};
use sh_assets::defs::ResourceId;
use sh_assets::vanilla::raids::forest::Rules;

use crate::calendar::TICKS_PER_HOUR;
use crate::GameWorld;

mod dialog;

//仅在本城安营、在线且允许自然袭击时推进。多封来信的答复独立计时。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Schedule {
    check: Option<u64>,
    wrath: Vec<u64>,
}

//开场白发出时确定实际品种和报酬，读档、翻页和库存变化均不重抽。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Demand {
    items: Vec<(ResourceId, u32)>,
    gold: u32,
}

//每页只携带下一次答复所需的清单或回礼。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) enum Letter {
    Introduction(Demand),
    Due(Demand),
    Paid(u32),
    Refused(Demand),
    Taken(Vec<(ResourceId, u32)>),
    Gift { items: Vec<crate::treasure::Gift>, gold: u32 },
}

//脚本以整数抽取两端均可取到的份数，按实际库存和货值分别计算。
fn portion(amount: u32, range: [f64; 2]) -> [u32; 2] {
    range.map(|factor| (f64::from(amount) * factor) as u32)
}

impl GameWorld {
    //按游戏时钟的固定步计时，避免长达数天的等待逐帧扣减浮点数。
    fn forest_delay(&mut self, [base, spread]: [f32; 2]) -> u64 {
        let hours = if spread > 0.0 { base + spread * self.next_rand_f32() } else { base };
        (hours * TICKS_PER_HOUR as f32).round() as u64
    }

    //首次检查从清晨起算，仅在生成器声明调速时应用难度倍率。
    pub(super) fn step_forest_tribute(&mut self, owner: u8, modifier: f32) {
        let schedule = &mut self.town_mut(owner).forest;
        let before = schedule.wrath.len();
        schedule.wrath.retain_mut(|left| {
            *left = left.saturating_sub(1);
            *left > 0
        });
        let raids = before - schedule.wrath.len();
        let remaining = schedule.check.as_mut().map(|left| {
            *left = left.saturating_sub(1);
            *left
        });
        if remaining.is_some_and(|ticks| ticks > 0) && raids == 0 { return; }
        let data = self.resources.vanilla.clone().expect_text("sim.campaigns_raids.spree_needs_battle_data");
        let rules = &data.raid_parties.forest;
        for _ in 0..raids {
            self.queue_raid_search(owner, None, None);
        }
        if remaining.is_none() {
            let [morning, spread] = rules.morning;
            let delay = self.forest_delay([(morning - self.calendar.hour).rem_euclid(24.0), spread])
                + self.forest_delay(rules.first);
            self.town_mut(owner).forest.check = Some(delay);
        } else if remaining == Some(0) {
            let interval = if rules.game_mode_tuning { rules.interval * modifier } else { rules.interval };
            self.town_mut(owner).forest.check = Some((interval * TICKS_PER_HOUR as f32).round() as u64);
            self.check_forest_stock(owner, rules);
        }
    }

    //按可领实物总数判断门槛，按目录顺序分配各品种并累加实际净值。
    fn check_forest_stock(&mut self, owner: u8, rules: &Rules) {
        let threshold = self.loot_count(rules.threshold);
        let stock = self.physical_stock(owner);
        let count = |kind: ResourceId| stock[kind.0 as usize];
        let total = rules.resources.iter().copied().map(count).sum::<u32>();
        if total < threshold { return; }
        let mut left = self.loot_count(portion(total, rules.fraction));
        let mut items = Vec::new();
        let mut value = 0u32;
        for &id in &rules.resources {
            let amount = count(id).min(left);
            if amount == 0 { continue; }
            items.push((id, amount));
            value += self.resources.get(id).meta.net_worth_gold * amount;
            left -= amount;
            if left == 0 { break; }
        }
        if items.is_empty() { return; }
        let delta = self.loot_count(portion(value, rules.variation));
        let gold = if self.next_rand_u32() & 1 == 0 { value - delta } else { value + delta };
        self.forest_page(owner, None, Letter::Introduction(Demand { items, gold: gold.max(1) }), rules);
    }

    //拒绝交付后按所求件数确定追缴额度，每取一件扣去其净值，只从原清单取货。
    fn reclaim_logs(&mut self, owner: u8, demand: Demand, rules: &Rules) -> Vec<(ResourceId, u32)> {
        let total = demand.items.iter().map(|(_, amount)| *amount).sum::<u32>();
        let mut left = (total as f32 * rules.revenge).ceil() as u32;
        let stock = self.physical_stock(owner);
        let mut taken = Vec::new();
        for (kind, amount) in demand.items {
            if left == 0 { break; }
            let worth = self.resources.get(kind).meta.net_worth_gold;
            let mut units = amount.min(stock[kind.0 as usize]);
            if worth > 0 { units = units.min(left.div_ceil(worth)); }
            if units > 0 {
                taken.push((kind, units));
                left = left.saturating_sub(units * worth);
            }
        }
        assert!(self.pay_physical_items(owner, &taken), "i18n(sim.campaigns_raids.s_consistent_what_s_currently)");
        taken
    }
}

//树精取木只结算收信城镇的库存，回礼衔接原来信。
#[test]
#[ignore = "需要本地媒体包和已构建的 sh_core.dll"]
fn campaign_forest() {
    use crate::gameplay_tests::campaigns::{towns, check_letter};
    let mut w = towns();
    let data = w.resources.vanilla.clone().unwrap();
    let rules = &data.raid_parties.forest;
    let wood = rules.resources[0];
    let count = rules.threshold[1] as usize + 1;
    w.land_supplies(1, [2, 15], &[(wood, count, crate::storage::ItemQuality::Normal)]);
    w.check_forest_stock(1, rules);
    for _ in 0..3 {
        let id = w.bulletins[0].id;
        check_letter(&w, id);
        w.resolve_bulletin(1, id, 0);
        assert_eq!(w.bulletins[0].continued_from, Some(id));
    }
    check_letter(&w, w.bulletins[0].id);
    assert!(w.bulletins[0].forest_gifts().is_some());
    assert!(w.owned_count(1, wood) < count as u32);
}

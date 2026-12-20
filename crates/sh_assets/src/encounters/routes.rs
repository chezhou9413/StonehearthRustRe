use crate::defs::{ResourceCatalog, ResourceId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

//完成入口委托后开通独立线路，每次成交只触发本次跨过的声望门槛。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct TradeCampaign {
    pub title: String,
    pub delay_hours: [u16; 2],
    pub cooldown_hours: [u16; 2],
    pub milestones: BTreeMap<u16, String>,
    pub routes: BTreeMap<u8, ReturnRoute>,
}

//同一合作任务可为不同王国配置各自的需求和货物。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Campaign {
    pub after: String,
    pub title: String,
    pub delay_hours: [u16; 2],
    pub cooldown_hours: [u16; 2],
    pub milestones: BTreeMap<u16, String>,
    pub routes: Vec<Route>,
}

//同一王国的回访商队独立于普通商店计时，按报价条件挑选交易。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct ReturnRoute {
    pub model: Option<String>,
    pub interval_hours: [u16; 2],
    pub skip_weight: u16,
    pub trades: Vec<ReturnOffer>,
}

//沿用指定商队的来信和王国条件，货单预先解析为物品编号。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct ReturnOffer {
    pub template: String,
    pub min_reputation: u16,
    pub points: u16,
    pub weight: u16,
    pub deadline_hours: u16,
    pub return_days: [u16; 2],
    pub stock_limit: Option<(ResourceId, u16)>,
    pub wants: Vec<(ResourceId, u32, u32)>,
    pub rewards: Vec<(ResourceId, u32, u32)>,
}

//王国使用完整标识，回访模板取自其商队战役。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Route {
    model: Option<String>,
    kingdom: String,
    interval_hours: [u16; 2],
    skip_weight: u16,
    trades: Vec<Offer>,
}

//货单可沿用模板中的物品，也可单独替换整批商品。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Offer {
    template: String,
    #[serde(default)] min_reputation: u16,
    #[serde(default)] points: u16,
    weight: u16,
    deadline_hours: u16,
    return_days: [u16; 2],
    stock_limit: Option<(String, u16)>,
    #[serde(default)] replace_goods: bool,
    #[serde(default)] remove_wants: Vec<String>,
    #[serde(default)] remove_rewards: Vec<String>,
    wants: BTreeMap<String, [u16; 2]>,
    rewards: BTreeMap<String, [u16; 2]>,
}

impl Route {
    //在加载时核对报价的上下限，按稳定的物品顺序合并收货表与回礼表。
    pub(super) fn compile(self, resources: &ResourceCatalog) -> Result<(u8, ReturnRoute), String> {
        let data = resources.vanilla.as_ref().expect("回访商队需要战役定义");
        let kingdom = data.ecology.kingdoms.iter().position(|k| k.kingdom_uri == self.kingdom)
            .ok_or_else(|| format!("未知商队王国 {}", self.kingdom))?;
        let schedule = data.caravans.schedule(kingdom == 1);
        let campaign = &data.monsters_gm.campaigns[schedule.campaign_index];
        let valid = |[lo, hi]: [u16; 2]| lo > 0 && lo <= hi;
        if !valid(self.interval_hours) || self.trades.is_empty() {
            return Err(format!("{} 的商队间隔或交易表无效", self.kingdom));
        }
        let resolve = |key: &str| resources.find(key).ok_or_else(|| format!("未知回访商品 {key}"));
        let mut trades = Vec::new();
        for offer in self.trades {
            let key = &offer.template;
            let source = campaign.encounter_by_edge(key).ok_or_else(|| format!("找不到回访模板 {key}"))?;
            let base = &source["script_info"]["data"];
            if offer.weight == 0 || !valid(offer.return_days) || offer.deadline_hours == 0
                || base["waiting_title"].as_str().is_none() {
                return Err(format!("{key} 的回访条件或商队模板无效"));
            }
            let merge = |kind: &str, changes: BTreeMap<String, [u16; 2]>, remove: Vec<String>| -> Result<Vec<_>, String> {
                let mut goods = BTreeMap::new();
                if !offer.replace_goods {
                    let inherited = base[kind].as_object().ok_or_else(|| format!("{key} 缺少 {kind}"))?;
                    for (uri, range) in inherited {
                        if remove.contains(uri) || (kind == "rewards" && range["type"] != "object") { continue; }
                        let Some(id) = resources.find(uri) else { continue };
                        let range = [range["min"].as_u64().and_then(|n| n.try_into().ok()).unwrap_or(0),
                            range["max"].as_u64().and_then(|n| n.try_into().ok()).unwrap_or(0)];
                        if !valid(range) { return Err(format!("{key} 的商品 {uri} 数量无效")); }
                        goods.insert(id, range);
                    }
                }
                for (uri, range) in changes {
                    if !valid(range) { return Err(format!("{key} 的商品 {uri} 数量无效")); }
                    goods.insert(resolve(&uri)?, range);
                }
                if goods.is_empty() { return Err(format!("{key} 的 {kind} 不能为空")); }
                Ok(goods.into_iter().map(|(id, [lo, hi])| (id, u32::from(lo), u32::from(hi))).collect())
            };
            let wants = merge("wants", offer.wants, offer.remove_wants)?;
            let rewards = merge("rewards", offer.rewards, offer.remove_rewards)?;
            let stock_limit = match offer.stock_limit {
                Some((_, 0)) => return Err(format!("{key} 的持有上限须大于零")),
                Some((uri, n)) => Some((resolve(&uri)?, n)),
                None => None,
            };
            trades.push(ReturnOffer { template: offer.template, weight: offer.weight, deadline_hours: offer.deadline_hours,
                min_reputation: offer.min_reputation, points: offer.points,
                return_days: offer.return_days, stock_limit, wants, rewards });
        }
        Ok((kingdom as u8, ReturnRoute { model: self.model, interval_hours: self.interval_hours, skip_weight: self.skip_weight, trades }))
    }
}

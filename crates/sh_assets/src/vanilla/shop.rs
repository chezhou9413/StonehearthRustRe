use crate::i18n::{self as lang, ExpectText as _};
use crate::defs::ResourceCatalog;
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use super::town_trials::Donation;
use super::treasure::TableReader;
use super::{GmCampaignDef, MonstersAndGmCatalog};

pub const CARAVAN_GIFT: &str = "starting_food_donation";

//每个商队战役分别规定开通时间和普通来访间隔。
#[derive(Debug, Clone, Serialize)]
pub struct CaravanSchedule {
    pub campaign_index: usize,
    pub opening: [f32; 2],
    pub repeat: [f32; 2],
}

//瑞亚指定商队离开后才开始计算下一次来访的等待时间。
#[derive(Debug, Clone, Serialize)]
pub struct CaravanStop {
    pub wait: [f32; 2],
    pub shop: usize,
}

//开局条件和三张指定货单均取自当前挂载的战役。
#[derive(Debug, Clone, Serialize)]
pub struct CaravanRules {
    pub regular: CaravanSchedule,
    pub rayya: CaravanSchedule,
    pub min_worth: u32,
    pub worth_check: [f32; 2],
    pub min_tier: u8,
    pub tier_check: [f32; 2],
    pub gift_wait: [f32; 2],
    pub gift: Donation,
    pub stops: [CaravanStop; 3],
    pub regular_wait: [f32; 2],
}

//按实际连线读取商队节点，缺失时报告所属战役。
fn node<'a>(campaign: &'a GmCampaignDef, edge: &str) -> Result<&'a Value> {
    campaign.encounter_by_edge(edge)
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.lack_commercial_entrances", &[format_args!("{}", campaign.key), format_args!("{edge}")])))
}

//商队等待和复查都可以附带一段随机延迟。
fn delay(value: &Value, edge: &str) -> Result<[f32; 2]> {
    value.as_str().and_then(super::constants::wait_hours)
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.business_node_waiting_time_invalid", &[format_args!("{edge}"), format_args!("{value}")])))
}

impl CaravanSchedule {
    //按入口读取首次到点时间和后续生成器的周期。
    fn load(gm: &MonstersAndGmCatalog, key: &str) -> Result<Self> {
        let (campaign_index, campaign) = gm.campaigns.iter().enumerate().find(|(_, c)| c.key == key)
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.lack_merchants", &[format_args!("{key}")])))?;
        let opening = super::crypt::clock(node(campaign, "start")?)
            .map_err(|_| AssetError::Definition(lang::trf("assets.vanilla.time_commercial_launch_longer_valid", &[format_args!("{key}")])))?;
        let generator = &node(campaign, "spawn_next_shop")?["generator_info"];
        let repeat = delay(&generator["delay"], "spawn_next_shop")?;
        Ok(Self { campaign_index, opening, repeat })
    }
}

impl CaravanRules {
    //商队的手动呼叫、定期到访和回访对话共用王国战役。
    pub fn schedule(&self, rayya: bool) -> &CaravanSchedule {
        if rayya { &self.rayya } else { &self.regular }
    }

    //加载时绑定指定货单和赠礼表，开店时直接按索引取货。
    pub(super) fn load(gm: &MonstersAndGmCatalog, reader: &TableReader<'_>) -> Result<Self> {
        let regular = CaravanSchedule::load(gm, "ascendancy_traders")?;
        let rayya = CaravanSchedule::load(gm, "rc_traders")?;
        let worth = &node(&gm.campaigns[regular.campaign_index], "wait_for_minimum_net_worth")?["wait_for_net_worth_info"];
        let min_worth = worth["threshold"].as_u64().and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.net_business_working").into()))?;
        let worth_check = delay(&worth["interval"], "wait_for_minimum_net_worth")?;
        let campaign = &gm.campaigns[rayya.campaign_index];
        let tier = &node(campaign, "wait_for_tier_1")?["wait_for_requirements_met_info"];
        let condition = &tier["requirements"]["city_tier_check"];
        let min_tier = condition["value"].as_u64().and_then(|n| u8::try_from(n).ok())
            .filter(|_| condition["item"] == "city_tier" && condition["type"] == "deny_if_less_than")
            .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.rhea_corps_s_city_class").into()))?;
        let tier_check = delay(&tier["recheck_delay"], "wait_for_tier_1")?;
        let wait = |key: &str| delay(&node(campaign, key)?["wait_info"]["duration"], key);
        let gift_wait = wait("wait_for_next_day_0")?;
        let gift = Donation::load(campaign, CARAVAN_GIFT, node(campaign, CARAVAN_GIFT)?, reader)?;
        let stop = |edge: &str| -> Result<CaravanStop> {
            let target = &node(campaign, edge)?["out_edge"];
            let shop = gm.shops.iter().position(|s| s.campaign == campaign.key && target == &s.key)
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.rhea_business_missing_manifests", &[format_args!("{edge}"), format_args!("{target}")])))?;
            Ok(CaravanStop { wait: wait(edge)?, shop })
        };
        let stops = [stop("wait_for_next_day_1")?, stop("wait_for_next_day_2")?, stop("wait_for_next_day_3")?];
        let regular_wait = wait("wait_for_shops")?;
        Ok(Self { regular, rayya, min_worth, worth_check, min_tier, tier_check, gift_wait, gift, stops, regular_wait })
    }
}

//核心包提供商队接待、狡黠旗帜和交货范围，常量表提供的参数不重复配置。
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ShopSettings {
    pub visit_hours: u32,
    pub cunning_stock_multiplier: u32,
    pub cunning_gold_multiplier: u32,
    pub cunning_resale_multiplier: f32,
    pub shelf_delivery_radius: [i32; 2],
    pub caravan_delivery_radius: [i32; 2],
}

//界面报价、商人选货和房主交割共用同一份交易规则。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct ShopRules {
    pub settings: ShopSettings,
    pub sale_multiplier: f64,
    pub fine_chance: f32,
    pub call_cooldown_hours: f32,
}

impl ShopRules {
    //加载时校验倍率、概率和落点范围，避免无效数据进入交易与寻路。
    pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry, shop: &Value) -> Result<Self> {
        let settings: ShopSettings = registry.definition(vfs, "sh_core:shop")?;
        if settings.visit_hours == 0 || settings.cunning_stock_multiplier == 0 || settings.cunning_gold_multiplier == 0
            || !settings.cunning_resale_multiplier.is_finite() || settings.cunning_resale_multiplier <= 0.0 {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.sh_core_shop_must_more").into()));
        }
        for (key, [near, far]) in [("shelf_delivery_radius", settings.shelf_delivery_radius),
            ("caravan_delivery_radius", settings.caravan_delivery_radius)] {
            if near < 0 || far < near {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.sh_core_shop_radius_shall", &[format_args!("{key}")])));
            }
        }
        let sale_multiplier = shop["SALE_MULTIPLIER"].as_f64().filter(|v| v.is_finite() && *v > 0.0)
            .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.sale_multiplier_must_greater_than").into()))?;
        let fine_chance = shop["DEFAULT_FINE_ITEM_CHANCE"].as_f64().filter(|v| (0.0..=1.0).contains(v))
            .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.defaut_fine_item_chance_must").into()))? as f32;
        let call_cooldown_hours = shop["TRIGGER_TRADER_ENCOUNTER_COOLDOWN"].as_str()
            .and_then(super::constants::parse_duration_hours).filter(|v| v.is_finite() && *v >= 0.0)
            .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.scoffs_screeching_speeching").into()))?;
        Ok(Self { settings, sale_multiplier, fine_chance, call_cooldown_hours })
    }
}

impl ResourceCatalog {
    //交易使用当前合并完成的资源目录。
    pub fn shop_rules(&self) -> &ShopRules {
        &self.vanilla.as_ref().expect_text("assets.vanilla.rules_loaded_yet").constants.shop
    }
}

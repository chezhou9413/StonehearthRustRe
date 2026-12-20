use crate::i18n as lang;
use std::{collections::{BTreeMap, BTreeSet}, num::NonZeroU16};
use serde::{Deserialize, Serialize};
mod routes;
mod visitors;
mod goods;
pub use goods::{DisplayPart, DisplaySlot, Exhibit, Wanted};
pub use visitors::{Camp, Garment, Market, MarketEntry, TradeCategory, TradeHistory, TravelerHat, VisitorModel};
mod tricks;
pub mod festival;
pub mod alterations;
pub mod devices;
pub use tricks::{GuestEffect, GuestEffectKind};
pub use routes::{ReturnRoute, ReturnOffer, TradeCampaign};
use crate::{defs::{ResourceCatalog, ResourceId}, error::{AssetError, Result}, manifest::ModRegistry,
    native::Point, settlement_events::EventAction, vfs::ModVfs};

//商人和委托使用完整定义名。保留词典键，在生成来访和委托时才取显示文本。
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct Catalog {
    pub visitors: BTreeMap<String, VisitorModel>,
    pub market: Option<Market>,
    pub traveler_hats: Vec<TravelerHat>,
    pub merchants: BTreeMap<String, Merchant>,
    pub quests: BTreeMap<String, Quest>,
    pub return_routes: BTreeMap<u8, ReturnRoute>,
    pub trade_campaigns: BTreeMap<String, TradeCampaign>,
    pub guest_effects: Vec<GuestEffect>,
    pub scrolls: BTreeMap<ResourceId, [Vec<String>; 3]>,
    pub festivals: BTreeMap<String, festival::Festival>,
    pub directed: BTreeSet<String>,
    pub alterations: alterations::Actions,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Merchant {
    pub female: Option<bool>,
    pub equipment: Vec<String>,
    pub alternates: Vec<String>,
    pub model: Option<String>,
    pub wanted: Vec<Wanted>,
    pub max_wanted: u16,
    pub exhibits: BTreeMap<u8, Exhibit>,
    pub name: String,
    pub title: String,
    pub gold: u32,
    pub min_tier: u8,
    pub stall: Option<ResourceId>,
    pub offers: Vec<(ResourceId, [u16; 2], u16)>,
    pub exclusive_offers: Vec<ExclusiveOffer<ResourceId>>,
    pub buys: Option<BTreeSet<ResourceId>>,
}

//专属摊位按组抽取不同的货品，精良品只对支持品质的商品生效。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExclusiveOffer<I> {
    pub items: Vec<I>,
    pub count: [u16; 2],
    pub max_unique: NonZeroU16,
    pub price_percent: NonZeroU16,
    pub fine_percent: Option<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Quest {
    pub title: String,
    pub description: String,
    pub speaker: String,
    pub min_tier: u8,
    pub deadline_hours: Option<u16>,
    pub repeatable: bool,
    pub recruit: bool,
    pub arrival: Option<Arrival>,
    pub defence: Option<Defence>,
    pub dispatch: Option<Assignment>,
    pub actors: Vec<String>,
    pub camp: Option<Camp>,
    pub guests: Vec<Guest>,
    pub guest_gifts: Vec<GuestGift<ResourceId>>,
    pub welcome: Vec<(ResourceId, u16)>,
    pub upgrade: Option<[ResourceId; 2]>,
    pub portrait: Option<String>,
    pub keep_items: bool,
    pub one_of: Vec<ResourceId>,
    pub wood: u16,
    pub placed: Option<ResourceId>,
    pub prepared_food: u16,
    pub requires: Vec<(ResourceId, u16)>,
    pub rewards: Vec<(ResourceId, u16)>,
    pub gold: u32,
    pub on_complete: Option<String>,
    pub on_failure: Option<String>,
}

//首次来访的筛选条件和等待时间按城镇分别结算。
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Arrival {
    pub kingdom: Option<String>,
    pub group: Option<String>,
    #[serde(default)] pub min_day: u32,
    #[serde(default)] pub min_worth: u32,
    pub hours: Option<[u8; 2]>,
    pub season: Option<u8>,
    pub after: Option<String>,
    pub defended: Option<bool>,
    pub job: Option<crate::vanilla::amberstone::Seat>,
    #[serde(default)] pub require_stock: bool,
    pub delay_hours: [u16; 2],
    pub retry_hours: [u16; 2],
}

//轮流登门的来客各有头像、模型和回礼。
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Guest {
    pub greeting: Option<festival::Page>,
    pub thanks: Option<festival::Page>,
    pub speaker: String,
    pub portrait: String,
    pub model: String,
    pub reward: String,
    pub refusal_minutes: Option<[u16; 2]>,
    pub trick: Option<Trick>,
}

//通用回礼与来客特有的礼物可放在同一组等概率抽取。
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GuestGift<I> {
    pub rolls: [u8; 2],
    pub items: Vec<I>,
    #[serde(default)] pub include_guest: bool,
}

//来客离场造成的短时心情、田地和食物影响。
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Trick {
    pub label: String,
    pub mood: i8,
    pub hours: NonZeroU16,
    #[serde(default)] pub wither_percent: u8,
    #[serde(default)] pub spoil_meat_percent: u8,
    pub effect: Option<GuestEffect>,
    //加载定义时分配的编号需要随存档和联机目录一起保存。
    pub effect_index: Option<u16>,
}

//按已完成波次抽选来袭队伍，和平世界由访客交付推进。
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Defence {
    pub title: String,
    pub marker: String,
    pub ranges: Vec<[u16; 2]>,
    pub waves: u8,
    pub peaceful_points: u8,
    pub cooldown_hours: u16,
    pub interval_hours: [u16; 2],
    pub invasion_hours: Option<[u8; 2]>,
    pub guest_hours: Option<[u8; 2]>,
    #[serde(default)] pub recipes: Vec<String>,
    #[serde(default)] pub briefings: BTreeMap<u8, String>,
    pub parties: Vec<Wave>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Wave {
    pub cleared: [u8; 2],
    pub members: BTreeMap<String, [u8; 2]>,
}

//缴清物资后选派居民，返回时结算经验和剧情。
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Assignment {
    pub seat: crate::vanilla::amberstone::Seat,
    pub hours: [u16; 2],
    pub xp: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Definitions {
    #[serde(default)] alterations: Vec<alterations::Alter<String>>,
    #[serde(default)] festivals: Vec<festival::Festival>,
    #[serde(default)] scrolls: Vec<(String, [Vec<String>; 3])>,
    #[serde(default)] visitors: Vec<visitors::Body>,
    #[serde(default)] markets: Vec<Market>,
    #[serde(default)] traveler_hats: Vec<TravelerHat>,
    #[serde(default)] merchants: Vec<Visitor>,
    #[serde(default)] quests: Vec<Delivery>,
    #[serde(default)] return_routes: Vec<routes::Route>,
    #[serde(default)] trade_campaigns: Vec<routes::Campaign>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Visitor {
    id: String,
    female: Option<bool>,
    #[serde(default)] equipment: Vec<String>,
    #[serde(default)] alternates: Vec<String>,
    model: Option<String>,
    template: Option<String>,
    #[serde(default)] wanted: Vec<goods::Request>,
    max_wanted: Option<u16>,
    #[serde(default)] exhibits: BTreeMap<u8, Exhibit>,
    name: String,
    title: String,
    gold: u32,
    #[serde(default)] min_tier: u8,
    stall: Option<String>,
    offers: Vec<Offer>,
    #[serde(default)] exclusive_offers: Vec<ExclusiveOffer<String>>,
    buys: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Offer {
    item: String,
    count: Quantity,
    price_percent: Option<NonZeroU16>,
}

//固定数量和每次来访抽取的闭区间共用货单。
#[derive(Deserialize)]
#[serde(untagged)]
enum Quantity {
    Fixed(NonZeroU16),
    Range([u16; 2]),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    item: String,
    count: NonZeroU16,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delivery {
    id: String,
    title: String,
    description: String,
    #[serde(default)] speaker: String,
    #[serde(default)] min_tier: u8,
    deadline_hours: Option<NonZeroU16>,
    #[serde(default)] repeatable: bool,
    #[serde(default)] recruit: bool,
    arrival: Option<Arrival>,
    defence: Option<Defence>,
    dispatch: Option<Assignment>,
    #[serde(default)] actors: Vec<String>,
    camp: Option<Camp>,
    #[serde(default)] guests: Vec<Guest>,
    #[serde(default)] guest_gifts: Vec<GuestGift<String>>,
    #[serde(default)] welcome: Vec<Item>,
    upgrade: Option<[String; 2]>,
    portrait: Option<String>,
    #[serde(default)] keep_items: bool,
    #[serde(default)] requires: Vec<Item>,
    #[serde(default)] one_of: Vec<String>,
    wood: Option<NonZeroU16>,
    placed: Option<String>,
    prepared_food: Option<NonZeroU16>,
    #[serde(default)] rewards: Vec<Item>,
    #[serde(default)] gold: u32,
    on_complete: Option<String>,
    on_failure: Option<String>,
}

//按包校验商人、摊位、货品、委托和后继处理器，拒绝含糊的重复货单。
pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry, resources: &ResourceCatalog) -> Result<Catalog> {
    let mut out = Catalog::default();
    for package in registry.summaries() {
        let Some(path) = &package.encounter_defs else { continue };
        let defs: Definitions = registry.definition(vfs, path)?;
        let err = |why: &str| AssetError::Definition(lang::trf("assets.encounters.definition_plot_invalid", &[format_args!("{path}"), format_args!("{why}")]));
        let local = |id: &str| id.split_once(':').is_some_and(|(ns, key)| ns == package.namespace
            && !key.is_empty() && key.len() <= 128 && key.trim() == key && !key.contains([':', '/']));
        let resolve = |s: &str| resources.find(s).ok_or_else(|| err(&lang::trf("assets.encounters.objects_found", &[format_args!("{s}")])));
        for action in defs.alterations {
            out.alterations.add(action, resources, vfs).map_err(|s| err(&s))?;
        }
        for event in defs.festivals {
            if !local(&event.id) || out.festivals.contains_key(&event.id) {
                return Err(err(&lang::trf("assets.encounters.s_festival_invalid_repeated_name", &[format_args!("{}", event.id)])));
            }
            for stage in event.stages.values() {
                if let festival::Stage::Quest { key, .. } = stage { out.directed.insert(key.clone()); }
            }
            out.festivals.insert(event.id.clone(), event);
        }
        for (uri, groups) in defs.scrolls {
            let mut unique = BTreeSet::new();
            if groups.iter().flatten().any(|id| !id.contains(':') || !unique.insert(id)) || unique.is_empty() {
                return Err(err(&lang::trf("assets.encounters.volume_list_formulations_empty_format", &[format_args!("{uri}")])));
            }
            if out.scrolls.insert(resolve(&uri)?, groups).is_some() {
                return Err(err(&lang::trf("assets.encounters.volume_repeated_identification_items", &[format_args!("{uri}")])));
            }
        }
        for market in defs.markets {
            for (id, garment) in &market.apparel {
                if garment.variants.iter().any(|layers| layers.is_empty() || layers.iter().any(|group|
                    group.is_empty() || group.iter().any(|m| !m.is_empty() && !vfs.contains_file(m)))) {
                    return Err(err(&lang::trf("assets.encounters.market_clothing_missing_style_model", &[format_args!("{id}")])));
                }
            }
            if out.market.is_some() || !market.valid(resources) || market.effects.iter().any(|uri| !vfs.contains_file(uri)) {
                return Err(err(lang::tr("assets.encounters.check_market_s_uniqueness_business")));
            }
            out.market = Some(market);
        }
        for hat in defs.traveler_hats {
            if out.traveler_hats.len() >= 255 || hat.models.iter().flatten().any(|m| !vfs.contains_file(m)) {
                return Err(err(lang::tr("assets.encounters.travelers_hats_exceed_lack_models")));
            }
            out.traveler_hats.push(hat);
        }
        for entry in defs.visitors {
            let (model, body) = entry.compile(vfs, registry)?;
            if out.visitors.insert(model.clone(), body).is_some() {
                return Err(err(&lang::trf("assets.encounters.visitor_model_repeated", &[format_args!("{model}")])));
            }
        }
        for route in defs.return_routes {
            let (kingdom, route) = route.compile(resources).map_err(|why| err(&why))?;
            if route.trades.iter().any(|o| o.min_reputation != 0 || o.points != 0) {
                return Err(err(lang::tr("assets.encounters.reputation_only_used_cooperative_merchants")));
            }
            if out.return_routes.insert(kingdom, route).is_some() {
                return Err(err(lang::tr("assets.encounters.only_regular_return_route_same")));
            }
        }
        for c in defs.trade_campaigns {
            if !local(&c.after) || c.title.is_empty() || c.routes.is_empty() || c.milestones.is_empty()
                || c.delay_hours[0] > c.delay_hours[1] || c.cooldown_hours[0] > c.cooldown_hours[1]
                || c.milestones.contains_key(&0) {
                return Err(err(&lang::trf("assets.encounters.cooperation_team_visit_time_reputation", &[format_args!("{}", c.after)])));
            }
            for (points, handler) in &c.milestones {
                if !local(handler) || !resources.native.hooks(Point::Story).iter().any(|h| h.def.id == *handler) {
                    return Err(err(&lang::trf("assets.encounters.achieved_shortage_package_store_processor", &[format_args!("{}", c.after), format_args!("{points}"), format_args!("{handler}")])));
                }
            }
            let mut routes = BTreeMap::new();
            for route in c.routes {
                let (kingdom, route) = route.compile(resources).map_err(|why| err(&why))?;
                if !route.trades.iter().any(|o| o.min_reputation == 0) || route.trades.iter().any(|o| o.points == 0)
                    || routes.insert(kingdom, route).is_some() {
                    return Err(err(&lang::trf("assets.encounters.offer_lacks_initial_grade_reputational", &[format_args!("{}", c.after)])));
                }
            }
            let campaign = TradeCampaign { title: c.title, delay_hours: c.delay_hours, cooldown_hours: c.cooldown_hours,
                milestones: c.milestones, routes };
            if out.trade_campaigns.insert(c.after.clone(), campaign).is_some() {
                return Err(err(&lang::trf("assets.encounters.we_t_open_multiple_lines", &[format_args!("{}", c.after)])));
            }
        }
        for d in defs.merchants {
            if !local(&d.id) || d.min_tier > 3 || (d.offers.is_empty() && d.exclusive_offers.is_empty() && d.template.is_none())
                || d.name.is_empty() || d.title.is_empty() {
                return Err(err(&lang::trf("assets.encounters.check_merchants_identification_name_class", &[format_args!("{}", d.id)])));
            }
            let stall = d.stall.as_deref().map(resolve).transpose()?;
            if stall.is_some_and(|id| resources.get(id).meta.furniture.is_none()) {
                return Err(err(&lang::trf("assets.encounters.booth_must_furnished", &[format_args!("{}", d.id)])));
            }
            let mut seen = BTreeSet::new();
            let mut offers = Vec::new();
            for offer in d.offers {
                let item = resolve(&offer.item)?;
                if !resources.get(item).meta.shop_buyable || !seen.insert(item) {
                    return Err(err(&lang::trf("assets.encounters.commodities_prohibition_sale_repetition", &[format_args!("{}", d.id), format_args!("{}", offer.item)])));
                }
                let range = match offer.count {
                    Quantity::Fixed(n) => [n.get(); 2],
                    Quantity::Range([lo, hi]) if lo <= hi && hi > 0 => [lo, hi],
                    _ => return Err(err(&lang::trf("assets.encounters.commodities_quantity_range_invalid", &[format_args!("{}", d.id), format_args!("{}", offer.item)]))),
                };
                offers.push((item, range, offer.price_percent.map_or(100, NonZeroU16::get)));
            }
            let owned = |id| resources.get(id).uri.split_once(':').is_some_and(|(ns, _)| ns == package.namespace);
            if !d.exclusive_offers.is_empty() && !stall.is_some_and(owned) {
                return Err(err(&lang::trf("assets.encounters.charters_must_bind_stalls", &[format_args!("{}", d.id)])));
            }
            let mut exclusive_offers = Vec::new();
            for group in d.exclusive_offers {
                let [lo, hi] = group.count;
                if lo > hi || hi == 0 || usize::from(group.max_unique.get()) > group.items.len()
                    || group.fine_percent.is_some_and(|n| n > 100) {
                    return Err(err(&lang::trf("assets.encounters.invalid_number_licence_orders_restricted", &[format_args!("{}", d.id)])));
                }
                let mut items = Vec::new();
                for key in group.items {
                    let item = resolve(&key)?;
                    let meta = &resources.get(item).meta;
                    if (!meta.shop_buyable && !owned(item)) || meta.net_worth_gold == 0 || !seen.insert(item) {
                        return Err(err(&lang::trf("assets.encounters.specialized_goods_authorized_sale_lack", &[format_args!("{}", d.id), format_args!("{key}")])));
                    }
                    items.push(item);
                }
                exclusive_offers.push(ExclusiveOffer { items, count: group.count, max_unique: group.max_unique,
                    price_percent: group.price_percent, fine_percent: group.fine_percent });
            }
            let buys = d.buys.map(|keys| keys.into_iter().map(|key| {
                let id = resolve(&key)?;
                if !resources.get(id).meta.shop_sellable { return Err(err(&lang::trf("assets.encounters.we_t_buy", &[format_args!("{key}")]))); }
                Ok(id)
            }).collect::<Result<BTreeSet<_>>>()).transpose()?;
            if let Some(model) = &d.model && !out.visitors.contains_key(model) {
                return Err(err(&lang::trf("assets.encounters.businessman_visitors_model_registered", &[format_args!("{}", d.id), format_args!("{model}")])));
            }
            if let Some(template) = &d.template {
                let doc = registry.load_merged_json(vfs, template)?;
                exclusive_offers.extend(goods::template(&d.id, &doc, resources)?);
            }
            if d.exhibits.iter().any(|(tier, e)| !(1..=3).contains(tier) || !e.valid(vfs)) {
                return Err(err(&lang::trf("assets.encounters.businessman_shelf_display_model_invalid", &[format_args!("{}", d.id)])));
            }
            let wanted = d.wanted.into_iter().map(|entry| entry.compile(resources))
                .collect::<Result<Vec<_>>>()?.into_iter().filter(|w| !w.items.is_empty()).collect();
            if d.alternates.iter().any(|model| !out.visitors.contains_key(model)) {
                return Err(err(&lang::trf("assets.encounters.businessman_candidate_registered", &[format_args!("{}", d.id)])));
            }
            let def = Merchant { model: d.model, name: d.name, title: d.title, gold: d.gold, min_tier: d.min_tier, stall, offers,
                equipment: d.equipment, alternates: d.alternates, female: d.female,
                exclusive_offers, buys, wanted, max_wanted: d.max_wanted.unwrap_or(u16::MAX), exhibits: d.exhibits };
            if out.merchants.insert(d.id.clone(), def).is_some() { return Err(err(&lang::trf("assets.encounters.businessman_repeats", &[format_args!("{}", d.id)]))); }
        }
        for mut d in defs.quests {
            if !local(&d.id) || d.min_tier > 3 || d.title.is_empty()
                || (d.requires.is_empty() && d.one_of.is_empty() && d.wood.is_none() && d.prepared_food.is_none() && d.upgrade.is_none()) {
                return Err(err(&lang::trf("assets.encounters.inspection_commissioned_identification_title_urb", &[format_args!("{}", d.id)])));
            }
            let valid_job = |seat: &crate::vanilla::amberstone::Seat| seat.job.as_ref().is_some_and(|job|
                resources.vanilla.as_ref().is_some_and(|v| (0..3).any(|k|
                    v.jobs.get(k, job).is_some_and(|j| j.max_level >= seat.job_level))));
            if d.arrival.as_ref().is_some_and(|a| a.hours.is_some_and(|[lo, hi]| lo > hi || hi > 23)
                || a.kingdom.as_ref().is_some_and(|id| !resources.vanilla.as_ref().is_some_and(|v|
                    v.kingdoms.iter().any(|k| k.id == *id) || v.ecology.kingdoms.iter().any(|k| k.kingdom_uri == *id)))
                || a.season.is_some_and(|s| s > 3) || a.delay_hours[0] > a.delay_hours[1]
                || a.group.as_ref().is_some_and(|g| g.is_empty() || d.deadline_hours.is_none()
                    || d.actors.len() != 1 || !d.guests.is_empty() || d.camp.is_some()
                    || out.visitors.get(&d.actors[0]).is_none_or(|body| body.stay.is_none()))
                || a.retry_hours[0] == 0 || a.retry_hours[0] > a.retry_hours[1]
                || a.job.as_ref().is_some_and(|s| !valid_job(s))) {
                return Err(err(&lang::trf("assets.encounters.quest_terms_visit_duration_visit", &[format_args!("{}", d.id)])));
            }
            if d.dispatch.as_ref().is_some_and(|s| s.hours[0] == 0 || s.hours[0] > s.hours[1]
                || !valid_job(&s.seat) || d.recruit || d.gold > 0 || !d.rewards.is_empty() || !d.guests.is_empty() || d.upgrade.is_some()) {
                return Err(err(&lang::trf("assets.encounters.quest_invalidity_dispatch_time_occupation", &[format_args!("{}", d.id)])));
            }
            let mut portraits = BTreeSet::new();
            if d.guests.iter().any(|g| g.greeting.as_ref().is_some_and(|p| !p.valid(vfs) || p.choices.len() != 2)
                || g.thanks.as_ref().is_some_and(|p| !p.valid(vfs) || p.choices.len() != 1)) {
                return Err(err(&lang::trf("assets.encounters.quest_client_s_answer_invalid", &[format_args!("{}", d.id)])));
            }
            if let Some(f) = &d.defence {
                if f.invasion_hours.iter().chain(&f.guest_hours).flatten().any(|&h| h > 23)
                    || f.briefings.iter().any(|(&n, msg)| n == 0 || n >= f.waves || msg.is_empty()) {
                    return Err(err(&lang::trf("assets.encounters.invalid_arrival_period_stage_hint", &[format_args!("{}", d.id)])));
                }
                if d.repeatable || f.waves == 0 || f.peaceful_points == 0 || f.ranges.is_empty() || !vfs.contains_file(&f.marker)
                    || f.interval_hours[0] == 0 || f.interval_hours[1] < f.interval_hours[0]
                    || f.ranges.iter().any(|[lo, hi]| *lo == 0 || lo >= hi || *hi > 256)
                    || (0..f.waves).any(|n| !f.parties.iter().any(|w| w.cleared[0] <= n && n <= w.cleared[1])) {
                    return Err(err(&lang::trf("assets.encounters.invalid_defensive_location_wavelength_interval", &[format_args!("{}", d.id)])));
                }
                for wave in &f.parties {
                    if wave.members.is_empty() || wave.members.iter().any(|(uri,[lo,hi])| lo > hi || *hi == 0
                        || !resources.creatures.spawns.contains_key(uri)) {
                        return Err(err(&lang::trf("assets.encounters.member_number_incoming_members_valid", &[format_args!("{}", d.id)])));
                    }
                }
            }
            for g in &mut d.guests {
                resolve(&g.reward)?;
                if g.refusal_minutes.is_some_and(|[lo, hi]| hi < lo || hi == 0 || !out.visitors.contains_key(&g.model)) {
                    return Err(err(&lang::trf("assets.encounters.visitors_lack_walking_definition_invalid", &[format_args!("{}", g.speaker)])));
                }
                if g.trick.as_ref().is_some_and(|t| t.effect_index.is_some()) {
                    return Err(err(&lang::trf("assets.encounters.visitor_effect_number_assigned_loader", &[format_args!("{}", d.id)])));
                }
                if let Some(trick) = &mut g.trick && let Some(effect) = &trick.effect {
                    effect.validate(vfs).map_err(|why| err(&lang::trf("assets.encounters.visitors", &[format_args!("{}", d.id), format_args!("{}", g.speaker), format_args!("{why}")])))?;
                    trick.effect_index = Some(u16::try_from(out.guest_effects.len()).map_err(|_| err(lang::tr("assets.encounters.visitors_too_effective")))?);
                    out.guest_effects.push(effect.clone());
                }
                if g.trick.as_ref().is_some_and(|t| t.label.is_empty() || t.wither_percent > 100 || t.spoil_meat_percent > 100) {
                    return Err(err(&lang::trf("assets.encounters.punishment_visitors_longer_valid", &[format_args!("{}", d.id)])));
                }
                if !portraits.insert(&g.portrait) || g.speaker.is_empty() || !vfs.contains_file(&g.portrait)
                    || !vfs.contains_file(&g.model) {
                    return Err(err(&lang::trf("assets.encounters.quest_visitors_lack_resources_duplicated", &[format_args!("{}", d.id), format_args!("{}", g.speaker)])));
                }
            }
            let mut guest_gifts = Vec::new();
            for gift in d.guest_gifts {
                let [lo, hi] = gift.rolls;
                if d.guests.is_empty() || hi == 0 || lo > hi || gift.items.is_empty() {
                    return Err(err(&lang::trf("assets.encounters.could_close_temporary_folder_s", &[format_args!("{}", d.id)])));
                }
                let items = gift.items.iter().map(|s| resolve(s)).collect::<Result<_>>()?;
                guest_gifts.push(GuestGift { rolls: gift.rolls, items, include_guest: gift.include_guest });
            }
            let placed = d.placed.as_deref().map(resolve).transpose()?;
            if placed.is_some_and(|id| resources.get(id).meta.furniture.is_none()) {
                return Err(err(&lang::trf("assets.encounters.quest_specified_items_cannot_placed", &[format_args!("{}", d.id)])));
            }
            let upgrade = if let Some([old, new]) = &d.upgrade {
                let pair = [resolve(old)?, resolve(new)?];
                let [before, after] = pair.map(|id| &resources.get(id).meta);
                if old == new || before.storage.is_some() || after.storage.is_some()
                    || pair.iter().any(|id| resources.mechanical.contains_key(id))
                    || !before.furniture.as_ref().zip(after.furniture.as_ref()).is_some_and(|(a, b)|
                        a.footprint == b.footprint && a.workshop.is_none() && b.workshop.is_none()) {
                    return Err(err(&lang::trf("assets.encounters.quest_only_situ_upgrades_same", &[format_args!("{}", d.id)])));
                }
                Some(pair)
            } else { None };
            for file in d.actors.iter().chain(&d.portrait) {
                if !vfs.contains_file(file) { return Err(err(&lang::trf("assets.encounters.quest_lack_resources", &[format_args!("{}", d.id), format_args!("{file}")]))); }
            }
            if let Some(camp) = &d.camp {
                if d.arrival.as_ref().and_then(|a| a.after.as_ref()).is_none()
                    || d.actors.iter().any(|model| !out.visitors.contains_key(model)) || !d.guests.is_empty()
                    || !camp.valid(vfs, d.actors.len()) {
                    return Err(err(&lang::trf("assets.encounters.quest_visitor_camps_teams_pre", &[format_args!("{}", d.id)])));
                }
            }
            for handler in d.on_complete.iter().chain(&d.on_failure) {
                if !local(handler) || !resources.native.hooks(Point::Story).iter().any(|h| h.def.id == *handler) {
                    return Err(err(&lang::trf("assets.encounters.quest_missing_package_store_processor", &[format_args!("{}", d.id), format_args!("{handler}")])));
                }
            }
            let list = |items: Vec<Item>| -> Result<Vec<_>> {
                let mut seen = BTreeSet::new();
                items.into_iter().map(|row| {
                    let item = resolve(&row.item)?;
                    if !seen.insert(item) { return Err(err(&lang::trf("assets.encounters.quest_repeat", &[format_args!("{}", d.id), format_args!("{}", row.item)]))); }
                    Ok((item, row.count.get()))
                }).collect()
            };
            let one_of = d.one_of.iter().map(|s| resolve(s)).collect::<Result<Vec<_>>>()?;
            if one_of.iter().collect::<BTreeSet<_>>().len() != one_of.len()
                || (d.arrival.as_ref().is_some_and(|a| a.require_stock) && (!one_of.is_empty() || d.wood.is_some() || d.prepared_food.is_some())) {
                return Err(err(&lang::trf("assets.encounters.quest_optional_varieties_duplicate_require", &[format_args!("{}", d.id)])));
            }
            let def = Quest { title: d.title, description: d.description, speaker: d.speaker, min_tier: d.min_tier,
                deadline_hours: d.deadline_hours.map(NonZeroU16::get), repeatable: d.repeatable, recruit: d.recruit,
                arrival: d.arrival, defence: d.defence, dispatch: d.dispatch, actors: d.actors, portrait: d.portrait, keep_items: d.keep_items,
                guests: d.guests, guest_gifts, camp: d.camp, welcome: list(d.welcome)?, upgrade,
                one_of, placed, wood: d.wood.map_or(0, NonZeroU16::get), prepared_food: d.prepared_food.map_or(0, NonZeroU16::get),
                requires: list(d.requires)?, rewards: list(d.rewards)?, gold: d.gold,
                on_complete: d.on_complete, on_failure: d.on_failure };
            if out.quests.insert(d.id.clone(), def).is_some() { return Err(err(&lang::trf("assets.encounters.entrust_duplicates", &[format_args!("{}", d.id)]))); }
        }
    }
    for (id, def) in &out.merchants {
        if def.equipment.iter().any(|key| !out.market.as_ref().is_some_and(|m| m.apparel.contains_key(key))) {
            return Err(AssetError::InvalidEvent(lang::trf("assets.encounters.businessman_unregistered_clothing", &[format_args!("{id}")])));
        }
    }
    if let Some(market) = &out.market
        && let Some(id) = market.merchants.keys().chain(market.event_stops.values()).find(|id| !out.merchants.contains_key(*id)) {
        return Err(AssetError::InvalidEvent(lang::trf("assets.encounters.market_dealer_unregistered", &[format_args!("{id}")])));
    }
    for route in out.return_routes.values().chain(out.trade_campaigns.values().flat_map(|c| c.routes.values())) {
        if let Some(model) = &route.model && !out.visitors.contains_key(model) {
            return Err(AssetError::InvalidEvent(lang::trf("assets.encounters.revisited_unregistered_visitor_model_businessman", &[format_args!("{model}")])));
        }
    }
    for festival in out.festivals.values() {
        festival.validate(vfs, resources, &out).map_err(AssetError::Definition)?;
    }
    for key in out.trade_campaigns.keys() {
        if !out.quests.contains_key(key) {
            return Err(AssetError::InvalidEvent(lang::trf("assets.encounters.s_lack_access_cooperative_team", &[format_args!("{key}")])));
        }
    }
    for (key, def) in &out.quests {
        let mut link = def.arrival.as_ref().and_then(|a| a.after.as_ref());
        if def.arrival.as_ref().is_some_and(|a| a.defended.is_some())
            && link.and_then(|id| out.quests.get(id)).is_none_or(|d| d.defence.is_none()) {
            return Err(AssetError::InvalidEvent(lang::trf("assets.encounters.quest_pre_design_tasks_assigned", &[format_args!("{key}")])));
        }
        let mut seen = BTreeSet::new();
        while let Some(prev) = link {
            if !seen.insert(prev) || !out.quests.contains_key(prev) {
                return Err(AssetError::InvalidEvent(lang::trf("assets.encounters.quest_loss_loop_front_sequent", &[format_args!("{key}"), format_args!("{prev}")])));
            }
            link = out.quests[prev].arrival.as_ref().and_then(|a| a.after.as_ref());
        }
    }
    for node in &resources.settlement_events {
        match &node.action {
            EventAction::Delivery { quest } if !out.quests.contains_key(quest) =>
                return Err(AssetError::InvalidEvent(lang::trf("assets.encounters.quote_unknown_commission", &[format_args!("{}", node.id), format_args!("{quest}")]))),
            EventAction::Delivery { quest } if out.quests[quest].arrival.is_some() =>
                return Err(AssetError::InvalidEvent(lang::trf("assets.encounters.t_just_launch_automatic_visit", &[format_args!("{}", node.id), format_args!("{quest}")]))),
            EventAction::Merchant { merchant } if !out.merchants.contains_key(merchant) =>
                return Err(AssetError::InvalidEvent(lang::trf("assets.encounters.quote_unknown_businessman", &[format_args!("{}", node.id), format_args!("{merchant}")]))),
            _ => {}
        }
    }
    devices::prepare(&mut out, resources, vfs)?;
    Ok(out)
}

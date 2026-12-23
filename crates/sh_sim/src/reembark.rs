use sh_assets::i18n as lang;
mod archive;
pub use archive::{crew_saved, list_reembark_crews, reembark_dir, store_crew};
mod cargo;
mod farewell;
pub use cargo::crew_supplies;
mod invitation;
pub(crate) use farewell::Farewell;
pub use farewell::FarewellProgress;

use std::collections::HashSet;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::combat::EquippedGear;
use crate::embark::{CitizenGender, TraitId};
use crate::entity::{CitizenRace, OutfitStyle};
use crate::jobs::JobId;
use crate::storage::ItemQuality;
use crate::world::GameWorld;

//再出发时继承的居民档案，包含职业经历、能力和装备。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReEmbarkCitizen {
    pub name: String,
    pub role: String,
    pub race_idx: u8,
    pub race_id: String,
    pub outfit_idx: u8,
    pub occupation: JobId,
    pub job_level: u8,
    #[serde(default)]
    pub job_xp: f32,
    pub attributes: crate::entity::AttributeRolls,
    pub protection_ticks: Vec<u32>,
    #[serde(default = "default_work_speed")]
    pub work_speed: f32,
    pub job_levels_history: Vec<u8>,
    //只保留离岗职业尚未用于升级的经验。
    #[serde(default)]
    pub job_xp_history: std::collections::BTreeMap<usize, f32>,
    pub allowed_jobs: Option<Vec<JobId>>,
    pub female: bool,
    pub mind: u8,
    pub body: u8,
    pub spirit: u8,
    pub appearance_id: usize,
    pub traits: Vec<u8>,
    pub extra_traits: Vec<String>,
    pub preferences: crate::survival::ItemPreferences,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preference_uris: Vec<String>,
    pub work_orders: crate::jobs::WorkOrderFlags,
    pub social_satisfaction: f32,
    pub gear: EquippedGear,
    pub titles: Option<crate::titles::Record>,
    pub item_titles: std::collections::BTreeMap<usize, crate::titles::Record>,
}

//远征清单按品种和品质分行，同一物品可带不同档次。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReEmbarkItem {
    pub key: String,
    pub quality: ItemQuality,
    pub count: u32,
}

//早期远征档只保存等级，沿用当时导入居民的基础效率。
fn default_work_speed() -> f32 { 1.1 }

pub const CREW_LIMIT: usize = 3;
pub const CARGO_LIMIT: u32 = 10;
pub const GOLD_BAG: &str = "reembark:gold_bag";
pub const GOLD_PER_BAG: u32 = 500;

//区分职业信物和普通物品的库存键。
pub fn cargo_talisman(resources: &sh_assets::defs::ResourceCatalog, key: &str) -> Option<JobId> {
    JobId::from_index(resources, key.strip_prefix("talisman:")?.parse().ok()?)
}

//三级城镇派出的远征队档案。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReEmbarkCrew {
    pub occupations: Vec<(String, bool, bool)>,
    pub id: String,
    pub origin_town: String,
    pub kingdom_idx: u8,
    pub saved_unix_secs: u64,
    pub citizens: Vec<ReEmbarkCitizen>,
    pub items: Vec<ReEmbarkItem>,
    pub unlocked_recipes: Vec<String>,
    pub unlocked_crops: Vec<String>,
}

//单机先写入队伍档案，写入成功后才开始送别。
pub fn export_reembark_crew(
    project_root: &Path,
    world: &mut GameWorld,
    owner: u8,
    selected_citizen_ids: &[u32],
    selected_items: Vec<ReEmbarkItem>,
) -> Result<ReEmbarkCrew, String> {
    assemble_crew(world, owner, selected_citizen_ids, selected_items, Some(project_root))
}

//客机在保存前断线时，重连后可以取回同一份档案，不再结算一次远征。
pub fn prepare_crew(world: &mut GameWorld, owner: u8, selected_citizen_ids: &[u32], selected_items: Vec<ReEmbarkItem>) -> Result<ReEmbarkCrew, String> {
    let crew = assemble_crew(world, owner, selected_citizen_ids, selected_items, None)?;
    world.remote_crews.insert(owner, crew.clone());
    Ok(crew)
}

impl GameWorld {
    //远征档案不放进全员可见的城镇快照，只在本人重新连入时发送。
    pub fn remote_crew(&self, owner: u8) -> Option<&ReEmbarkCrew> {
        self.remote_crews.get(&owner)
    }
}

//选择窗口和最终出发共用城镇等级、邀请时间与对话进度。
pub fn departure_town(world: &GameWorld, owner: u8) -> Result<&crate::ConnectedPlayer, String> {
    let town = world.players.iter().find(|p| p.player_id == owner).ok_or(lang::tr("sim.reembark.i_t_find_town"))?;
    let cur_tier = if owner == 0 { world.town_progression.tier } else { town.town_tier };
    if cur_tier < 3 && !world.kingdom_profile(owner).is_some_and(|k| k.travel_stall.is_some()) {
        return Err(lang::tr("sim.reembark.we_need_get_level_temple").into());
    }
    let wait = world.reembark_wait(owner).ok_or(lang::tr("sim.reembark.further_invitations_leave_have_received"))?;
    if wait > 0.0 {
        return Err(lang::trf("sim.reembark.we_ll_have_wait_until", &[format_args!("{wait:.1}")]));
    }
    if !world.town(owner).town_progression.reembark_met_mer || world.reembark_notice(owner).is_none() {
        return Err(lang::tr("sim.reembark.please_respond_mel_s_visit").into());
    }
    Ok(town)
}

//物资装载期间居民仍会生病或离队，提交时再次检查人选。
pub fn can_depart(world: &GameWorld, owner: u8, c: &crate::Citizen) -> bool {
    c.owner == owner && c.race != CitizenRace::Construct && !c.is_incapacitated() && !world.campaigns.titan.snared(c.id)
        && !world.is_child(c) && !world.is_temporary_ally(c) && !world.on_expedition(c) && c.pending_promotion().is_none()
        && !matches!(c.task, crate::CitizenTask::Promoting { .. } | crate::CitizenTask::DepartTown { .. })
}

//确认时保存队员和物资清单，欢送结束后再从原城结算。
fn assemble_crew(
    world: &mut GameWorld,
    owner: u8,
    selected_citizen_ids: &[u32],
    selected_items: Vec<ReEmbarkItem>,
    project_root: Option<&Path>,
) -> Result<ReEmbarkCrew, String> {
    let town = departure_town(world, owner)?;
    if selected_citizen_ids.is_empty() || selected_citizen_ids.len() > CREW_LIMIT {
        return Err(lang::tr("sim.reembark.please_choose_one_three_hearthlings").into());
    }
    let mut chosen = Vec::new();
    let mut seen = HashSet::new();
    for &cid in selected_citizen_ids {
        if !seen.insert(cid) {
            return Err(lang::tr("sim.reembark.same_resident_only_choose_once").into());
        }
        let citizen = world.citizens.iter().find(|c| c.id == cid && can_depart(world, owner, c))
            .ok_or(lang::tr("sim.reembark.chosen_hearthlings_longer_able_leave"))?;
        chosen.push(citizen);
    }
    cargo::validate(world, owner, &selected_items)?;
    let citizens = chosen
        .into_iter()
        .map(|c| {
            let (preferences, preference_uris) = c.preferences.for_journey(&world.resources);
            let [mind, body, spirit] = c.unblessed_attributes();
            ReEmbarkCitizen {
                name: c.name.clone(),
                role: c.role.clone(),
                race_idx: c.race.index(),
                race_id: c.race.id(world.resources.vanilla.as_ref().unwrap()).into(),
                outfit_idx: c.outfit_style as u8,
                occupation: c.job,
                job_level: c.job_level,
                job_xp: c.job_xp,
                attributes: c.attributes,
                protection_ticks: c.protection_ticks.clone(),
                work_speed: c.work_speed,
                job_levels_history: c.job_levels_history.clone(),
                job_xp_history: c.job_xp_history.clone(),
                allowed_jobs: c.allowed_jobs.clone(),
                female: c.gender == CitizenGender::Female,
                //神龛祝福归原城镇所有，带走的是居民基础属性。
                mind, body, spirit,
                appearance_id: c.appearance_id,
                traits: c
                    .traits
                    .iter()
                    .filter_map(|t| TraitId::ALL.iter().position(|x| x == t).map(|i| i as u8))
                    .collect(),
                extra_traits: c.extra_traits.clone(),
                preferences,
                preference_uris,
                //外援的临时分工留在雇主城镇，新营地沿用居民在家时的分工。
                work_orders: if c.working_for.is_some() {
                    c.saved_work_orders.get(owner as usize).copied().flatten().unwrap_or(c.work_orders)
                } else { c.work_orders },
                social_satisfaction: c.social_satisfaction,
                titles: world.title_record(sh_assets::components::Kind::Citizen, c.id).cloned(),
                item_titles: c.gear.slots.iter().enumerate().filter_map(|(slot, g)| {
                    let id = g.as_ref()?.component_id?;
                    Some((slot, world.title_record(sh_assets::components::Kind::Object, id.get())?.clone()))
                }).collect(),
                gear: {
                    //署名索引只在原城有效，远征档案不保存物品作者。
                    let mut gear = c.gear.clone();
                    gear.promotion_tool_maker = None;
                    gear.promotion_component = None;
                    for item in gear.slots.iter_mut().flatten() { item.maker = None; item.component_id = None; }
                    gear
                },
            }
        })
        .collect();

    let mut unlocked_recipes: Vec<String> = world.town(owner).unlocked_recipes.iter().cloned().collect();
    unlocked_recipes.sort();
    //农夫手动解锁的作物随队伍传承，王国自带的初始种子由新城决定。
    let initial = world.resources.vanilla.as_ref()
        .map(|v| v.initial_crops(town.kingdom_idx, town.kingdom_profile));
    let mut unlocked_crops: Vec<_> = world.town(owner).unlocked_crops.iter()
        .filter(|key| initial.is_none_or(|defaults| !defaults.contains(*key))).cloned().collect();
    unlocked_crops.sort();

    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e| e.to_string())?;
    let id = format!("reembark_{}", now.as_nanos());
    let crew = ReEmbarkCrew {
        occupations: world.resources.vanilla.as_ref().map(|v| v.jobs.extensions.clone()).unwrap_or_default(),
        id,
        origin_town: town.town_name.clone(),
        kingdom_idx: town.kingdom_idx,
        saved_unix_secs: now.as_secs(),
        citizens,
        items: selected_items,
        unlocked_recipes,
        unlocked_crops,
    };

    if let Some(root) = project_root {
        store_crew(root, &crew)?;
    }
    world.finish_reembark(owner);
    world.begin_farewell(owner, selected_citizen_ids, crew.items.clone());
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    world.refresh_player_summaries();
    Ok(crew)
}

impl ReEmbarkCitizen {
    //还原出发时的种族。
    pub fn race(&self) -> CitizenRace {
        CitizenRace::from_index(self.race_idx)
    }

    //还原出发时的服装风格。
    pub fn outfit(&self) -> OutfitStyle {
        OutfitStyle::from_index(self.outfit_idx)
    }

    //确定新城落地后的当前职业。
    pub fn job(&self) -> JobId {
        self.occupation
    }
}

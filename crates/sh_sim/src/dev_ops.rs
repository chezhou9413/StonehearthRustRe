use sh_assets::i18n as lang;
use glam::IVec2;
use sh_assets::palette::Season;
use crate::ecology::{CritterKind, LivestockKind};

use crate::building::{ConstructionPhase, PlacedFurniture};
use crate::campaigns::CampKind;
use crate::VoxelMaterial;
use crate::ecology::WeatherKind;
use crate::farming::FarmPlotState;
use crate::jobs::JobId;
use crate::resources::SimEvent;
use crate::survival::{compute_town_morale, compute_town_net_worth, upsert_thought};
use crate::world::GameWorld;

mod units;
pub use units::{DevAttribute, DevUnit};

mod catalog;
mod index;
mod api;
mod summon;
pub use api::Operation;

//首个生成的实体编号、实际数量和操作提示。地形操作没有实体编号。
pub type Applied = Result<(u32, usize, String), String>;
pub use index::{CatalogIndex, MonsterEntry, DropEntry};
mod scenery;
mod spawn;
mod place;
mod edit;
pub use catalog::*;
pub use scenery::*;

#[derive(Debug, Clone)]
pub enum DevAction {
    AddGold(u32),
    DropResource(&'static str, usize),
    GrantAllCrafted(u32),
    GrantAllTalismans(u32),
    Unlock(JobId, String),
    SpawnCitizens(usize),
    // 调试动作：直接生成一名已入职指定职业的居民（步兵、骑士、弓箭手等），跳过信物和转职流程。
    SpawnJobCitizen(JobId),
    HealAndBuffAll,
    LevelUpCitizen(u32),
    LevelUpAllCitizens,
    MaxCitizenExperience(u32),
    MaxAllExperience,
    ForceJob(u32, JobId),
    AdjustAttribute(u32, DevAttribute, i8),
    AddTrait(u32, String),
    RemoveTrait(u32, String),
    KillUnit(DevUnit),
    FinishAllBuildings,
    FinishAllFurniture,
    MatureAllCrops,
    ForceDailyReport,
    SummonTrader,
    SpawnCamp(CampKind),
    RingTitanGong,
    ClearAllHostiles,
    SetWeather(WeatherKind),
    SetSeason(Season),
    SetTimeOfDay(f32),
    AdvanceOneDay,
    KillCitizenOrHeal(u32, bool),
    FinishSingleBuilding(u32),
    DumpWorldDiagnostics,
    // 自定义全能修改：改居民三属性、数值、全局伤害与穿甲、飘字开关、一键挖矿。
    SetCitizenAttr(u32, u8, u8, u8),
    SetCitizenStat(u32, &'static str, f32),
    SetGearStat(u32, &'static str, f32),
    SetDamageMult(f32),
    SetPierceBonus(f32),
    ToggleDamageNumbers,
    //上帝模式村民制作免材料（同步客户端上帝模式开关）
    SetFreeCraft(bool),
    FinishAllMining,
    // 创造物品栏：按完整物品代码生成任意物品或家具到指定地面格附近，附带品级（1~4），仅作用于当前存档。
    // 末位 true 表示强制按「物品」取出（家具/门窗/机关也掉成可捡起的一件），false 时家具照旧直接落地建成。
    SpawnCatalogItem(String, u32, Option<glam::IVec3>, u8, f32, bool),
    // 创造物品栏：按怪物种类序号在指定地面格刷出敌对单位，可带自定义属性与掉落。
    SpawnMonster(usize, Option<glam::IVec3>, Option<DevMonsterConfig>),
    // 创造物品栏：按活体代码刷出鱼、野生小动物、洞穴亚种或牲畜，鱼会自动找附近水面；战斗宠物附带属性设定。
    SpawnCreature(String, u32, Option<glam::IVec3>, Option<DevCreatureConfig>),
    // 创造物品栏：按植株代码在指定地面格种出真植株（树、灌木、花草、作物、菌菇等）。
    SpawnPlant(String, u32, Option<glam::IVec3>, f32),
    // 创造物品栏：按营地建筑代码在指定地面格摆出一座可选中、可拆除的敌对营地建筑。
    SpawnCampProp(String, Option<glam::IVec3>, f32),
    // 创造物品栏：按彩蛋地标代码把整座地标画刷直接刻进地形（含自带遗迹/建筑/宝箱等）。
    SpawnLandmark(String, Option<glam::IVec3>, f32),
}

impl GameWorld {
    //创建后在同一帧完成转职和装备登记。
    fn dev_resident(&mut self, job: JobId) -> Applied {
        let name = lang::trf("sim.dev_ops.debug_hearthlings", &[format_args!("{}", self.citizens.len() + 1)]);
        if job != JobId::Worker && !self.job_definition(0, job).is_some_and(|j| j.display_order > 0 && j.talisman_resource.is_some()) {
            return Err(lang::tr("sim.dev_ops.definition_tool_profession_current_kingdom").into());
        }
        let job_name = self.job_display_name(0, job).to_string();
        //先按普通工人落地，再走一次强制转职：立刻换装并领齐该职业的默认装备，等级从 1 级开始。
        let Some(id) = self.spawn_single_citizen(0, name.clone(), job_name.clone()) else {
            return Err("找不到新居民的出生位置".into());
        };
        if job != JobId::Worker {
            let forced = self.dev_force_job(id, job);
            if !self.citizens.iter().any(|c| c.id == id && c.job == job) {
                self.refresh_player_summaries();
                return Err(forced);
            }
        }
        self.refresh_player_summaries();
        Ok((id, 1, format!("已创建{job_name} {name}（#{id}）")))
    }

    //开发者治疗也要释放救援者和病床，避免恢复后遗留护理预约。
    fn restore_citizen_vitals(&mut self, i: usize) {
        let max_guts = self.resources.max_guts();
        if self.citizens[i].is_incapacitated() {
            crate::survival_tasks::restore_guts(self, i, max_guts);
        }
        let c = &mut self.citizens[i];
        c.hp = c.max_hp;
        c.guts = max_guts;
        c.food_energy = c.max_food_energy(self.resources.meal_rules());
        c.sleepiness = 0.0;
    }

    //调试指令没有接收者参数，只能给房主城镇授予已登记的作物或配方。
    fn dev_unlock(&mut self, job: JobId, key: String) -> String {
        if job == JobId::Farmer {
            let Some(id) = self.crops.find(&key) else { return lang::trf("sim.dev_ops.crops_found", &[format_args!("{key}")]) };
            if self.crop_known(0, &key) { return lang::tr("sim.dev_ops.we_ve_got_crop_our").into(); }
            self.unlock_crop_for(0, &key);
            return lang::trf("sim.dev_ops.unlocked_crops", &[format_args!("{}", self.crops.get(id).display_name)]);
        }
        let name = self.dev_locked_recipes().find(|r| r.job == job && r.id == key).map(|r| r.name.clone());
        let Some(name) = name else { return lang::tr("sim.dev_ops.city_mastered_recipe_profession_matching").into() };
        if !self.unlock_recipe_for(0, &key) { return lang::trf("sim.dev_ops.city_t_unlock_recipe", &[format_args!("{key}")]) }
        lang::trf("sim.dev_ops.unlocked_formulation", &[format_args!("{name}")])
    }

    //执行调试指令并返回可供界面和日志显示的结果。
    pub fn execute_dev_action(&mut self, action: DevAction) -> String {
        match action {
            DevAction::Unlock(job, key) => self.dev_unlock(job, key),
            DevAction::ForceJob(id, job) => self.dev_force_job(id, job),
            DevAction::AdjustAttribute(id, attribute, step) => self.dev_adjust_attribute(id, attribute, step),
            DevAction::AddTrait(id, uri) => self.dev_edit_trait(id, uri, true),
            DevAction::RemoveTrait(id, uri) => self.dev_edit_trait(id, uri, false),
            DevAction::KillUnit(target) => self.dev_kill_unit(target),
            DevAction::AddGold(amount) => {
                self.gold = self.gold.saturating_add(amount);
                self.refresh_player_summaries();
                lang::trf("sim.dev_ops.increased_gold_coin_current_g", &[format_args!("{amount}"), format_args!("{}", self.gold)])
            }
            DevAction::DropResource(key, count) => {
                if let Some(rid) = self.resources.find(key) {
                    let cx = self.camp_center.x.floor() as i32;
                    let cz = self.camp_center.z.floor() as i32;
                    self.spawn_resource_drops(IVec2::new(cx, cz), rid, count);
                    lang::trf("sim.dev_ops.already_camp_resources", &[format_args!("{count}"), format_args!("{key}")])
                } else {
                    lang::trf("sim.dev_ops.drop_failed_resource_keys_found", &[format_args!("{key}")])
            }
            }
            DevAction::GrantAllCrafted(amount) => {
                //按本城实际工坊目录发放。同一成品只记一次，转职信物由独立按钮发放。
                let mut items = std::collections::BTreeSet::new();
                for job in JobId::crafters(&self.resources) {
                    for recipe in self.workshop_recipes(0, job) {
                        for &(id, _) in &recipe.produces {
                            let item = self.resources.get(id);
                            if item.meta.talisman_job.is_none() { items.insert(item.key.clone()); }
                        }
                    }
                }
                let n = items.len();
                for item in items {
                    let count = self.crafted_items.entry(item).or_default();
                    *count = count.saturating_add(amount);
                }
                self.ledger.mark_dirty();
                self.reconsider_workshops(0);
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
                lang::trf("sim.dev_ops.s_distributed_city_unlocked_workshop", &[format_args!("{n}"), format_args!("{amount}")])
            }
            DevAction::GrantAllTalismans(amount) => {
                let resources = std::sync::Arc::clone(&self.resources);
                for job in JobId::all(&resources) {
                    if job != JobId::Worker {
                        self.drop_promotion_tools(0, job, amount, Default::default());
                    }
                }
                lang::trf("sim.dev_ops.full_career_transfer_letters_issued", &[format_args!("{amount}")])
            }
            DevAction::SpawnCitizens(count) => {
                let mut ok = 0;
                for i in 0..count {
                    if self
                        .spawn_single_citizen(0, lang::trf("sim.dev_ops.debug_hearthlings", &[format_args!("{}", self.citizens.len() + 1 + i)]), lang::tr("sim.dev_ops.worker").into())
                        .is_some()
                    {
                        ok += 1;
                    }
                }
                self.refresh_player_summaries();
                lang::trf("sim.dev_ops.generated_new_hearthlings_current_total", &[format_args!("{ok}"), format_args!("{count}"), format_args!("{}", self.citizens.len())])
            }
            DevAction::SpawnJobCitizen(job) => self.dev_resident(job).map(|v| v.2).unwrap_or_else(|e| e),
            DevAction::HealAndBuffAll => {
                for i in 0..self.citizens.len() {
                    self.restore_citizen_vitals(i);
                    let c = &mut self.citizens[i];
                    c.happiness = 100.0;
                    c.morale_target = 100.0;
                    upsert_thought(c, "dev_blessing", lang::tr("sim.dev_ops.developer_gave_full_strength"), 30, 24.0);
                }
                lang::trf("sim.dev_ops.all_them_people_have_recovered", &[format_args!("{}", self.citizens.len())])
            }
            DevAction::LevelUpCitizen(cid) | DevAction::MaxCitizenExperience(cid) => {
                let Some(i) = self.citizens.index_of(cid) else {
                    return lang::trf("sim.dev_ops.resident_id_found", &[format_args!("{cid}")]);
                };
                let to_max = matches!(action, DevAction::MaxCitizenExperience(_));
                if !self.dev_level_job(i, to_max) {
                    return lang::trf("sim.dev_ops.citizens_current_career_cannot_further", &[format_args!("{}", self.citizens[i].name)]);
                }
                let c = &self.citizens[i];
                lang::trf("sim.dev_ops.citizens_s_raised_levels", &[format_args!("{}", c.name),
                            format_args!("{}", self.job_display_name(c.owner, c.job)),
                            format_args!("{}", c.job_level)])
            }
            DevAction::LevelUpAllCitizens | DevAction::MaxAllExperience => {
                let to_max = matches!(action, DevAction::MaxAllExperience);
                let mut count = 0;
                for i in 0..self.citizens.len() {
                    if self.dev_level_job(i, to_max) { count += 1; }
                }
                if to_max {
                    lang::trf("sim.dev_ops.already_current_occupation_resident_rises", &[format_args!("{count}"), format_args!("{}", self.citizens.len() - count)])
                } else {
                    lang::trf("sim.dev_ops.already_promotion_first_level_population", &[format_args!("{count}")])
                }
            }
            DevAction::FinishSingleBuilding(site_id) => {
                let done = self.dev_instant_finish_building(site_id);
                if done {
                    lang::trf("sim.dev_ops.construction_completed_immediately", &[format_args!("{site_id}")])
                } else {
                    lang::trf("sim.dev_ops.unfinished_buildings_found", &[format_args!("{site_id}")])
                }
            }
            DevAction::FinishAllBuildings => {
                let ids: Vec<u32> = self
                    .buildings
                    .iter()
                    .filter(|b| b.phase != ConstructionPhase::Completed)
                    .map(|b| b.id)
                    .collect();
                let mut done = 0;
                for id in ids {
                    if self.dev_instant_finish_building(id) {
                        done += 1;
                    }
                }
                lang::trf("sim.dev_ops.god_mode_immediate_completion_building", &[format_args!("{done}")])
            }
            DevAction::FinishAllFurniture => {
                let done = self.finish_pending_furniture();
                let pending = self.furniture.iter().filter(|f| !f.built).count();
                lang::trf("sim.dev_ops.god_mode_done_immediately_furniture", &[format_args!("{done}"), format_args!("{pending}")])
            }
            DevAction::MatureAllCrops => {
                let mut count = 0;
                for i in 0..self.farm_plots.len() {
                    let plot = &self.farm_plots[i];
                    let crop = match plot.state {
                        FarmPlotState::Growing { crop, .. } | FarmPlotState::Renewing { crop, .. } => crop,
                        FarmPlotState::TilledEmpty if !plot.is_furrow => {
                            let Some(crop) = self.farm_zones.iter()
                                .find(|z| z.id == plot.zone_id && z.owner == plot.owner)
                                .and_then(|z| z.crop) else { continue; };
                            crop
                        }
                        _ => continue,
                    };
                    self.force_crop_mature(i, crop);
                    count += 1;
                }
                lang::trf("sim.dev_ops.precipitated_agricultural_crops_harvestable_stat", &[format_args!("{count}")])
            }
            DevAction::ForceDailyReport => {
                self.town_mut(0).last_daily_report_day = self.calendar.total_day().saturating_sub(1);
                if !crate::survival::DAILY_REPORT_HOURS.contains(&self.calendar.hour_f32()) {
                    self.set_time_of_day(8.0);
                }
                lang::tr("sim.dev_ops.daily_report_trigger_reset_next").to_string()
            }
            DevAction::SummonTrader => {
                self.spawn_trader_visit(0, true).map_or_else(
                    || lang::tr("sim.dev_ops.merchant_teams_available_time").to_owned(),
                    |tid| lang::trf("sim.dev_ops.called_merchants_visiting_towns", &[format_args!("{tid}")]),
                )
            }
            DevAction::SpawnCamp(kind) => {
                let Some(cid) = self.spawn_enemy_camp(0, kind, kind.label(), 44.0) else {
                    return lang::tr("sim.dev_ops.s_available_enemy_camp_position").into();
                };
                lang::trf("sim.dev_ops.enemy_camp_generated_outside_camp", &[format_args!("{}", kind.label()), format_args!("{cid}")])
            }
            DevAction::RingTitanGong => {
                self.ring_orc_titan_gong(0);
                lang::tr("sim.dev_ops.orcs_turning_titan_storm_approaching").to_string()
            }
            DevAction::ClearAllHostiles => {
                let h = self.hostiles.len();
                let c = self.enemy_camps.len();
                self.hostiles.clear();
                self.enemy_memory.clear();
                self.melee_strikes.clear();
                self.sync_all_camp_layouts(false);
                self.clear_scout_cages();
                self.campaigns.crypt_ruins.clear();
                self.enemy_camps.clear();
                self.projectiles.retain(|p| !matches!(p.target, crate::combat::CombatTarget::Citizen(_) | crate::combat::CombatTarget::Siege(_)));
                lang::trf("sim.dev_ops.cleared_field_enemy_enemy_enemy", &[format_args!("{h}"), format_args!("{c}")])
            }
            DevAction::SetWeather(w) => {
                self.set_weather(w);
                lang::trf("sim.dev_ops.toggled_weather", &[format_args!("{}", w.label())])
            }
            DevAction::SetSeason(s) => {
                self.set_season(s);
                lang::trf("sim.dev_ops.switched_season", &[format_args!("{}", s.label())])
            }
            DevAction::SetTimeOfDay(h) => {
                self.set_time_of_day(h);
                lang::trf("sim.dev_ops.time_adjusted", &[format_args!("{h:02.0}")])
            }
            DevAction::AdvanceOneDay => {
                let (_, season, _) = self.calendar.advance_with_biome(24.0 * crate::calendar::SIM_SECONDS_PER_HOUR, self.season_starts());
                if let Some(season) = season { self.season = season; }
                lang::trf("sim.dev_ops.quick_forward_day_current_day", &[format_args!("{}", self.calendar.total_day())])
            }
            DevAction::KillCitizenOrHeal(cid, heal) => {
                if let Some(i) = self.citizens.index_of(cid) {
                    if heal {
                        self.restore_citizen_vitals(i);
                        let c = &mut self.citizens[i];
                        c.happiness = 95.0;
                        lang::trf("sim.dev_ops.full_population_recovery", &[format_args!("{}", c.name)])
                    } else {
                        self.citizens[i].hp = 0.0;
                        crate::survival_tasks::collapse(self, i);
                        lang::trf("sim.dev_ops.enabled_population_enter_seriously_injured", &[format_args!("{}", self.citizens[i].name)])
                    }
                } else {
                    lang::trf("sim.dev_ops.resident_id_found", &[format_args!("{cid}")])
                }
            }
            DevAction::DumpWorldDiagnostics => {
                let inv = self.town_inventory();
                let nw = compute_town_net_worth(self);
                let morale = compute_town_morale(self);
                lang::trf("sim.dev_ops.world_diagnosis_tier_net_value", &[format_args!("{}", self.town_name),
                        format_args!("{}", self.town_progression.tier),
                        format_args!("{}", nw),
                        format_args!("{}", self.gold),
                        format_args!("{:.1}", morale),
                        format_args!("{}", self.citizens.len()),
                        format_args!("{}", self.hostiles.len()),
                        format_args!("{}", self.enemy_camps.len()),
                        format_args!("{}", self.buildings.len()),
                        format_args!("{}", self.furniture.len()),
                        format_args!("{}", self.farm_zones.len()),
                        format_args!("{}", self.pasture_zones.len()),
                        format_args!("{}", self.wild_critters.len()),
                        format_args!("{}", self.livestock.len()),
                        format_args!("{}", inv.wood),
                        format_args!("{}", inv.stone),
                        format_args!("{}", inv.total_food()),
                        format_args!("{}", inv.fiber)])
            }
            a @ (DevAction::SetCitizenAttr(..) | DevAction::SetCitizenStat(..) | DevAction::SetGearStat(..) | DevAction::SetDamageMult(..) | DevAction::SetPierceBonus(..) | DevAction::ToggleDamageNumbers | DevAction::SetFreeCraft(..) | DevAction::FinishAllMining) => self.dev_edit(a).unwrap_or_else(|e| e),
            a @ (DevAction::SpawnMonster(..) | DevAction::SpawnCreature(..)) => self.dev_spawn(a).map(|v| v.2).unwrap_or_else(|e| e),
            a @ (DevAction::SpawnPlant(..) | DevAction::SpawnCampProp(..) | DevAction::SpawnLandmark(..) | DevAction::SpawnCatalogItem(..)) => self.dev_place(a).map(|v| v.2).unwrap_or_else(|e| e),
        }
    }

    // 上帝模式直接免费落址并瞬间建成任意家具（不消耗工坊成品库存）
    pub fn dev_instant_place_furniture(
        &mut self,
        owner: u8,
        uri: String,
        cell: glam::IVec3,
        yaw: f32,
        blocks_walk: bool,
    ) -> u32 {
        let id = self.alloc_entity_id();
        self.spatial.layout.furniture += 1;
        let mut furniture = PlacedFurniture::new(id, uri, cell, yaw, true, blocks_walk, None);
        furniture.owner = owner;
        furniture.sync_occupancy(&mut self.terrain, &self.resources, true);
        furniture.init_storage(&self.resources);
        self.furniture.push(furniture);
        self.start_automatic_alteration(self.furniture.len() - 1);
        self.ledger.mark_dirty();
        id
    }

    // 上帝模式单座建筑瞬间竣工（砌完所有体素、放齐门窗家具、拆除全部脚手架与木梯）
    pub fn dev_instant_finish_building(&mut self, site_id: u32) -> bool {
        let Some(idx) = self.building_index(site_id) else {
            return false;
        };
        if matches!(self.buildings[idx].phase, ConstructionPhase::Completed | ConstructionPhase::Demolishing) {
            return false;
        }
        crate::build_scheduler::cancel_site_jobs(self, site_id);
        for i in 0..self.buildings[idx].voxels.len() {
            let v = &mut self.buildings[idx].voxels[i];
            if v.placed { continue; }
            v.placed = true;
            v.reserved_by = None;
            let cell = v.world_cell;
            self.clear_building_cell(idx, cell);
            self.terrain.add_built_solid(cell);
        }
        let center;
        {
            let site = &mut self.buildings[idx];
            for s in &site.scaffolds {
                if s.built && !s.removed {
                    self.terrain.remove_built_scaffold(s.cell);
                }
            }
            for l in &site.ladders {
                if l.built && !l.removed {
                    self.terrain.remove_built_ladder(l.cell);
                }
            }
            site.mesh_dirty = true;
            center = site.center_world();
        }
        self.recount_building(idx);
        self.complete_building(idx);
        for i in 0..self.buildings[idx].fixtures.len() {
            if !self.buildings[idx].fixtures[i].placed { self.finish_site_fixture(idx, i); }
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        self.ledger.mark_dirty();
        let site = &self.buildings[idx];
        self.events.push(SimEvent::BuildingCompleted { pos: center, site_id: site.id, owner: site.owner });
        true
    }
}

use glam::IVec2;
use sh_assets::palette::Season;

use crate::building::{ConstructionPhase, PlacedFurniture};
use crate::campaigns::CampKind;
use crate::ecology::WeatherKind;
use crate::farming::FarmPlotState;
use crate::jobs::JobId;
use crate::resources::SimEvent;
use crate::survival::{compute_town_morale, compute_town_net_worth, upsert_thought};
use crate::voxel_world::VoxelMaterial;
use crate::world::GameWorld;

mod units;
pub use units::DevUnit;

//开发者面板提交给模拟层的调试指令。
#[derive(Debug, Clone)]
pub enum DevAction {
    AddGold(u32),
    DropResource(&'static str, usize),
    GrantAllCrafted(u32),
    GrantAllTalismans(u32),
    Unlock(JobId, String),
    SpawnCitizens(usize),
    HealAndBuffAll,
    LevelUpCitizen(u32),
    LevelUpAllCitizens,
    MaxCitizenExperience(u32),
    MaxAllExperience,
    ForceJob(u32, JobId),
    AddTrait(u32, String),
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
}

impl GameWorld {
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
            let Some(id) = self.crops.find(&key) else { return format!("未找到作物 {key}") };
            if self.crop_known(0, &key) { return "本城已经掌握该作物".into(); }
            self.unlock_crop_for(0, &key);
            return format!("已解锁作物「{}」", self.crops.get(id).display_name);
        }
        let name = self.dev_locked_recipes().find(|r| r.job == job && r.id == key).map(|r| r.name.clone());
        let Some(name) = name else { return "本城已掌握该配方或该职业没有对应配方".into() };
        if !self.unlock_recipe_for(0, &key) { return format!("本城无法解锁配方 {key}") }
        format!("已解锁配方「{name}」")
    }

    //执行调试指令并返回可供界面和日志显示的结果。
    pub fn execute_dev_action(&mut self, action: DevAction) -> String {
        match action {
            DevAction::Unlock(job, key) => self.dev_unlock(job, key),
            DevAction::ForceJob(id, job) => self.dev_force_job(id, job),
            DevAction::AddTrait(id, uri) => self.dev_add_trait(id, uri),
            DevAction::KillUnit(target) => self.dev_kill_unit(target),
            DevAction::AddGold(amount) => {
                self.gold = self.gold.saturating_add(amount);
                self.refresh_player_summaries();
                format!("已增加 {amount} 金币（当前 {} G）", self.gold)
            }
            DevAction::DropResource(key, count) => {
                if let Some(rid) = self.resources.find(key) {
                    let cx = self.camp_center.x.floor() as i32;
                    let cz = self.camp_center.z.floor() as i32;
                    self.spawn_resource_drops(IVec2::new(cx, cz), rid, count);
                    format!("已在营地投放 {count} 份资源 [{key}]")
                } else {
                    format!("投放失败：未找到资源键 {key}")
            }
            }
            DevAction::GrantAllCrafted(amount) => {
                //按本城实际工坊目录发放。同一成品只记一次，转职信物由独立按钮发放。
                let mut items = std::collections::BTreeSet::new();
                for job in JobId::crafters(&self.resources) {
                    for recipe in self.workshop_recipes(0, job) {
                        if recipe.produces.is_empty() && recipe.talisman_job.is_none() {
                            items.insert(recipe.output_key.clone());
                        }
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
                format!("已向本城发放 {n} 种已解锁的工坊成品各 ×{amount}")
            }
            DevAction::GrantAllTalismans(amount) => {
                let resources = std::sync::Arc::clone(&self.resources);
                for job in JobId::all(&resources) {
                    if job != JobId::Worker {
                        self.drop_promotion_tools(0, job, amount, Default::default());
                    }
                }
                format!("已发放全职业转职信物各 ×{amount}")
            }
            DevAction::SpawnCitizens(count) => {
                let mut ok = 0;
                for i in 0..count {
                    if self
                        .spawn_single_citizen(0, format!("调试居民#{}", self.citizens.len() + 1 + i), "工人".into())
                        .is_some()
                    {
                        ok += 1;
                    }
                }
                self.refresh_player_summaries();
                format!("已生成 {ok}/{count} 名新居民（当前总人口 {}）", self.citizens.len())
            }
            DevAction::HealAndBuffAll => {
                for i in 0..self.citizens.len() {
                    self.restore_citizen_vitals(i);
                    let c = &mut self.citizens[i];
                    c.happiness = 100.0;
                    c.morale_target = 100.0;
                    upsert_thought(c, "dev_blessing", "开发者赐予了充沛活力！", 30, 24.0);
                }
                format!("已将全部 {} 名居民恢复至满血、满饱食、满心情", self.citizens.len())
            }
            DevAction::LevelUpCitizen(cid) | DevAction::MaxCitizenExperience(cid) => {
                let Some(i) = self.citizens.iter().position(|c| c.id == cid) else {
                    return format!("未找到居民 ID={cid}");
                };
                let to_max = matches!(action, DevAction::MaxCitizenExperience(_));
                if !self.dev_level_job(i, to_max) {
                    return format!("居民 {} 的当前职业不能继续升级", self.citizens[i].name);
                }
                let c = &self.citizens[i];
                format!("居民 {} 的{}已升至 {} 级", c.name, self.job_display_name(c.owner, c.job), c.job_level)
            }
            DevAction::LevelUpAllCitizens | DevAction::MaxAllExperience => {
                let to_max = matches!(action, DevAction::MaxAllExperience);
                let mut count = 0;
                for i in 0..self.citizens.len() {
                    if self.dev_level_job(i, to_max) { count += 1; }
                }
                if to_max {
                    format!("已将 {count} 名居民的当前职业升至满级，跳过 {} 名无需升级的居民", self.citizens.len() - count)
                } else {
                    format!("已将 {count} 名居民提升 1 级职业等级")
                }
            }
            DevAction::FinishSingleBuilding(site_id) => {
                let done = self.dev_instant_finish_building(site_id);
                if done {
                    format!("已立即竣工建筑 #{site_id}")
                } else {
                    format!("未找到未竣工建筑 #{site_id}")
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
                format!("上帝模式：已立即竣工 {done} 座建筑（含全部门窗家具与脚手架拆除）")
            }
            DevAction::FinishAllFurniture => {
                let done = self.finish_pending_furniture();
                let pending = self.furniture.iter().filter(|f| !f.built).count();
                format!("上帝模式：已立即完成 {done} 件家具，仍有 {pending} 件待安装")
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
                format!("已催熟 {count} 格农田作物至可收获状态")
            }
            DevAction::ForceDailyReport => {
                self.town_mut(0).last_daily_report_day = self.calendar.total_day().saturating_sub(1);
                if !crate::survival::DAILY_REPORT_HOURS.contains(&self.calendar.hour_f32()) {
                    self.set_time_of_day(8.0);
                }
                "已重置每日报告触发器，下一模拟帧立即生成今日移民发展报告".to_string()
            }
            DevAction::SummonTrader => {
                self.spawn_trader_visit(0, true).map_or_else(
                    || "当前没有可到访的商队".to_owned(),
                    |tid| format!("已召唤商队 #{tid} 来访城镇"),
                )
            }
            DevAction::SpawnCamp(kind) => {
                let Some(cid) = self.spawn_enemy_camp(0, kind, kind.label(), 44.0) else {
                    return "营地外围没有可到达的敌营位置".into();
                };
                format!("已在营地外围生成敌方营地：{} (#{cid})", kind.label())
            }
            DevAction::RingTitanGong => {
                self.ring_orc_titan_gong(0);
                "兽人战锣已敲响，泰坦风暴正在逼近。".to_string()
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
                format!("已清除场上 {h} 名敌军与 {c} 座敌方营地")
            }
            DevAction::SetWeather(w) => {
                self.set_weather(w);
                format!("已切换天气为：{}", w.label())
            }
            DevAction::SetSeason(s) => {
                self.set_season(s);
                format!("已切换季节为：{}", s.label())
            }
            DevAction::SetTimeOfDay(h) => {
                self.set_time_of_day(h);
                format!("已将时间调整至 {h:02.0}:00")
            }
            DevAction::AdvanceOneDay => {
                self.calendar.advance(24.0 * crate::calendar::SIM_SECONDS_PER_HOUR);
                format!("已快进 1 天（当前第 {} 天）", self.calendar.total_day())
            }
            DevAction::KillCitizenOrHeal(cid, heal) => {
                if let Some(i) = self.citizens.iter().position(|c| c.id == cid) {
                    if heal {
                        self.restore_citizen_vitals(i);
                        let c = &mut self.citizens[i];
                        c.happiness = 95.0;
                        format!("已满状态恢复居民 {}", c.name)
                    } else {
                        self.citizens[i].hp = 0.0;
                        crate::survival_tasks::collapse(self, i);
                        format!("已使居民 {} 进入重伤倒地状态（用于测试急救）", self.citizens[i].name)
                    }
                } else {
                    format!("未找到居民 ID={cid}")
                }
            }
            DevAction::DumpWorldDiagnostics => {
                let inv = self.town_inventory();
                let nw = compute_town_net_worth(self);
                let morale = compute_town_morale(self);
                format!(
                    "世界诊断快照 | 镇名={} Tier={} 净值={} 金币={} 士气={:.1} | 人口={} 敌军={} 敌营={} 建筑={} 家具={} 农田={} 牧场={} 野生动物={} 牲畜={} | 木={} 石={} 粮={} 纤={}",
                    self.town_name,
                    self.town_progression.tier,
                    nw,
                    self.gold,
                    morale,
                    self.citizens.len(),
                    self.hostiles.len(),
                    self.enemy_camps.len(),
                    self.buildings.len(),
                    self.furniture.len(),
                    self.farm_zones.len(),
                    self.pasture_zones.len(),
                    self.wild_critters.len(),
                    self.livestock.len(),
                    inv.wood,
                    inv.stone,
                    inv.total_food(),
                    inv.fiber,
                )
            }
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
            self.set_terrain_voxel(cell, VoxelMaterial::Air);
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

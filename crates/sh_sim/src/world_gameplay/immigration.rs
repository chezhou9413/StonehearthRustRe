use sh_assets::i18n::{self as lang, ExpectText as _};
use glam::{IVec2, IVec3, Vec3};
use sh_assets::settlement_events::Settler;
use sh_assets::i18n::{resolve_text, t_or};
use sh_assets::vanilla::orc_war::{Recruit, Recruitment};

use crate::pathfinder::find_path;
use crate::traveler::departure::{flat_ground, sample_ring, territory};

use crate::combat::{EquippedGear, GearSlot, GearSlotItem};
use crate::ecology::{BulletinKind, WeatherKind};
use crate::embark::CitizenGender;
use crate::entity::{APPEARANCE_PRESETS, AnimState, Citizen, CitizenRace, CitizenTask, HumanAppearanceSpec, OutfitStyle};
use crate::jobs::{JobId, WorkOrderFlags};
use crate::survival::{BubbleKind, DAILY_REPORT_HOURS};
use crate::world::GameWorld;

impl GameWorld {
    //外派居民仍占据本城名额，构装体不参与移民审核。
    pub fn immigration_capacity(&self, owner: u8) -> (usize, usize) {
        let limit = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.immigration_audits_require_population_rules").constants.default_max_citizens;
        let used = self.citizens.iter().chain(self.away_citizens())
            .filter(|c| c.owner == owner && c.race != CitizenRace::Construct && !self.is_temporary_ally(c)).count();
        (used, self.mp_settings.population_limit.unwrap_or(limit))
    }

    //日报、城镇面板与接纳新居民使用同一人口上限。
    pub(crate) fn population_full(&self, owner: u8) -> bool {
        let (used, limit) = self.immigration_capacity(owner);
        used >= limit
    }

    //只撤下对应城镇的置顶日报，保留其他玩家的未读状态。
    fn take_down_report(&mut self, owner: u8) {
        self.bulletins.retain(|b| b.kind != BulletinKind::Immigration || b.recipient != Some(owner));
    }

    //每天各城独立结算，错过时限和泰坦风暴都不会在当晚补发。
    pub(super) fn step_daily_reports(&mut self, hour: f32) {
        let day = self.calendar.total_day();
        let mut refreshed = false;
        for i in 0..self.players.len() {
            if !self.players[i].is_camp_placed { continue; }
            let owner = self.players[i].player_id;
            if self.kingdom_profile(owner).is_some_and(|k| k.disable_daily_immigration) { continue; }
            let due = hour >= DAILY_REPORT_HOURS.start && self.town(owner).last_daily_report_day < day;
            if self.town(owner).daily_report.as_ref().is_some_and(|r| {
                due || r.date.total_day() != day || (r.pending_decision && !DAILY_REPORT_HOURS.contains(&hour))
            }) {
                self.town_mut(owner).daily_report = None;
                if !due { self.take_down_report(owner); }
            }
            if !due { continue; }
            self.town_mut(owner).last_daily_report_day = day;
            self.take_down_report(owner);
            if hour >= DAILY_REPORT_HOURS.end || self.weather == WeatherKind::Titanstorm || self.population_full(owner) {
                continue;
            }
            if !refreshed {
                self.refresh_player_summaries();
                refreshed = true;
            }
            let mut report = self.live_immigration_preview(owner);
            report.pending_decision = true;
            self.town_mut(owner).daily_report = Some(report);
            self.push_bulletin(
                BulletinKind::Immigration,
                t_or("stonehearth.data.gm.campaigns.encounters.daily_report_encounter.update_title", "i18n(sim.world_gameplay.daily_news)"),
                t_or("stonehearth.ui.game.bulletin.immigration_report.immigration_report_title", "i18n(sim.world_gameplay.immigration_reports)"),
                None, Vec::new(),
            );
            self.bulletins[0].recipient = Some(owner);
        }
    }

    //按本城居民人数优先整理营地附近的可达落脚点，避免单个受困居民遮挡主城路线。
    fn immigration_destinations(&self, owner: u8, center: IVec2, camp_y: i32) -> Vec<(IVec3, u32)> {
        let mut counts: Vec<(u32, usize)> = Vec::new();
        for (i, c) in self.citizens.iter().enumerate() {
            if c.owner != owner { continue; }
            let Some(cell) = self.departure_cell(i) else { continue; };
            let region = self.topology.region_of(cell);
            if region == 0 { continue; }
            if let Some((_, n)) = counts.iter_mut().find(|(id, _)| *id == region) {
                *n += 1;
            } else {
                counts.push((region, 1));
            }
        }
        let mut best_by_region: Vec<(u32, i32, IVec3)> = Vec::new();
        for x in -16..=16 {
            for z in -16..=16 {
                let distance = x * x + z * z;
                let Some((pos, region)) = self.camp_ground(center.x + x, center.y + z, camp_y,
                    |region| counts.is_empty() || counts.iter().any(|(id, _)| *id == region)) else { continue; };
                let cell = super::standing_cell(Vec3::from_array(pos));
                if let Some((_, best, goal)) = best_by_region.iter_mut().find(|(id, _, _)| *id == region) {
                    if distance < *best {
                        *best = distance;
                        *goal = cell;
                    }
                } else {
                    best_by_region.push((region, distance, cell));
                }
            }
        }
        best_by_region.sort_by_key(|&(region, distance, _)| {
            let population = counts.iter().find(|&&(id, _)| id == region).map_or(0, |&(_, n)| n);
            (std::cmp::Reverse(population), distance)
        });
        best_by_region.into_iter().map(|(region, _, goal)| (goal, region)).collect()
    }

    //先保留离营地二十至三十格的入城路线。地形受限时按缩至一至七格。
    fn near_immigration_route(&mut self, center: IVec2, goal: IVec3, region: u32) -> Option<(Vec3, Vec<IVec3>)> {
        for (min, max) in [(20, 30), (1, 7)] {
            let mut candidates = Vec::new();
            for x in -max..=max {
                for z in -max..=max {
                    if !(min * min..=max * max).contains(&(x * x + z * z)) { continue; }
                    if let Some((pos, _)) = self.camp_ground(center.x + x, center.y + z, goal.y, |id| id == region) {
                        candidates.push(Vec3::from_array(pos));
                    }
                }
            }
            if !candidates.is_empty() {
                let start = candidates[self.next_rand_u32() as usize % candidates.len()];
                if let Some(path) = find_path(&self.terrain, super::standing_cell(start), goal) {
                    return Some((start, path));
                }
            }
        }
        None
    }

    //只在本城领地外的干燥平地迎新，视野内有敌对单位时排除该点。
    fn immigration_arrival(&mut self, owner: u8) -> Option<(Vec3, IVec3, Vec<IVec3>)> {
        self.topology.ensure_fresh(&mut self.terrain);
        let camp = self.players.iter().find(|p| p.player_id == owner)?.camp_center;
        let center = IVec2::new(camp[0].floor() as i32, camp[2].floor() as i32);
        let destinations = self.immigration_destinations(owner, center, camp[1].floor() as i32);
        if destinations.is_empty() { return None; }
        let points = territory(self, Some(owner));
        let mut fallback_outer: Vec<Option<(Vec3, IVec3, Vec<IVec3>)>> = vec![None; destinations.len()];
        if !points.is_empty() {
            for _ in 0..700 {
                let anchor = points[self.next_rand_u32() as usize % points.len()];
                let radius = 65 + (self.next_rand_u32() % 64) as i32;
                let point = sample_ring(self, anchor, radius);
                let Some((pos, id)) = self.encounter_ground(point.x, point.y) else { continue; };
                let Some(dest_idx) = destinations.iter().position(|&(_, r)| r == id) else { continue; };
                if dest_idx > 0 && fallback_outer[dest_idx].is_some() { continue; }
                let start = Vec3::from_array(pos);
                let cell = super::standing_cell(start);
                if !flat_ground(self, cell) || points.iter().any(|p| (*p - point).abs().max_element() <= 64) {
                    continue;
                }
                if self.hostiles.iter().any(|h| h.hp > 0.0 && (Vec3::from_array(h.pos) - start).abs().max_element() <= 64.0
                    && !self.hostile_at_truce(h)) {
                    continue;
                }
                let goal = destinations[dest_idx].0;
                if let Some(path) = find_path(&self.terrain, cell, goal) {
                    if dest_idx == 0 {
                        return Some((start, goal, path));
                    }
                    fallback_outer[dest_idx] = Some((start, goal, path));
                }
            }
        }
        for (idx, &(goal, region)) in destinations.iter().enumerate() {
            if let Some(route) = fallback_outer[idx].take() {
                return Some(route);
            }
            if let Some((start, path)) = self.near_immigration_route(center, goal, region) {
                return Some((start, goal, path));
            }
        }
        None
    }

    //答复必须对应当前发报日。未达标时允许确认阅读，不能借旧命令获得居民。
    pub fn resolve_immigration(&mut self, owner: u8, day: u32, accept: bool) {
        if !self.players.iter().any(|p| p.player_id == owner && p.is_camp_placed) {
            self.take_down_report(owner);
            return;
        }
        let today = self.calendar.total_day();
        let in_window = DAILY_REPORT_HOURS.contains(&self.calendar.hour_f32());
        let Some((pending, report_day, all_met, admitted)) = self.town(owner).daily_report.as_ref().map(|r| {
            (r.pending_decision, r.date.total_day(), r.all_met(), r.admitted_id.is_some())
        }) else {
            self.take_down_report(owner);
            return;
        };
        if report_day != today || (pending && !in_window) {
            self.town_mut(owner).daily_report = None;
            self.take_down_report(owner);
            return;
        }
        if !pending || admitted {
            self.take_down_report(owner);
            return;
        }
        if report_day != day { return; }
        if !accept {
            self.town_mut(owner).daily_report.as_mut().unwrap().pending_decision = false;
            self.take_down_report(owner);
            return;
        }
        if !all_met { return; }
        if self.population_full(owner) {
            let (used, limit) = self.immigration_capacity(owner);
            self.push_bulletin(
                BulletinKind::Info,
                "i18n(sim.world_gameplay.urban_population_reached_limit)".into(),
                lang::message("sim.world_gameplay.current_urban_population_reached_limit", &[format_args!("{used}"), format_args!("{limit}")]),
                None,
                Vec::new(),
            );
            self.bulletins[0].recipient = Some(owner);
            return;
        }
        let Some(id) = self.welcome_immigrant(owner, None) else { return };
        self.take_down_report(owner);
        let report = self.town_mut(owner).daily_report.as_mut().unwrap();
        report.pending_decision = false;
        report.admitted_id = Some(id);
    }

    //日报和战役共用入城路线与入籍流程。路线受阻时保留原来的邀请。
    pub(crate) fn welcome_immigrant(&mut self, owner: u8, offer: Option<(&Recruit, &Recruitment)>) -> Option<u32> {
        self.arrive_immigrant(owner, offer, None, None, None)
    }

    //剧情居民沿用正常入城、装备和转职逻辑，保留指定姓名和种族。
    pub(crate) fn invite_story_settler(&mut self, owner: u8, s: &Settler) -> bool {
        !self.population_full(owner) && self.create_story_settler(owner, s, None).is_some()
    }

    //指定出生位置的居民在设施旁就位，无需从地图边界进城。
    pub(crate) fn create_story_settler(&mut self, owner: u8, s: &Settler, at: Option<Vec3>) -> Option<u32> {
        let data = self.resources.vanilla.clone().unwrap();
        let names = &data.orc_war.recruitment;
        let recruit = Recruit {
            job: s.job.clone(), level: s.level, title: lang::trf("sim.world_gameplay.joined_town", &[format_args!("{}", s.name)]),
            allowed_jobs: if s.allowed_jobs.is_empty() { vec![s.job.clone()] } else { s.allowed_jobs.clone() },
            gear: s.equipment.iter().map(|id| self.resources.find(id).unwrap()).collect(),
            attributes: names.immigrant.attributes,
        };
        self.arrive_immigrant(owner, Some((&recruit, names)), Some(s), at, None)
    }

    //在指定位置生成本族居民，沿用城镇的种族和姓名表。
    pub(crate) fn add_local_resident(&mut self, owner: u8, pos: Vec3) -> Option<u32> {
        self.arrive_immigrant(owner, None, None, Some(pos), None)
    }

    //收养的幼崽从出生王国抽取种族和姓名。
    pub(crate) fn add_foundling(&mut self, owner: u8, pos: Vec3, profile: u8) -> Option<u32> {
        let id = self.arrive_immigrant(owner, None, None, Some(pos), Some(profile))?;
        self.town_mut(owner).story.gm.foundlings.insert(id, profile);
        Some(id)
    }

    //使用同一条入城路线并登记居民的职业历史。
    fn arrive_immigrant(&mut self, owner: u8, offer: Option<(&Recruit, &Recruitment)>, story: Option<&Settler>, at: Option<Vec3>, origin: Option<u8>) -> Option<u32> {
        let player = self.players.iter().find(|p| p.player_id == owner && p.is_camp_placed)?;
        let kingdom = player.kingdom();
        let profile = origin.or(player.kingdom_profile);
        let town_name = player.town_name.clone();
        let route = at.map(|pos| (pos, super::standing_cell(pos), Vec::new())).or_else(|| self.immigration_arrival(owner));
        let Some((start_pos, camp_goal, walk_path)) = route else {
            if story.is_some() { return None; }
            self.push_bulletin(BulletinKind::Info, "i18n(sim.world_gameplay.new_hearthlings_cannot_reach_camp)".into(),
                "i18n(sim.world_gameplay.please_leave_open_space_near)".into(),
                None, Vec::new());
            self.bulletins[0].recipient = Some(owner);
            return None;
        };
        let start_task = if walk_path.is_empty() { CitizenTask::Idle } else { CitizenTask::MoveTo };
        let r = self.next_rand_u32();
        let gender = if story.map_or(r % 2 != 0, |s| s.female) { CitizenGender::Female } else { CitizenGender::Male };
        let mut gear = EquippedGear::default();
        let (job, job_level, allowed_jobs, race, outfit_style, appearance_id, stats, name) = if let Some((entry, names)) = offer {
            let mut mask = Vec::new();
            let mut initial = None;
            for alias in &entry.allowed_jobs {
                let Some(job) = JobId::by_alias(&self.resources, alias) else {
                    log::error!("{}", lang::trf("sim.world_gameplay.foreign_hearthlings_professions_connected_simula", &[format_args!("{alias}")]));
                    return None;
                };
                mask.push(job);
                if alias == &entry.job { initial = Some(job); }
            }
            for &id in &entry.gear {
                let def = self.resources.get(id);
                let slot = GearSlot::from_vanilla_slot(&def.meta.equipment.as_ref().unwrap().slot);
                if slot == GearSlot::LeftArm && gear.offhand_locked() { continue; }
                if slot == GearSlot::Helmet && gear.helmet_locked() { continue; }
                let item = GearSlotItem::from_resource(def, Default::default(), None);
                if item.blocks_offhand { gear.slots[GearSlot::LeftArm as usize] = None; }
                if item.blocks_helmet { gear.slots[GearSlot::Helmet as usize] = None; }
                gear.equip_slot(slot, item);
            }
            let stats = story.and_then(|s| s.attributes).map(|[m,b,s]| (m,b,s))
                .unwrap_or_else(|| crate::embark::roll_attributes(entry.attributes, || self.next_rand_u32()));
            let female = gender == CitizenGender::Female;
            let (race, name) = if let Some(s) = story {
                (self.resources.vanilla.as_ref()?.races.resolve(&s.race)?, s.name.clone())
            } else {
                let given = if female { &names.female } else { &names.male };
                let first = &given[self.next_rand_u32() as usize % given.len()];
                let last = &names.surnames[self.next_rand_u32() as usize % names.surnames.len()];
                (CitizenRace::Orc, format!("{first} {last}"))
            };
            let allowed = story.is_none_or(|s| !s.allowed_jobs.is_empty()).then_some(mask);
            (initial.expect_text("sim.world_gameplay.entry_event_verified_initial_occupation"), entry.level, allowed, race,
                OutfitStyle::JobDefault, HumanAppearanceSpec::CUSTOM_FLAG | usize::from(female), stats, name)
        } else {
            let stats = self.roll_kingdom_attributes(kingdom);
            let (race, name) = if let Some(index) = profile {
                let profile = &self.resources.vanilla.as_ref()?.kingdoms[index as usize];
                let race = if profile.residents.is_empty() || origin.is_some() { profile.race }
                    else { profile.residents[(r >> 16) as usize % profile.residents.len()] };
                (race, lang::resolve_text(&profile.names[(r >> 8) as usize % profile.names.len()]))
            } else {
                (CitizenRace::Human, self.roll_kingdom_citizen_name(kingdom, gender))
            };
            (JobId::Worker, 1, None, race, Self::default_kingdom_outfit(kingdom),
                r as usize % APPEARANCE_PRESETS.len(), stats, name)
        };
        let (gender, appearance_id) = if let CitizenRace::Custom(i) = race {
            let def = &self.resources.vanilla.as_ref()?.races.defs[i as usize];
            let gender = if def.female_only { CitizenGender::Female } else { gender };
            let mut spec = HumanAppearanceSpec::decode(appearance_id);
            spec.is_female = gender == CitizenGender::Female;
            spec.hair_style = ((r >> 12) as usize % def.bodies.len()) as u8;
            (gender, spec.encode())
        } else { (gender, appearance_id) };
        let id = self.alloc_entity_id();
        let [mind, body, spirit] = if story.is_some_and(|s| s.attributes.is_some()) {
            [stats.0, stats.1, stats.2]
        } else { race.attributes(&self.resources, [stats.0, stats.1, stats.2]) };
        let mut hist = vec![0u8; self.workshops.len()];
        hist[JobId::Worker.index()] = 1;
        hist[job.index()] = job_level;
        let (mut traits, mut extra_traits) = if let Some(s) = story {
            (Vec::new(), s.traits.clone())
        } else { self.immigrant_traits(gender) };
        if let Some(index) = profile && let Some(data) = self.resources.vanilla.as_ref()
            && race == data.kingdoms[index as usize].race {
            crate::embark::adapt_traits(data, index, &mut traits, &mut extra_traits);
        }
        let work_speed = 1.0;
        let move_speed = self.resources.careers.hearthling_move_speed;
        let baseline = self.happiness_baseline();
        let mut c = Citizen {
            id,
            owner,
            name,
            role: job.label().to_string(),
            race,
            outfit_style,
            job,
            job_level,
            job_xp: 0.0,
            attributes: self.roll_attributes(),
            protection_ticks: vec![0; hist.len()],
            job_levels_history: hist,
            job_xp_history: Default::default(),
            allowed_jobs,
            work_orders: WorkOrderFlags::default(),
            working_for: None,
            saved_work_orders: Default::default(),
            avoid_taming: false,
            avoid_training: false,
            promotion_order: None,
            gender,
            mind,
            body,
            spirit,
            trait_effects: crate::entity::TraitEffects::collect(&self.resources, &traits, &extra_traits),
            traits,
            work_speed,
            appearance_id,
            golem: None,
            home_cell: camp_goal,
            pos: start_pos,
            yaw: 0.0,
            anim_state: AnimState::Idle,
            anim_time: 0.0,
            prev_anim_state: AnimState::Idle,
            prev_anim_time: 0.0,
            anim_blend: 1.0,
            path: walk_path.into(),
            move_speed,
            idle_timer: 0.2,
            path_fail_streak: 0,
            idle_rounds: 0,
            carrying: None,
            carrying_quality: Default::default(),
            carrying_maker: None,
            carrying_component: None,
            carrying_food: Default::default(),
            carrying_voxels: 0,
            fertilizer_bags: Vec::new(),
            carrying_reserve: None,
            backpack: Vec::new(),
            craft_pack: Vec::new(),
            haul_stops: Vec::new(),
            held_tool: None,
            task: start_task,
            party: job.is_combat().then_some(0),
            hp: 120.0,
            max_hp: 120.0,
            guts_ticks: 0,
            guts: self.resources.max_guts(),
            rescue_reserved_by: None,
            rescue_requested: false,
            recuperating_on_ground: false,
            gear,
            attack_cd: 0.0,
            cleric: Default::default(),
            food_energy: self.resources.meal_rules().initial,
            sleepiness: self.resources.sleep_rules().initial_sleepiness(id),
            happiness: baseline,
            morale_target: baseline,
            journal: Default::default(),
            environment: Default::default(),
            teleport_day: None,
            thoughts: Vec::new(),
            bubble: Some((BubbleKind::ChatPositive, 4.0)),
            extra_traits,
            social_satisfaction: self.resources.social_rules().human.initial(id),
            prayer_need: 0,
            social_timer: 0.0,
            prayer_timer: 1.0,
            preferences: crate::survival::ItemPreferences::generate(&self.resources, self.world_seed ^ id.wrapping_mul(2654435761)),
            last_appeal_pos: [0.0; 3],
            last_appeal_score: 0.0,
            conversation: None,
            buffs: Default::default(),
            melee: Default::default(),
            attack_recovery: 0.0,
            courage_pulse: None,
            tonic_cd_hours: 0.0,
        };
        c.reset_vitals(self);
        let newcomer_name = c.name.clone();
        self.add_pioneer(c);
        if let Some(uri) = story.and_then(|s| s.companion.as_ref()) {
            let kind = self.pet_appearance(self.resources.find(uri).unwrap());
            let cell = self.citizens.last().unwrap().cell_pos();
            let pet = self.alloc_entity_id();
            self.place_pet(pet, kind, cell, Some(id), true);
        } else {
            self.spawn_animal_companions(self.citizens.len() - 1);
        }
        self.equipment_dirty = true;
        if at.is_some() { return Some(id); }
        let title = match offer {
            Some((entry, _)) => resolve_text(&entry.title),
            None => t_or("stonehearth.data.gm.campaigns.encounters.daily_report_encounter.success_title",
                lang::tr("sim.world_gameplay.name_i18n_data_citizen_yes")),
        }.replace("[name(i18n_data.citizen)]", &newcomer_name).replace("[str(i18n_data.town_name)]", &town_name);
        self.push_bulletin(BulletinKind::Info, title, String::new(), None, Vec::new());
        self.bulletins[0].recipient = Some(owner);
        self.bulletins[0].zoom_to_citizen = Some(id);
        self.refresh_player_summaries();
        Some(id)
    }
}

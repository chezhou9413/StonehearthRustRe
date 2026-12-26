use sh_assets::i18n::{self as lang, ExpectText as _};
use glam::{IVec2, IVec3, Vec3};
use sh_assets::defs::ResourceId;

use crate::campaigns::TownBannerBuff;
use crate::combat::citizen_max_hp;
use crate::crafting::{CraftOrderMode, ResolvedRecipe};
use crate::storage::ItemQuality;
use crate::embark::{CitizenGender, KingdomKind, TraitId};
use crate::entity::{AnimState, Citizen, CitizenRace, CitizenTask, OutfitStyle};
use crate::jobs::{JobId, WorkOrderFlags};
use crate::mining::{TrappingZone, collect_mining_cells};
use crate::resources::SimEvent;
use crate::scheduler::interrupt_citizen_task;
use crate::voxel_world::VoxelMaterial;
use crate::world::GameWorld;

impl GameWorld {
    // 根据开局王国派系返回默认城镇装束风格
    pub fn default_kingdom_outfit(kingdom: KingdomKind) -> OutfitStyle {
        match kingdom {
            KingdomKind::Ascendancy => OutfitStyle::JobDefault,
            KingdomKind::RayyasChildren => OutfitStyle::RayyaDesert,
            KingdomKind::NorthernAlliance => OutfitStyle::Northern,
        }
    }

    // 在选定 3D 格位正式扎营：建立篝火与旗帜、唤醒开拓队员、投放阵营专属信物与开局物资
    pub fn finalize_camp_placement(&mut self, cell: IVec3, banner_style: u8, turns: u8) {
        if self.is_camp_placed {
            return;
        }
        let Ok(hearth) = self.camp_hearth_cell(cell, turns) else { return };
        let loadout_key = self.pending_embark.as_ref().map_or_else(
            || self.kingdom.default_loadout().key(),
            |p| if p.loadout_key.is_empty() { p.loadout.key() } else { p.loadout_key.as_str() },
        ).to_owned();
        if !self.resources.vanilla.as_ref().is_some_and(|data| data.loadouts(self.kingdom as u8, self.players[0].kingdom_profile)
            .iter().any(|p| p.key == loadout_key)) {
            log::error!("{}", lang::trf("sim.world_systems.we_t_make_camp_kingdom", &[format_args!("{loadout_key}")]));
            return;
        }
        let (cx, gy, cz) = (cell.x, cell.y, cell.z);
        self.is_camp_placed = true;
        self.paused = false;
        self.camp_center = Vec3::new(cx as f32 + 0.5, gy as f32, cz as f32 + 0.5);
        for p in &mut self.players {
            if p.player_id == 0 {
                p.is_camp_placed = true;
                p.camp_center = self.camp_center.to_array();
            }
        }
        self.exclude_camp_scenery(cell);
        self.populate_camp_props(0, cell, hearth, turns);

        let mut pending = self.pending_embark.take();
        //普通新局收到建城信后选旗，已指定旗帜的预设场景保留其祝福。
        self.towns[0].banner_buff = TownBannerBuff::from_style(banner_style);

        let first_resident = self.citizens.len();
        if let Some(p) = &mut pending {
            let veterans = p.reembark_crew.as_ref().map_or(0, |crew| crew.citizens.len());
            let newcomers = p.roster.len().saturating_sub(veterans);
            let positions = self.embark_positions(cell, p.roster.len());
            for (member, &pos) in p.roster[..newcomers].iter().zip(&positions) {
                self.spawn_member_at(0, pos, member);
            }
            //再出发的老兵依名册顺序占用队尾位置，保留等级、装备与特质。
            if let Some(crew) = &mut p.reembark_crew {
                for (vet, &home) in crew.citizens.drain(..).zip(&positions[newcomers..]) {
                    let id = self.alloc_entity_id();
                    let job = vet.job();
                    let traits: Vec<TraitId> = vet
                        .traits
                        .iter()
                        .filter_map(|&ti| TraitId::ALL.get(ti as usize).copied())
                        .collect();
                    let move_speed = self.resources.careers.hearthling_move_speed;
                    let attributes = vet.attributes;
                    let bonus = self.benefits_at(0, job, vet.job_levels_history[job.index()]).battle.stamina;
                    let max_hp = citizen_max_hp(vet.body, &vet.job_levels_history.clone(), attributes, bonus) * Citizen::appetite(&vet.extra_traits);
                    let mut citizen = Citizen {
                        id,
                        owner: 0,
                        name: vet.name.clone(),
                        role: vet.role.clone(),
                        race: vet.race(),
                        outfit_style: vet.outfit(),
                        job,
                        job_level: vet.job_level,
                        job_xp: vet.job_xp,
                        attributes,
                        protection_ticks: vet.protection_ticks.clone(),
                        job_levels_history: vet.job_levels_history.clone(),
                        job_xp_history: vet.job_xp_history,
                        allowed_jobs: vet.allowed_jobs.clone(),
                        work_orders: vet.work_orders,
                        working_for: None,
                        saved_work_orders: Default::default(),
                        avoid_taming: false,
                        avoid_training: false,
                        promotion_order: None,
                        gender: if vet.female { CitizenGender::Female } else { CitizenGender::Male },
                        mind: vet.mind,
                        body: vet.body,
                        spirit: vet.spirit,
                        trait_effects: crate::entity::TraitEffects::collect(&self.resources, &traits, &vet.extra_traits),
                        traits,
                        work_speed: vet.work_speed,
                        appearance_id: vet.appearance_id,
                        golem: None,
                        home_cell: home,
                        pos: home.as_vec3() + Vec3::new(0.5, 0.0, 0.5),
                        yaw: std::f32::consts::PI,
                        anim_state: AnimState::Idle,
                        anim_time: 0.0,
                        prev_anim_state: AnimState::Idle,
                        prev_anim_time: 0.0,
                        anim_blend: 1.0,
                        path: Default::default(),
                        move_speed,
                        idle_timer: 0.3,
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
                        task: CitizenTask::Idle,
                        party: if job.is_combat() { Some(0) } else { None },
                        hp: max_hp,
                        max_hp,
                        guts_ticks: 0,
                        guts: self.resources.max_guts(),
                        rescue_reserved_by: None,
                        rescue_requested: false,
                        recuperating_on_ground: false,
                        gear: vet.gear,
                        attack_cd: 0.0,
                        cleric: Default::default(),
                        food_energy: self.resources.meal_rules().initial,
                        sleepiness: self.resources.sleep_rules().initial_sleepiness(id),
                        happiness: 72.0,
                        morale_target: 72.0,
                        journal: Default::default(),
                        environment: Default::default(),
                        teleport_day: None,
                        thoughts: Vec::new(),
                        bubble: None,
                        extra_traits: vet.extra_traits,
                        social_satisfaction: vet.social_satisfaction,
                        prayer_need: 0,
                        social_timer: 0.0,
                        prayer_timer: 1.0,
                        preferences: vet.preferences,
                        last_appeal_pos: [0.0; 3],
                        last_appeal_score: 0.0,
                        conversation: None,
                        buffs: Default::default(),
                        melee: Default::default(),
                        attack_recovery: 0.0,
                        courage_pulse: None,
                        tonic_cd_hours: 0.0,
                    };
                    self.init_personality(&mut citizen);
                    self.citizens.push(citizen);
                    self.restore_titles(self.citizens.len() - 1, vet.titles, vet.item_titles);
                }
            }
        }
        let supplies = pending.as_ref().and_then(|p| p.supplies.as_ref());
        self.seed_starting_pack_for_town(0, self.kingdom, &loadout_key, first_resident, supplies);
        if let Some(crew) = pending.and_then(|p| p.reembark_crew) {
            self.land_reembark_cargo(crew);
        }
        self.journal_embark(first_resident);
        self.spawn_animal_companions(first_resident);
        self.refresh_terrain_visibility();
        self.discover_scenery();
        self.start_town_story(0);
        self.events.push(SimEvent::BannerPlaced {
            owner: 0, pos: self.camp_center,
        });
        self.ledger.mark_dirty();
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }


    //职业等级与工具取自该居民所属王国的职业描述。
    pub fn job_definition(&self, owner: u8, job: JobId) -> Option<&sh_assets::vanilla::jobs::VanillaJobDef> {
        let player = self.players.iter().find(|p| p.player_id == owner)?;
        let data = self.resources.vanilla.as_ref()?;
        let alias = job.alias(&self.resources);
        if matches!(job, JobId::Extension { .. }) && data.kingdoms.iter().any(|k| k.exclusive_jobs.contains(alias))
            && !player.kingdom_profile.is_some_and(|n| data.kingdoms[n as usize].exclusive_jobs.contains(alias)) {
            return None;
        }
        data.jobs.get(player.kingdom_idx, alias)
    }

    //委任、派遣和转职界面共用王国职业名。
    pub fn job_display_name(&self, owner: u8, job: JobId) -> &str {
        if let Some(name) = self.kingdom_profile(owner).and_then(|k| k.job_names.get(job.alias(&self.resources))) {
            return lang::label(name);
        }
        self.job_definition(owner, job).map_or_else(|| job.label(), |d| d.display_name.as_str())
    }

    //居民相关窗口使用同一份王国职业图标，扩展职业的路径由内容包提供。
    pub fn job_icon(&self, c: &Citizen) -> &str {
        self.job_definition(c.owner, c.job).and_then(|def| def.icon_path.as_deref())
            .unwrap_or_else(|| c.job.icon_path())
    }

    //内置职业按当前语言翻译，模组职业显示自己的名称。
    pub fn job_label(&self, c: &Citizen) -> String {
        if matches!(c.job, JobId::Extension { .. }) && let Some(def) = self.job_definition(c.owner, c.job) {
            return def.display_name.clone();
        }
        c.job.localized_label()
    }

    //按所属王国和当前职业等级显示称号，复职或读档后不需要保存额外文本。
    pub fn job_title(&self, c: &Citizen) -> String {
        let Some(def) = self.job_definition(c.owner, c.job) else { return c.job.localized_label() };
        self.resources.vanilla.as_ref().expect_text("sim.world_systems.profession_designation_requires_definition_resid").constants.job_text.title(def, c.job_level)
    }

    //取得该职业要求的实体物品编号。
    pub(crate) fn physical_talisman_res(&self, owner: u8, target: JobId) -> Option<ResourceId> {
        self.job_definition(owner, target)?.talisman_resource
    }

    //奖励工具在所属城镇投放，放置时即标记归属。
    pub(crate) fn drop_promotion_tools(&mut self, owner: u8, job: JobId, amount: u32, quality: ItemQuality) {
        let Some(id) = self.physical_talisman_res(owner, job) else {
            log::error!("{}", lang::trf("sim.world_systems.get_message_s_s_transfer", &[format_args!("{}", job.label())]));
            return;
        };
        let radius = self.resources.vanilla.as_ref().unwrap().embark.gift_radius;
        self.land_supplies(owner, radius, &[(id, amount as usize, quality)]);
    }

    //领取成功后归还原职业的成品和工具，换装并触发转职反馈。
    pub(crate) fn complete_promotion(&mut self, idx: usize, target: JobId, tool: Option<crate::storage::CarriedItem>) {
        self.finish_protection(idx);
        let owner = self.citizens[idx].owner;
        let previous_job = self.citizens[idx].job;
        if previous_job == JobId::Shepherd && target != previous_job {
            self.release_trailing_animals(idx);
        }
        self.citizens[idx].promotion_order = None;
        let pos = self.citizens[idx].pos;
        crate::work_supplies::drop_craft_pack(self, idx);
        self.return_job_tool(idx);
        //只在实际换岗后退出旧编队，取信物时撤回委任仍能继续原来的分工。
        if !target.is_combat() { self.clear_party_duties(idx); }
        let previous_level = self.citizens[idx].highest_level_for(target);
        let restored_lv = if previous_level == 0 && target != JobId::Worker && let Some(shrine) = self.custom_shrine(owner) {
            shrine.job_start_level.min(self.job_definition(owner, target).unwrap().max_level.max(1))
        } else { previous_level.max(1) };
        //换岗影响两个工坊的人手和等级，解除旧的等待时间，下一轮按新资格派工。
        self.reconsider_workshop(owner, previous_job);
        self.reconsider_workshop(owner, target);
        let c = &mut self.citizens[idx];
        c.gear.promotion_tool_quality = tool.map(|it| it.quality).unwrap_or_default();
        c.gear.promotion_tool_maker = tool.and_then(|it| it.maker);
        c.gear.promotion_component = tool.and_then(|it| it.component_id);
        //只在换岗成功时封存原职业进度，回到旧职业后取回当时的剩余经验。
        c.job_levels_history[previous_job.index()] = c.highest_level_for(previous_job);
        if c.job_xp > 0.0 {
            c.job_xp_history.insert(previous_job.index(), c.job_xp);
        }
        c.job = target;
        c.attack_recovery = 0.0;
        c.melee = Default::default();
        c.courage_pulse = None;
        c.attack_cd = 0.0;
        c.cleric = Default::default();
        c.work_orders = WorkOrderFlags::default();
        crate::world_gameplay::traits::refresh_vocation(c, self.resources.vanilla.as_ref().map(|v| &v.traits_thoughts));
        c.role = target.label().to_string();
        let joining = target.is_combat() && c.party.is_none();
        if joining { c.party = Some(0); }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        c.job_level = restored_lv;
        if target == JobId::Cleric {
            c.food_energy = c.food_energy.max(self.resources.meal_rules().famished);
        }
        c.job_xp = c.job_xp_history.remove(&target.index()).unwrap_or_default();
        c.job_levels_history[target.index()] = restored_lv;
        c.outfit_style = OutfitStyle::JobDefault;
        c.idle_timer = 0.05;
        self.change_job_equipment(idx);
        self.update_level_stat(idx);
        if joining { self.join_party_order(idx); }
        self.refresh_alert_role(idx);
        self.refresh_citizen_health(idx);

        //取信物途中可撤回委任，只有换装成功才按原职业的剩余人手决定是否退料。
        self.release_unstaffed_batches(owner, previous_job);
        self.remember_workshops(owner, [target]);
        self.reconsider_zone_work(owner, target);
        if target == JobId::Geomancer {
            self.unlock_geomancer_helper_recipes(owner);
        }
        self.events.push(SimEvent::CitizenPromoted { pos, job: target, owner, citizen_id: self.citizens[idx].id, level: restored_lv });
        if target == JobId::Carpenter {
            self.journal_note(idx, crate::town::journal::JournalEvent::Carpenter, "");
        }
        if previous_level == 0 && target != JobId::Worker {
            self.post_job_bulletin(idx, true);
        }
    }

    pub fn set_citizen_race(&mut self, citizen_id: u32, race: CitizenRace) {
        let Some(i) = self.citizens.iter().position(|c| c.id == citizen_id) else { return };
        let c = &self.citizens[i];
        if c.race == CitizenRace::Construct || self.is_child(c) || !self.resources.vanilla.as_ref()
            .is_some_and(|v| v.races.playable(race) && v.races.allows(race, c.job.alias(&self.resources))) { return; }
        let c = &mut self.citizens[i];
        c.race = race;
        if race.female_only(self.resources.vanilla.as_ref().unwrap()) {
            let mut spec = crate::entity::HumanAppearanceSpec::decode(c.appearance_id);
            c.gender = CitizenGender::Female;
            spec.is_female = true;
            c.appearance_id = spec.encode();
        }
    }

    pub fn set_citizen_outfit(&mut self, citizen_id: u32, style: OutfitStyle) {
        if let Some(c) = self.citizens.iter_mut().find(|c| c.id == citizen_id) {
            c.outfit_style = style;
        }
    }

    //个人分工与全镇暂停分别保存，关闭后停止相应工序。
    pub fn set_citizen_work_orders(&mut self, citizen_id: u32, flags: WorkOrderFlags) {
        let Some(idx) = self.citizens.iter().position(|c| c.id == citizen_id) else { return; };
        if self.on_expedition(&self.citizens[idx]) { return; }
        let c = &self.citizens[idx];
        let restart = flags.job && !c.work_orders.job;
        let (owner, job) = (c.owner, c.job);
        self.citizens[idx].work_orders = flags;
        if restart {
            if job.is_crafter(&self.resources) { self.reconsider_workshop(owner, job); }
            self.reconsider_zone_work(owner, job);
        }
        self.interrupt_disabled_work(idx);
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //职业入口、选种和配方使用本城在职人员的最高等级。暂停工作不丢失资格。
    pub fn job_staff_stats(&self, owner: u8, job: JobId) -> (usize, u8) {
        self.citizens.iter()
            .filter(|c| c.owner == owner && c.golem.is_none() && c.working_for.is_none() && !self.on_expedition(c)
                && (c.job == job || job == JobId::Farmer && self.job_work(c).groups.has(sh_assets::vanilla::jobs::TaskGroupMask::FARMING)))
            .fold((0, 0), |(count, level), c| (count + 1, level.max(c.job_level)))
    }

    //备料选工坊只看能接手制作的工匠。忙于其他工作的合格人员仍能稍后接单。
    pub fn available_crafter_level(&self, owner: u8, job: JobId) -> Option<u8> {
        self.citizens.iter().filter(|c| c.owner == owner && c.job == job && c.golem.is_none()
            && !c.is_incapacitated() && crate::ai::JobCapabilities::for_citizen(self, c).craft)
            .map(|c| c.job_level).max()
    }

    //界面下单和工地补单都从同一个编号序列取得订单号。
    pub fn enqueue_craft_order(&mut self, owner: u8, job: JobId, recipe_id: impl Into<String>, mode: CraftOrderMode) {
        let recipe_id = recipe_id.into();
        if matches!(mode, CraftOrderMode::Maintain(_)) && self.town(owner).preferences.update_maintain_orders
            && let Some(order) = self.workshops[job.index()].orders.iter_mut()
                .find(|o| o.owner == owner && o.recipe_id == recipe_id && matches!(o.mode, CraftOrderMode::Maintain(_))) {
            order.mode = mode;
            self.request_workshop(owner, job);
            return;
        }
        let oid = self.next_order_id;
        self.next_order_id += 1;
        self.workshops[job.index()].enqueue(owner, oid, recipe_id, mode);
        self.request_workshop(owner, job);
    }

    //精良及以上品质的物品记录制作时的工匠姓名，同一署名只存一次。
    fn stamp_item(&mut self, worker: usize, quality: ItemQuality) -> Option<u32> {
        if quality == ItemQuality::Normal { return None; }
        Some(self.record_author(crate::storage::ItemAuthor::Crafter(self.citizens[worker].name.clone())))
    }

    //同名城镇与工匠保留不同署名类型。
    pub(crate) fn record_author(&mut self, author: crate::storage::ItemAuthor) -> u32 {
        if let Some(index) = self.maker_names.iter().position(|entry| entry == &author) {
            return index as u32;
        }
        self.maker_names.push(author);
        (self.maker_names.len() - 1) as u32
    }

    //读取物品自身记录的署名，不依赖工匠当前是否在城中。
    pub fn maker_name(&self, maker: Option<u32>) -> Option<&crate::storage::ItemAuthor> {
        self.maker_names.get(maker? as usize)
    }

    //先在台面生成实物，再由工匠收走。魔像和其他摆件一样要部署后才能工作。
    pub(crate) fn create_craft_products(
        &mut self, rec: &ResolvedRecipe, bench: Option<u32>, pos: Vec3, worker: usize,
    ) -> Option<Vec<crate::storage::CarriedItem>> {
        let job = rec.job;
        let owner = self.citizens[worker].owner;
        let created = bench.and_then(|id| self.furniture.iter().find(|f| f.id == id))
            .map_or(pos + Vec3::Y, |f| f.work_surface(&self.resources));
        let tool;
        let outputs = if rec.produces.is_empty() && let Some(tj) = rec.talisman_job {
            let id = self.physical_talisman_res(owner, tj)?;
            tool = [(id, 1u32)];
            &tool[..]
        } else {
            rec.produces.as_slice()
        };
        if outputs.is_empty() {
            *self.reserve_entry(owner, &rec.output_key) += rec.reserve_yield;
        }
        let mut rolled;
        let outputs = if rec.variable_yields.is_empty() { outputs } else {
            rolled = outputs.to_vec();
            for &(row, max) in &rec.variable_yields {
                rolled[row].1 = self.loot_count([rolled[row].1, u32::from(max)]);
            }
            &rolled[..]
        };
        //同一城镇的工坊可能同时完成，出货时再次核对余额，一批只扣一次款。
        let currency = self.resources.vanilla.as_ref().and_then(|data| data.recipes.currency);
        let income: u32 = outputs.iter().filter(|(id, _)| Some(*id) == currency).map(|(_, qty)| qty).sum();
        if rec.gold_cost > 0 || income > 0 {
            let balance = self.player_gold(owner).checked_sub(rec.gold_cost)?.checked_add(income)?;
            self.set_player_gold(owner, balance);
        }
        let physical = outputs.iter().copied().filter(|(id, _)| Some(*id) != currency);
        let mut products = self.make_craft_items(worker, rec.min_level, rec.source_id, physical);
        //授粉设备的主产物和伴生产物继承设备品质。分群等其他工序不重复抽取。
        let crops = self.crops.clone();
        if let Some(f) = bench.and_then(|id| self.furniture.iter().find(|f| f.id == id))
            && let Some(rule) = crops.pollinators.get(&f.uri)
            && outputs.first().is_some_and(|&(id, _)| id == rule.product) {
            let (quality, cell) = (f.quality, f.cell);
            if let Some(extra) = &rule.bonus {
                let (bonus, _) = self.draw_owned_loot(owner, cell, extra);
                products.extend(self.make_craft_items(worker, rec.min_level, rec.source_id, bonus.into_iter().map(|(id, _)| (id, 1))));
            }
            for product in &mut products {
                product.quality = quality;
                product.maker = None;
            }
        }
        self.ledger.mark_dirty();
        for i in 0..products.len().max(1) {
            let product = products.get(i).map(|p| (p.component_id.map_or(0, |id| id.get()), p.resource_id()));
            self.events.push(SimEvent::ItemCrafted { pos: created, job, owner, product,
                citizen_id: self.citizens[worker].id, level: self.citizens[worker].job_level });
        }
        if self.ace_enabled() && self.town(owner).preferences.show_legendary_craft_notification
            && let Some(item) = products.iter().find(|p| p.quality == ItemQuality::Masterwork) {
            let text = format!("{} · {}", self.citizens[worker].name, self.resources.get(item.resource_id()).display_name);
            self.push_bulletin_for(owner, crate::ecology::BulletinKind::Info, lang::tr("ace_masterwork").into(), text, None, Vec::new());
        }
        Some(products)
    }

    //普通配方与模组工作共用产量补丁、品质、食物时效和工匠署名。
    pub(crate) fn make_craft_items(&mut self, worker: usize, min_level: u8, source: Option<sh_assets::vanilla::RecipeId>,
        outputs: impl Iterator<Item = (ResourceId, u32)>) -> Vec<crate::storage::CarriedItem> {
        let mut products = Vec::new();
        let mut chances = None;
        for (id, count) in outputs {
            let product = self.resources.get(id);
            let pile = self.resources.activities.piles.contains_key(&product.uri);
            let variable = product.meta.variable_quality && !pile;
            let tracked = product.tracked_object;
            let mut call = self.citizens[worker].mod_call(&product.uri, f64::from(count));
            call.tick = self.tick_count;
            //合堆只是包装原件，产量加成不能复制堆内的物资。
            let count = if pile { count } else {
                self.resources.native.numeric(sh_assets::native::Point::CraftYield, call, &product.uri, |n| n)
                    .round().clamp(0.0, f64::from(u16::MAX)) as u32
            };
            for _ in 0..count {
                let quality = if variable {
                    let row = chances.get_or_insert_with(|| self.craft_quality_chances(&self.citizens[worker], min_level, source));
                    crate::crafting::roll_item_quality(*row, self.next_rand_f32())
                } else { ItemQuality::Normal };
                let food = crate::scheduler::fresh_food(self, id);
                if quality != ItemQuality::Normal { self.remember_craft(worker, id, quality); }
                products.push(crate::storage::CarriedItem {
                    food,
                    maker: self.stamp_item(worker, quality),
                    component_id: if tracked { std::num::NonZeroU32::new(self.alloc_entity_id()) } else { None },
                    ..crate::storage::CarriedItem::new(id, quality, 1)
                });
            }
        }
        products
    }

    //矿区包围盒与可开挖地图边界一致，避免靠近边缘时渲染和派工使用不同的范围。
    pub fn create_mining_rect_owned(
        &mut self,
        owner: u8,
        a: IVec2,
        b: IVec2,
        top_y: i32,
        depth: i32,
        is_tunnel: bool,
    ) -> Option<u32> {
        let rules = self.resources.construction_rules();
        let depth = depth.clamp(1, if is_tunnel { rules.mine_cell_height } else { 8 });
        let min_x = a.x.min(b.x).max(1);
        let max_x = a.x.max(b.x).min(self.terrain.size_x() - 2);
        let min_z = a.y.min(b.y).max(1);
        let max_z = a.y.max(b.y).min(self.terrain.size_z() - 2);
        let max_y = top_y.min(self.terrain.size_y() - 2);
        if max_y < 1 || min_x > max_x || min_z > max_z { return None; }
        if max_x - min_x >= rules.mine_max_length || max_z - min_z >= rules.mine_max_length { return None; }
        let min_y = (max_y - depth + 1).max(1);
        let min = IVec3::new(min_x, min_y, min_z);
        let max = IVec3::new(max_x, max_y, max_z);

        let cells = collect_mining_cells(&self.terrain, min, max);
        self.merge_mining_cells(owner, cells, is_tunnel)
    }

    //裁剪按矿区归属撤回工人，受雇者由派工城镇管理。
    pub fn subtract_mining_volume_owned(&mut self, owner: Option<u8>, min: IVec3, max: IVec3) -> usize {
        let inside = |cell: IVec3| cell.cmpge(min).all() && cell.cmple(max).all();
        for i in 0..self.citizens.len() {
            if let CitizenTask::MineWork { zone_id, cell, .. } = self.citizens[i].task
                && inside(cell)
                && owner.is_none_or(|o| self.mining_zones.iter().any(|z| z.id == zone_id && z.owner == o))
            {
                interrupt_citizen_task(self, i, false);
            }
        }
        let mut removed = 0;
        self.mining_zones.retain_mut(|zone| {
            if owner.is_some_and(|o| zone.owner != o) { return true; }
            if zone.min.cmpgt(max).any() || zone.max.cmplt(min).any() { return true; }
            let before = zone.cells.len();
            zone.cells.retain(|entry| !inside(entry.cell));
            removed += before - zone.cells.len();
            if zone.cells.len() != before {
                zone.fit_bounds();
                zone.refresh_frontier(&self.terrain);
            }
            zone.remaining_count() > 0
        });
        removed
    }

    // 为指定玩家划定狩猎区
    pub fn create_trapping_rect_owned(&mut self, owner: u8, a: IVec2, b: IVec2) -> Option<u32> {
        let min_xz = IVec2::new(a.x.min(b.x), a.y.min(b.y));
        let max_xz = IVec2::new(a.x.max(b.x), a.y.max(b.y));
        let center = self.animal_zone_center(a, b, true)?;
        let rocky = self.rocky_trapping_ground(min_xz, max_xz, center.y - 1);
        let id = self.alloc_entity_id();
        self.trapping_zones.push(TrappingZone {
            owner,
            id,
            min_xz,
            max_xz,
            target: None,
            floor_y: center.y,
            rocky,
            surveyed: false,
            spawn_hours: 0.0,
            pending_trap: None,
            trap_timer: 0.0,
            armed_traps: 0,
            traps: Vec::new(),
        });
        Some(id)
    }

    //标记只记录请求方，实物离地时才交给工人。
    pub(crate) fn mark_loot(&mut self, owner: u8, index: usize) {
        let item = &mut self.dropped_items[index];
        item.loot_requested_by = Some(owner);
        item.haul_retry_at = 0.0;
        self.spatial.layout.items += 1;
    }

    //允许主动拾取敌营物资，本城散货只提高优先级，不能抢走其他城镇的货物或标记。
    pub fn loot_items_rect(&mut self, owner: u8, a: IVec2, b: IVec2) -> usize {
        let min_x = a.x.min(b.x);
        let max_x = a.x.max(b.x);
        let min_z = a.y.min(b.y);
        let max_z = a.y.max(b.y);
        let mut count = 0usize;
        for i in 0..self.dropped_items.len() {
            let item = &self.dropped_items[i];
            if item.stored_slot.is_some() || item.loot_requested_by.is_some() || item.clear_requested_by.is_some()
                || !(min_x..=max_x).contains(&item.cell.x) || !(min_z..=max_z).contains(&item.cell.z)
                || self.drop_owner(item).is_some_and(|id| id != owner)
                || !self.terrain_explored_for(owner, item.pos) { continue; }
            self.mark_loot(owner, i);
            count += 1;
        }
        if count > 0 { self.request_hauling(owner); }
        count
    }

    //撤销敌营拾取时立即复核正在赶路和顺路取货的工人，保留其余合法预约。
    pub(crate) fn cancel_loot_requests(&mut self, owner: Option<u8>, inside: impl Fn(IVec3) -> bool) -> usize {
        let mut workers = std::collections::HashSet::new();
        let mut count = 0;
        for item in &mut self.dropped_items {
            if item.loot_requested_by.is_some_and(|id| owner.is_none_or(|o| o == id)) && inside(item.cell) {
                item.loot_requested_by = None;
                if item.camp_loot.is_some() && let Some(worker) = item.reserved_by { workers.insert(worker); }
                count += 1;
            }
        }
        if count > 0 { self.spatial.layout.items += 1; }
        if !workers.is_empty() {
            for i in 0..self.citizens.len() {
                let c = &mut self.citizens[i];
                if workers.contains(&c.id) && let Some(&mut slot) = c.task.haul_slot_mut() {
                    crate::hauling::recheck(self, i, slot);
                }
            }
        }
        count
    }

    //按归属过滤取消框选范围内的指令。
    pub fn cancel_all_tasks_rect_owned(&mut self, owner: Option<u8>, a: IVec2, b: IVec2) -> usize {
        let mut count = self.cancel_orders_rect(owner, a, b);
        count += self.cancel_item_clearing(owner, |cell| {
            (a.x.min(b.x)..=a.x.max(b.x)).contains(&cell.x) && (a.y.min(b.y)..=a.y.max(b.y)).contains(&cell.z)
        });
        let min_x = a.x.min(b.x);
        let max_x = a.x.max(b.x);
        let min_z = a.y.min(b.y);
        let max_z = a.y.max(b.y);

        count += self.cancel_loot_requests(owner, |cell| {
            (min_x..=max_x).contains(&cell.x) && (min_z..=max_z).contains(&cell.z)
        });

        count += self.subtract_mining_volume_owned(
            owner,
            IVec3::new(min_x, 0, min_z),
            IVec3::new(max_x, self.terrain.size_y() - 1, max_z),
        );

        for index in (0..self.trapping_zones.len()).rev() {
            let tz = &self.trapping_zones[index];
            let owned = owner.is_none_or(|o| tz.owner == o);
            let overlaps = !(tz.max_xz.x < min_x || tz.min_xz.x > max_x || tz.max_xz.y < min_z || tz.min_xz.y > max_z);
            if owned && overlaps {
                self.remove_trapping_zone(index);
                count += 1;
            }
        }

        let mut removed_ladders = Vec::new();
        self.standalone_ladders.retain(|lad| {
            let owned = owner.is_none_or(|o| lad.owner == o);
            let hit = owned
                && lad.base.x >= min_x
                && lad.base.x <= max_x
                && lad.base.z >= min_z
                && lad.base.z <= max_z;
            if hit {
                removed_ladders.push((lad.base, lad.built.clone()));
                false
            } else {
                true
            }
        });
        if !removed_ladders.is_empty() { self.rev_world_state = self.rev_world_state.wrapping_add(1); }
        for (base, segments) in removed_ladders {
            for (dy, built) in segments.into_iter().enumerate() {
                if built { self.terrain.remove_built_ladder(base + IVec3::Y * dy as i32); }
            }
            count += 1;
        }
        count
    }

    //拉响警报时解除恐慌并召回平民，勇气由安全点定时鼓舞。
    pub fn toggle_town_alert(&mut self, owner: u8) {
        let active = !self.town(owner).town_alert;
        self.town_mut(owner).town_alert = active;
        self.town_mut(owner).safety = Default::default();
        if active {
            for i in 0..self.citizens.len() {
                if self.citizens[i].owner != owner { continue; }
                if self.citizens[i].is_incapacitated() {
                    continue;
                }
                self.refresh_alert_role(i);
                let keep_task = matches!(
                    self.citizens[i].task,
                    CitizenTask::Rescue { .. }
                        | CitizenTask::CollectTool(_)
                        | CitizenTask::Promoting { .. }
                        | CitizenTask::Fight { .. }
                );
                if !keep_task && self.citizens[i].responds_to_alert(self) {
                    crate::scheduler::interrupt_citizen_task(self, i, false);
                    crate::survival_tasks::drop_held_item_now(self, i);
                    self.citizens[i].idle_timer = 0.0;
                    self.citizens[i].bubble = Some((crate::survival::BubbleKind::Alert, 2.5));
                } else if self.citizens[i].job.is_combat() {
                    self.citizens[i].idle_timer = 0.0;
                    self.citizens[i].bubble = Some((crate::survival::BubbleKind::Alert, 2.0));
                }
            }
        } else {
            for i in 0..self.citizens.len() {
                if self.citizens[i].owner != owner { continue; }
                self.citizens[i]
                    .buffs
                    .active
                    .retain(|b| !matches!(b.kind, crate::buffs::BuffKind::TownAlertCourage | crate::buffs::BuffKind::AlertReady));
                if self.citizens[i].is_incapacitated() {
                    continue;
                }
                if !self.citizens[i].job.is_combat()
                    && matches!(self.citizens[i].task, CitizenTask::Idle | CitizenTask::MoveTo | CitizenTask::Fight { .. })
                {
                    if matches!(self.citizens[i].task, CitizenTask::Fight { .. }) {
                        crate::scheduler::interrupt_citizen_task(self, i, false);
                    } else {
                        self.citizens[i].path.clear();
                        self.citizens[i].task = CitizenTask::Idle;
                        self.citizens[i].set_anim(AnimState::Idle, false);
                    }
                    self.citizens[i].idle_timer = 0.0;
                }
            }
        }
        self.events.push(SimEvent::TownAlertToggled {
            owner, active,
        });
    }

    //将游戏时钟跳转到指定时刻。
    pub fn set_time_of_day(&mut self, hour: f32) {
        if let Some(is_night) = self.calendar.set_hour(hour) {
            self.events.push(SimEvent::DayPhaseChanged { is_night });
        }
    }

    //矿区和地基共用工人的开挖动作与统计。
    pub(crate) fn record_excavation(&mut self, cell: IVec3, worker: usize) {
        self.record_stat(worker, "performed_actions/mine", 1);
        let c = &self.citizens[worker];
        self.events.push(SimEvent::HarvestHit {
            pos: c.pos, yaw: c.yaw, citizen_id: c.id, pickaxe: true,
        });
        self.events.push(SimEvent::TerrainDug { pos: cell.as_vec3() + Vec3::splat(0.5) });
    }

    //矿物按工人最终站位散落。
    pub(crate) fn complete_mine_voxel(&mut self, cell: IVec3, worker: usize) {
        let mat = self.terrain.get(cell.x, cell.y, cell.z);
        if !mat.is_solid() || mat == VoxelMaterial::Bedrock {
            return;
        }
        if !self.set_terrain_voxel(cell, VoxelMaterial::Air) { return; }
        self.record_excavation(cell, worker);
        let c = &self.citizens[worker];
        let (owner, stand) = (c.work_player(), c.cell_pos());
        let pos = cell.as_vec3() + Vec3::splat(0.5);

        let rules = self.resources.vanilla.as_ref().unwrap().clone();
        let block_key = match mat {
            VoxelMaterial::Grass
            | VoxelMaterial::GrassEdge1
            | VoxelMaterial::GrassEdge2
            | VoxelMaterial::GrassHills
            | VoxelMaterial::GrassHillsEdge1
            | VoxelMaterial::GrassHillsEdge2 => "grass",
            VoxelMaterial::Dirt
            | VoxelMaterial::DirtEdge
            | VoxelMaterial::SoilLight
            | VoxelMaterial::SoilDark => "dirt",
            VoxelMaterial::Clay => "clay",
            VoxelMaterial::Rock1
            | VoxelMaterial::Rock2
            | VoxelMaterial::Rock3
            | VoxelMaterial::Rock4
            | VoxelMaterial::Rock5
            | VoxelMaterial::Rock6 => "rock",
            _ => match mat.ore_key(&rules.landmarks) {
                Some(key) => key,
                None => return,
            },
        };

        let blocks = &rules.ecology.biome(self.biome).mining_loot_by_kind;
        //显式放置的黏土格优先使用专用掉落表，自然黏土随泥土开采。
        let key = if mat == VoxelMaterial::Clay && !blocks.contains_key("clay") { "dirt" } else { block_key };
        let Some(table) = blocks.get(key) else { return; };
        let (mut items, gold) = self.draw_owned_loot(owner, cell, table);
        //按镐的品质表从高到低抽取，保留矿脉本身提供的更高品质。
        let resources = self.resources.clone();
        if !items.is_empty() && let Some(slot) = self.citizens[worker].gear.slot(crate::GearSlot::Tools)
            && let Some(pick) = resources.get(slot.resource).meta.equipment.as_ref().and_then(|eq| eq.attachments.pick.as_ref())
            && !pick.quality.is_empty() {
            for (_, quality) in &mut items {
                let mut roll = self.next_rand_f32();
                for &(grade, chance) in &pick.quality {
                    roll -= chance;
                    if roll < 0.0 {
                        *quality = (*quality).max(crate::storage::ItemQuality::from_u8(grade));
                        break;
                    }
                }
            }
        }
        //宿主负责抽签和物品归属，产出倍率交给本体及扩展按顺序结算。
        use sh_assets::native::{Point, abi};
        let mut call = abi::Call::new(key, 1.0);
        call.owner = u32::from(owner);
        call.tick = self.tick_count;
        call.pos = pos.to_array();
        if self.town(owner).has_banner(TownBannerBuff::Strength) {
            call.flags |= abi::STRENGTH;
            call.args[0] = f64::from(self.next_rand_f32());
            call.args[1] = f64::from(rules.town_bonuses.mining_double_chance);
        }
        let copies = self.resources.native.numeric(Point::MiningYield, call, key, |n| n).round().clamp(0.0, 255.0) as u32;
        if copies == 0 { items.clear(); }
        let size = items.len();
        for _ in 1..copies { items.extend_from_within(..size); }
        if gold > 0 && copies != 1 {
            let base = self.shop_gold(owner).saturating_sub(gold);
            self.set_player_gold(owner, base.saturating_add(gold.saturating_mul(copies)));
        }
        self.drop_gathered_items(owner, stand, items);
    }
}

use sh_assets::i18n::{self as lang, ExpectText as _};
use sh_assets::i18n::t;

use crate::{BulletinKind, Citizen, CropId, GameWorld, ResolvedRecipe, SimEvent};
use crate::buffs::BuffKind;
use crate::calendar::SIM_SECONDS_PER_HOUR;

impl GameWorld {
    //工作结果只向有相应经验条目的职业发奖。
    pub(crate) fn award_job_action(&mut self, i: usize, action: &str) {
        if let Some(stat) = self.resources.titles.job_actions.get(action).cloned() {
            self.record_stat(i, &stat, 1);
        }
        if matches!(action, "heal_entity" | "heal_entity_in_combat") {
            self.record_stat(i, "totals/heals", 1);
            if self.citizens[i].job == crate::JobId::Herbalist {
                self.record_stat(i, "job_activities/herbalist_treatments", 1);
            }
        }
        let c = &self.citizens[i];
        let Some(reward) = self.job_definition(c.owner, c.job).and_then(|d| d.xp_rewards.get(action)) else { return };
        self.award_experience(i, *reward as f32, true);
    }

    //作物专属条目优先于统一的收获经验。
    pub(crate) fn award_crop_xp(&mut self, i: usize, crop: CropId) {
        self.record_stat(i, "job_activities/farmer_harvests", 1);
        if let Some(&reward) = self.job_work(&self.citizens[i]).harvest_xp.get(crop.0 as usize) {
            self.award_experience(i, reward as f32, true);
        }
    }

    //按工匠所属王国取单件奖励。先计好奇心和等级差，取整后再计智慧日。
    pub fn craft_item_experience(&self, c: &Citizen, recipe: &ResolvedRecipe) -> f32 {
        if c.job != recipe.job || c.job_level < recipe.min_level || !self.job_can_level(c) { return 0.0; }
        let Some(&Some(base)) = self.job_work(c).craft_xp.get(recipe.min_level as usize) else { return 0.0 };
        let divisor = f32::from(c.job_level.saturating_sub(recipe.min_level).max(1));
        ((base as f32 + c.curiosity_bonus(self)) / divisor).round() * self.experience_multiplier(c)
    }

    //成品逐件授予经验，批次中途升级后重算等级差。只记入城镇储备的配方按一次结算。
    pub(crate) fn award_craft_xp(&mut self, i: usize, recipe: &ResolvedRecipe, count: usize) {
        for _ in 0..count.max(1) {
            let gain = self.craft_item_experience(&self.citizens[i], recipe);
            if gain == 0.0 { break; }
            self.credit_experience(i, gain);
        }
    }

    //每个职业单独保留值勤时间。站岗由战斗阶段推进，巡逻由寻路阶段推进。
    pub(crate) fn accrue_protection(&mut self, i: usize, at_post: bool) {
        let c = &self.citizens[i];
        let reward = self.job_work(c).protection_xp;
        if reward == 0 || !c.work_orders.job || !self.town(c.owner).work_enabled.job || !self.job_can_level(c) { return; }
        let c = &mut self.citizens[i];
        c.protection_ticks[c.job.index()] += 1;
        if at_post { c.melee.post_tick = Some(self.tick_count); }
    }

    //在值勤结束时逐段发奖。累计时间恰好等于门槛时保留到下一段，不加好奇心。
    pub(crate) fn finish_protection(&mut self, i: usize) {
        let period = self.job_levels.protection_period;
        let c = &mut self.citizens[i];
        c.melee.post_tick = None;
        let elapsed = &mut c.protection_ticks[c.job.index()];
        if *elapsed <= period { return; }
        let awards = (*elapsed - 1) / period;
        *elapsed -= awards * period;
        let reward = self.job_work(&self.citizens[i]).protection_xp;
        for _ in 0..awards {
            if !self.job_can_level(&self.citizens[i]) { break; }
            self.award_experience(i, reward as f32, false);
        }
    }

    //击杀者的位置决定参战范围，所属城镇同时决定经验与拾取权。
    pub(crate) fn combat_credit(&self, source: u32) -> Option<(u8, glam::Vec3)> {
        if let Some(i) = self.spatial.battle_citizens.get(source) {
            let c = &self.citizens[i];
            return Some((c.owner, c.pos));
        }
        if let Some(town) = self.towns.iter().find(|t| t.story.visits.guarding_cat() == Some(source)) {
            return self.wild_critters.iter().find(|w| w.id == source).map(|w| (town.owner, w.pos.into()));
        }
        self.furniture.iter().find(|f| f.id == source).map(|f| (f.owner, f.pos))
    }

    //参战想法独立于经验。见过敌人或在击杀双方附近的同城居民只参与一次结算。
    pub(crate) fn reward_combat_participants(&mut self, (owner, origin): (u8, glam::Vec3), pos: glam::Vec3,
        reward: f32, threatening: bool, memory: Option<&crate::combat::defense::EnemyMemory>, attacker: u32) {
        let data = self.resources.vanilla.as_ref().expect_text("sim.job_experience.war_awards_require_definition_monsters");
        let radius_sq = data.constants.experience.combat_radius_sq;
        let (enemy, ally) = (pos.floor(), origin.floor());
        for i in 0..self.citizens.len() {
            let c = &self.citizens[i];
            if c.owner != owner || c.golem.is_some() || self.on_expedition(c) { continue; }
            let earns_xp = reward > 0.0 && self.job_work(c).is_combat && self.job_can_level(c);
            let assist = c.id != attacker && self.job_work(c).is_combat
                && self.resources.titles.population.contains_key("totals/assists");
            if !earns_xp && !assist && !c.has_trait_uri("stonehearth:traits:courageous") { continue; }
            let cell = c.pos.floor();
            if cell.distance_squared(enemy) > radius_sq && cell.distance_squared(ally) > radius_sq
                && !memory.is_some_and(|m| m.seen_by.contains_key(&c.id))
                && !(threatening && !c.is_incapacitated() && self.sees_opponent(c, pos)) { continue; }
            if assist { self.record_stat(i, "totals/assists", 1); }
            if earns_xp { self.award_experience(i, reward, true); }
            crate::world_gameplay::traits::protected(&mut self.citizens[i], self.resources.vanilla.as_ref().map(|v| &v.traits_thoughts));
        }
    }

    //智慧日对制作和其他职业的基础经验使用同一倍率。
    fn experience_multiplier(&self, c: &Citizen) -> f32 {
        let wisdom = if c.buffs.has(BuffKind::Cheer(crate::buffs::CheerDay::Wisdom)) { self.resources.town_bonuses().wisdom_multiplier } else { 1.0 };
        wisdom * self.mod_state.resident_effects(&self.resources, c).experience_rate()
    }

    //普通工作在职业倍率之后计入好奇心。
    pub(crate) fn award_experience(&mut self, i: usize, amount: f32, add_curiosity: bool) {
        if amount <= 0.0 { return; }
        let c = &self.citizens[i];
        let bonus = if add_curiosity { c.curiosity_bonus(self) } else { 0.0 };
        self.credit_experience(i, amount * self.experience_multiplier(c) + bonus);
    }

    //一次跨过多级时按新的累计等级计算下一次门槛，满级后清除溢出经验。
    fn credit_experience(&mut self, i: usize, gain: f32) {
        let Some(max_level) = self.next_job_limit(&self.citizens[i]) else { return };
        let c = &self.citizens[i];
        let key = c.job.alias(&self.resources);
        let mut call = c.mod_call(key, f64::from(gain));
        call.tick = self.tick_count;
        let gain = self.resources.native.numeric(sh_assets::native::Point::Experience, call, key, |n| n)
            .clamp(0.0, f64::from(u32::MAX)) as f32;
        self.citizens[i].job_xp += gain;
        while self.citizens[i].job_level < max_level {
            let need = self.citizens[i].xp_to_next_level(&self.resources) as f32;
            if self.citizens[i].job_xp < need { break; }
            self.citizens[i].job_xp -= need;
            self.raise_job_level(i, true);
        }
        if self.citizens[i].job_level >= max_level {
            self.citizens[i].job_xp = 0.0;
        }
    }

    //调试时按当前职业的上限逐级结算。满经验保留升级事件，避免批量生成逐级公告。
    pub(crate) fn dev_level_job(&mut self, i: usize, to_max: bool) -> bool {
        let Some(limit) = self.next_job_limit(&self.citizens[i]) else { return false };
        let current = self.citizens[i].job_level;
        let target = if to_max { limit } else { current + 1 };
        for _ in current..target {
            self.raise_job_level(i, !to_max);
        }
        if target == limit { self.citizens[i].job_xp = 0.0; }
        true
    }

    //检查居民当前职业是否还能继续升级。
    pub fn job_can_level(&self, c: &crate::Citizen) -> bool {
        self.next_job_limit(c).is_some()
    }

    //资格检查和经验结算按所属王国的职业上限执行。
    fn next_job_limit(&self, c: &crate::Citizen) -> Option<u8> {
        self.job_work(c).level_cap.filter(|&limit| c.job_level < limit)
    }

    //工作、社会教学、外派和开发者指令共用逐级结算，保留受伤程度和生活需求。
    pub(crate) fn raise_job_level(&mut self, i: usize, announce: bool) {
        let before = self.cleric_perks(&self.citizens[i]);
        let c = &mut self.citizens[i];
        c.job_level += 1;
        c.job_levels_history[c.job.index()] = c.job_level;
        self.update_level_stat(i);
        self.refresh_citizen_health(i);
        let c = &mut self.citizens[i];
        crate::survival::add_vanilla_thought(c, self.resources.vanilla.as_ref().map(|v| &v.traits_thoughts),
            "stonehearth:thoughts:job:gained_a_level", lang::tr("sim.job_experience.career_promotion"), 6, 12.0);
        self.events.push(SimEvent::CitizenLevelUp { citizen_id: c.id, pos: c.pos, level: c.job_level, owner: c.owner, job: c.job });
        let (owner, job) = (c.owner, c.job);
        self.reconsider_workshop(owner, job);
        self.reconsider_zone_work(owner, job);
        let after = self.cleric_perks(&self.citizens[i]);
        self.citizens[i].cleric.refresh_auras(before, after);
        self.equipment_dirty = true;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        if announce { self.post_job_bulletin(i, false); }
    }

    //保留事件当时的职业、称号与等级，镜头跟随居民当前位置。
    pub(crate) fn post_job_bulletin(&mut self, i: usize, promotion: bool) {
        let c = &self.citizens[i];
        let (id, owner, job, level) = (c.id, c.owner, c.job, c.job_level);
        let Some(def) = self.job_definition(owner, job) else { return };
        if promotion && !def.perks.iter().any(|p| p.level <= level) { return; }
        let header = if promotion { "promote_bulletin" } else { "level_up_bulletin" };
        let text = &self.resources.vanilla.as_ref().expect_text("sim.job_experience.job_announcements_need_definition_resident").constants.job_text;
        let title = text.announcement(def, &c.name, level, promotion);
        let message = t(&format!("stonehearth.ui.game.bulletin.{header}.title"))
            .replace("[name(i18n_data.entity)]", &c.name);
        self.push_bulletin(BulletinKind::Profession { job, level, promotion }, title, message, None, Vec::new());
        let b = &mut self.bulletins[0];
        b.recipient = Some(owner);
        b.zoom_to_citizen = Some(id);
        b.expires_at = Some(self.sim_time + SIM_SECONDS_PER_HOUR);
    }
}

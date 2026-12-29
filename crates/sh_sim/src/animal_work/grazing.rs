use sh_assets::i18n::ExpectText as _;
use glam::{IVec3, Vec3};
use sh_assets::defs::ResourceCatalog;
use sh_assets::vanilla::{PastureAnimalDef, pasture::AnimalStats};

use super::{GameWorld, HerdAction, LivestockAnimal, LivestockKind, PastureZone};
use crate::pathfinder::pasture_path;
use crate::scheduler::adjacent_or_self_cells;
use crate::world_gameplay::step_along_voxel_path;

impl LivestockAnimal {
    //热量降到当前阶段的饥饿线时寻找饲料，尚未孵化的蛋不进食。
    pub fn hungry(&self, resources: &ResourceCatalog) -> bool {
        self.stage(resources).animal.as_ref().is_some_and(|stats| self.calories <= stats.hungry)
    }

    //营养不良会暂停产出并禁用屠宰指令。
    pub fn malnourished(&self, resources: &ResourceCatalog) -> bool {
        self.stage(resources).animal.as_ref().is_some_and(|stats| self.calories <= stats.malnourished)
    }

    //进食动作由客户端按物种循环，结束时才扣除一份饲料。
    pub fn eating(&self) -> bool {
        self.activity == HerdAction::Eating
    }

    //归栏前先保留牧羊人的跟随任务。
    pub fn following(&self) -> bool {
        matches!(self.activity, HerdAction::Following(_) | HerdAction::AwaitingChange(_))
    }

    //领队已经出发领取信物，牲畜原地等候换岗结果。
    pub fn waiting_for_promotion(&self) -> bool {
        matches!(self.activity, HerdAction::AwaitingChange(_))
    }

    //成年以后允许标记，取消已有标记不受此条件限制。
    pub fn can_slaughter(&self, resources: &ResourceCatalog) -> bool {
        self.growth_left <= 0.0 && !self.malnourished(resources) && !self.slaughter_marked
    }

    //每只动物有固定的代谢周期，读取或切换阶段不会推进世界随机数。
    pub(super) fn calorie_interval(resources: &ResourceCatalog, seed: u32, id: u32) -> f32 {
        crate::world_gameplay::space::personal_interval(seed, id, resources.meal_rules().behavior.calorie_interval_seconds)
    }

    //受饿时按食物常量扣血，幼畜使用自己的消耗量和热量下限。
    fn burn(&mut self, stats: &AnimalStats, resources: &ResourceCatalog, seed: u32) {
        self.burn_timer += Self::calorie_interval(resources, seed, self.id);
        self.calories = (self.calories - stats.calorie_loss).max(stats.min_calories);
        if self.calories <= stats.malnourished {
            self.hp = self.hp.saturating_sub(resources.meal_rules().hourly_health_loss.round() as u8);
            self.slaughter_marked = false;
        }
    }

    //跟随时先计入牧羊人的职业加成，再应用动物自身的状态倍率。
    pub(super) fn movement_speed(&self, resources: &ResourceCatalog, speed_bonus: f32) -> f32 {
        let Some(stats) = &self.stage(resources).animal else { return 0.0 };
        let mut speed = stats.speed + speed_bonus;
        if let Some(effect) = self.climate { speed *= effect.speed; }
        if self.calories <= stats.malnourished { speed *= resources.herding.starving_speed; }
        speed * super::SPEED_UNIT
    }

    //已经进入牧场的动物只在栏内寻路，防止为了绕障碍离栏。
    fn graze(&mut self, zone: &mut PastureZone, terrain: &crate::VoxelWorld, def: &PastureAnimalDef,
             resources: &ResourceCatalog, stats: &AnimalStats) {
        let pos = Vec3::from_array(self.pos);
        let cell = pos.floor().as_ivec3();
        //投喂点被搬空或两侧重新通行时，按当前能吃到的实物扣除一份。
        if self.eating() {
            if let Some(index) = zone.feed_piles.iter().position(|f| f.near(cell) && f.accessible(terrain)) {
                let food = zone.feed_piles[index].food(def);
                if self.anim_time < stats.bite_seconds * f32::from(food.eat_loops) { return; }
                zone.feed_piles[index].servings -= 1;
                if zone.feed_piles[index].servings == 0 { zone.feed_piles.remove(index); }
                let was_malnourished = self.calories <= stats.malnourished;
                self.calories = (self.calories + food.calorie_gain).min(stats.max_calories);
                self.care(resources, was_malnourished, false);
                self.stop_for(HerdAction::Roam);
                self.idle_timer = 1.0;
                return;
            }
            //进食时目标改位置或不再相邻，不扣料并重新靠近。
            self.stop_for(HerdAction::SeekFeed);
            self.idle_timer = 0.0;
        }
        if self.activity != HerdAction::SeekFeed {
            self.stop_for(HerdAction::SeekFeed);
            self.idle_timer = 0.0;
        }
        //走向饲料时若旧路径终点不再靠近当前饲料堆，清除路径重选。
        if self.path.back().is_some_and(|&end| !zone.feed_piles.iter().any(|f| f.near(end) && f.accessible(terrain))) {
            self.path.clear();
            self.idle_timer = 0.0;
        }
        if !self.path.is_empty() || self.idle_timer > 0.0 { return; }
        if let Some(food) = zone.feed_piles.iter().find(|f| f.near(cell) && f.accessible(terrain)) {
            let delta = food.cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5) - pos;
            self.yaw = delta.x.atan2(delta.z);
            self.stop_for(HerdAction::Eating);
            return;
        }
        //一次栏内寻路即可选择可达的饲料堆，不让牲畜为了绕路跑到牧场外面。
        let mut goals = Vec::new();
        for food in zone.feed_piles.iter().filter(|f| f.accessible(terrain)) {
            goals.extend(adjacent_or_self_cells(terrain, food.cell).into_iter().filter(|&p| zone.contains(p)));
        }
        if !goals.is_empty()
            && let Some(path) = pasture_path(terrain, cell, &goals, zone) {
            self.path = path.into();
        } else {
            self.idle_timer = 2.0;
        }
    }

    //轮到闲逛时只在本栏内选取一处通行点。
    fn wander(&mut self, p: &PastureZone, terrain: &crate::VoxelWorld, now: f32) {
        let hash = self.id.wrapping_mul(1103515245) ^ (now * 10.0) as u32;
        let x = p.min_xz[0] + (hash % (p.max_xz[0] - p.min_xz[0] + 1) as u32) as i32;
        let z = p.min_xz[1] + ((hash >> 5) % (p.max_xz[1] - p.min_xz[1] + 1) as u32) as i32;
        let start = Vec3::from_array(self.pos).floor().as_ivec3();
        let goal = IVec3::new(x, p.center.y, z);
        if goal != start && terrain.is_walkable(x, goal.y, z)
            && let Some(route) = pasture_path(terrain, start, &[goal], p) {
            self.path = route.into();
        }
    }
}

impl GameWorld {
    //先更新热量和照料时长，再按当前活动执行跟随、进食、交谈或闲逛。
    pub(super) fn step_livestock(&mut self, i: usize, pi: usize, dt: f32, hours: f32,
                                check_stray: bool, def: &PastureAnimalDef) {
        let a = &mut self.livestock[i];
        let Some(stats) = &def.stages.stage(a.growth_left).animal else { return };
        a.anim_time += dt;
        a.burn_timer -= hours;
        a.step_care(&self.resources, hours, stats.health);
        if a.burn_timer <= 0.0 {
            let growing = a.kind == LivestockKind::Sheep && a.renewal_left > 0.0 && a.calories > stats.malnourished;
            a.burn(stats, &self.resources, self.world_seed);
            //营养不良会丢失未长齐的羊毛进度，恢复前不计入可能过期的关怀加成。
            if growing && a.calories <= stats.malnourished {
                let data = self.resources.vanilla.clone().expect_text("sim.animal_work.regeneration_sheep_requires_definition_species");
                let hours = self.animal_renewal_hours(&data.animal_products.wool);
                self.livestock[i].renewal_left = hours;
            }
        }
        self.livestock[i].moving = false;
        if self.livestock[i].activity == HerdAction::Relocating {
            self.step_relocation(i, pi, dt);
            return;
        }
        if self.pasture_conversation(i, pi, stats, dt, hours) { return; }
        let a = &mut self.livestock[i];
        if a.hp == 0 { return; }
        if let HerdAction::AwaitingChange(who) = a.activity {
            if self.citizens.by_id(who).is_some_and(|c| c.job == crate::JobId::Shepherd
                && matches!(c.task, crate::CitizenTask::CollectTool(_) | crate::CitizenTask::Promoting { .. }))
            {
                return;
            }
            //委任撤回或领料中断时恢复原栏登记，栏外的个体交回寻回队列。
            let p = &self.pasture_zones[pi];
            a.leave_group(Some(p));
            self.request_job(p.owner, crate::JobId::Shepherd);
            return;
        }
        if a.following() {
            self.follow_shepherd(i, pi, dt);
            return;
        }
        //本步开始时已统一解除失效的牧羊人预约。
        if a.activity == HerdAction::Waiting { return; }
        if a.bed().is_some() && (a.slaughter_marked || a.calories <= stats.hungry || a.stray) {
            a.stop_for(HerdAction::Roam);
        }
        if a.sleeping() { return; }
        if !check_stray && !a.stray && a.activity == HerdAction::Roam && a.path.is_empty()
            && a.calories > stats.hungry && a.idle_timer > dt {
            a.idle_timer -= dt;
            return;
        }
        let zone = &mut self.pasture_zones[pi];
        let cell = Vec3::from_array(a.pos).floor().as_ivec3();
        if !zone.contains(cell) {
            if check_stray { a.stray = true; }
            return;
        }
        a.stray = false;
        a.idle_timer -= dt;
        //牧人可能在牲畜行走途中关门，原路线到达门口时重新寻路。
        if a.path.front().is_some_and(|p| self.terrain.pasture_barriers.contains(p)) {
            a.path.clear();
            a.idle_timer = 0.0;
        }
        if a.calories <= stats.hungry && !zone.feed_piles.is_empty() {
            let before = a.calories;
            a.graze(zone, &self.terrain, def, &self.resources, stats);
            if before != a.calories { self.rev_world_state = self.rev_world_state.wrapping_add(1); }
        } else if !a.going_to_bed() {
            if matches!(a.activity, HerdAction::SeekFeed | HerdAction::Eating) {
                a.stop_for(HerdAction::Roam);
            }
            if a.slaughter_marked { return; }
            if a.path.is_empty() && a.idle_timer <= 0.0 {
                a.idle_timer = 3.2 + (a.id % 4) as f32;
                let pos = Vec3::from_array(a.pos);
                if !self.terrain_visible(pos) {
                    sh_assets::profile::count("sim.animal_work.ranch_animals_rest", 1);
                    return;
                }
                self.livestock[i].wander(&self.pasture_zones[pi], &self.terrain, self.sim_time);
            }
        }
        let a = &mut self.livestock[i];
        if !a.path.is_empty() {
            let speed = a.movement_speed(&self.resources, 0.0);
            a.moving = step_along_voxel_path(&self.terrain, &mut a.pos, &mut a.yaw, &mut a.path, speed, dt);
        }
    }
}

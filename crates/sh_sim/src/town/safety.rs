use sh_assets::i18n::ExpectText as _;
use crate::{Citizen, CitizenTask, GameWorld, PropKind};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

//安全点首次接到居民时启动鼓舞，直到解除警报或撤下设施。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Point {
    id: u32,
    pos: Vec3,
    next: Option<u64>,
}

//按实际寻路终点登记居民，不随追敌或短暂离开防区改换旗帜。
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub(crate) struct Alert {
    points: Vec<Point>,
    residents: BTreeMap<u32, u32>,
    #[serde(skip)]
    revision: Option<u64>,
}

impl Alert {
    //集结寻路一次提交全部同城安全点周围的可站立格。
    pub(crate) fn centers(&self) -> impl Iterator<Item = Vec3> + '_ {
        self.points.iter().map(|point| point.pos)
    }

    //尚未集结时以最近的旗帜估算距离，已集结时沿用原防区。
    pub(crate) fn center(&self, c: &Citizen) -> Option<Vec3> {
        self.assigned(c.id).or_else(|| self.centers()
            .min_by(|a, b| a.distance_squared(c.pos).total_cmp(&b.distance_squared(c.pos))))
    }

    //只有已经分配安全点的平民会负责该处防务。
    pub(crate) fn assigned(&self, id: u32) -> Option<Vec3> {
        let post = *self.residents.get(&id)?;
        self.points.iter().find(|p| p.id == post).map(|p| p.pos)
    }
}

impl GameWorld {
    //转职后按新职业解除旧防区并重新判定警戒勇气。
    pub(crate) fn refresh_alert_role(&mut self, i: usize) {
        let c = &self.citizens[i];
        let town = &mut self.towns[c.owner as usize];
        if !town.town_alert { return; }
        town.safety.residents.remove(&c.id);
        let kind = crate::buffs::BuffKind::AlertReady;
        if self.job_work(c).is_combat || c.golem.is_some() {
            self.citizens[i].buffs.active.retain(|b| b.kind != kind);
        } else {
            let bonus = self.resources.vanilla.as_ref().expect_text("sim.town.vigilance_requires_rules_engagement").constants.battle.alert.civilian_bonus;
            self.citizens[i].buffs.apply_attribute(kind, f32::MAX, 0, bonus);
        }
    }

    //按同一集结半径决定待机姿势和是否需要重新赶路。
    pub(crate) fn at_safety_point(&self, c: &Citizen) -> bool {
        let stop = self.resources.vanilla.as_ref().expect_text("sim.town.build_up_requires_code_alert").constants.battle.alert.stop_max as f32;
        self.town(c.owner).safety.assigned(c.id).is_some_and(|p| p.distance_squared(c.pos) <= stop * stop)
    }

    //先按实际终点绑定安全点，再从路径末尾按步行距离回退，避免在墙外提前停步。
    pub(crate) fn finish_safety_route(&mut self, i: usize, path: &mut Vec<glam::IVec3>) {
        let rules = self.resources.vanilla.as_ref().expect_text("sim.town.build_up_requires_code_alert").constants.battle.alert;
        let stop = (rules.stop_min + self.next_rand_u32() % (rules.stop_max - rules.stop_min + 1)) as f32;
        let c = &self.citizens[i];
        let middle = |cell: glam::IVec3| cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
        let destination = path.last().copied().map_or(c.pos, middle);
        let alert = &mut self.towns[c.owner as usize].safety;
        let Some(point) = alert.points.iter_mut().min_by(|a, b|
            a.pos.distance_squared(destination).total_cmp(&b.pos.distance_squared(destination))) else { return };
        alert.residents.insert(c.id, point.id);
        if point.next.is_none() {
            let period = (rules.period_hours * crate::calendar::TICKS_PER_HOUR as f32).round() as u64;
            point.next = Some(self.tick_count + if rules.immediate { 0 } else { period });
        }
        let mut distance = destination.distance(point.pos);
        let mut previous = destination;
        while !path.is_empty() {
            let before = if path.len() == 1 { c.pos } else { middle(path[path.len() - 2]) };
            distance += previous.distance(before);
            if distance > stop { break; }
            path.pop();
            previous = before;
        }
    }

    //摆放、移动或撤除安全点后更新可用位置，没动过的旗帜保留原计时。
    fn refresh_safety_points(&mut self, owner: u8) {
        let alert = &mut self.towns[owner as usize].safety;
        if alert.revision == Some(self.rev_world_state) { return; }
        alert.revision = Some(self.rev_world_state);
        let camp = self.props.iter().filter(|p| p.owner == owner && p.kind == PropKind::CampStandard)
            .map(|p| (p.id, p.pos));
        let fixtures = self.furniture.iter().filter(|f| f.owner == owner && f.safety_point && f.built && !f.should_restock)
            .map(|f| (f.id, f.pos));
        let mut count = 0;
        for (id, pos) in camp.chain(fixtures) {
            if let Some(index) = alert.points[count..].iter().position(|p| p.id == id && p.pos == pos) {
                alert.points.swap(count, count + index);
            } else {
                alert.points.push(Point { id, pos, next: None });
                let last = alert.points.len() - 1;
                alert.points.swap(count, last);
            }
            count += 1;
        }
        if count == alert.points.len() { return; }
        let removed = alert.points.split_off(count);
        for c in self.citizens.iter_mut().filter(|c| c.owner == owner) {
            if alert.residents.get(&c.id).is_some_and(|&id| removed.iter().any(|p| p.id == id)) {
                alert.residents.remove(&c.id);
                if matches!(c.task, CitizenTask::MoveTo) {
                    c.path.clear();
                    c.task = CitizenTask::Idle;
                    c.idle_timer = 0.0;
                }
            }
        }
    }

    //只在脉冲到期时检查敌人和防区内的居民。停战者不触发鼓舞。
    pub(crate) fn step_alert_banners(&mut self) {
        for index in 0..self.towns.len() {
            if !self.towns[index].town_alert { continue; }
            let owner = self.towns[index].owner;
            self.refresh_safety_points(owner);
            let constants = &self.resources.vanilla.as_ref().expect_text("sim.town.vigilance_requires_perimeter_rules").constants;
            let radius = constants.healing.safety_radius;
            let rules = constants.battle.alert;
            for slot in 0..self.towns[index].safety.points.len() {
                let point = &mut self.towns[index].safety.points[slot];
                let Some(next) = point.next.filter(|&t| self.tick_count >= t) else { continue };
                point.next = Some(next + (rules.period_hours * crate::calendar::TICKS_PER_HOUR as f32).round() as u64);
                let center = point.pos;
                let inside = |pos| Self::outside_defense_sq(center, radius, pos) == 0.0;
                if rules.enemies_required && !self.hostiles.iter().any(|m|
                    m.hp > 0.0 && inside(Vec3::from_array(m.pos)) && !self.hostile_at_truce(m)) { continue; }
                for c in &mut self.citizens {
                    if c.owner == owner && c.golem.is_none() && !c.is_incapacitated() && inside(c.pos) {
                        c.buffs.rally(rules);
                    }
                }
            }
        }
    }
}

use sh_assets::i18n::{self as lang, ExpectText as _};
use glam::{Quat, Vec3};
use sh_assets::vanilla::jobs::FlightSpec;
use crate::combat::{CombatProjectile, CombatTarget};
use crate::combat::defense::{Defender, FlightDefense, Response};
use crate::{CombatEffect, GameWorld, SimEvent};
use crate::voxel_world::VoxelWorld;

//只保留前后两个采样点之间离场的单位，渲染之外不再参与任何世界查询。
#[derive(Default)]
pub struct FlightRemovals {
    pub hostiles: Vec<(crate::HostileUnit, f32)>,
    pub wildlife: Vec<(crate::WildCritter, f32)>,
}

impl FlightRemovals {
    //下一步的显示时间已经过上次所有接触点。
    pub(crate) fn clear(&mut self) {
        self.hostiles.clear();
        self.wildlife.clear();
    }
}

impl GameWorld {
    //训练不进入战斗时钟。按实际弓的出手帧播放练习箭，靶子的损耗只在训练结束时结算。
    pub(crate) fn practice_shot(&mut self, i: usize, target: Vec3, dt: f32) {
        let c = &self.citizens[i];
        let weapon = self.ranged_weapon(c);
        let rules = &self.resources.vanilla.as_ref().unwrap().constants.archery;
        let (end, release) = weapon.map_or((rules.normal.clip.end, &rules.normal.release), |w| (w.clip.end, &w.release));
        let elapsed = c.anim_time + dt;
        if release.iter().any(|&at| c.anim_time <= at && at < elapsed) {
            let spec = self.attack_reach(c).launch.unwrap();
            let from = origin(spec, c.pos, c.yaw);
            let pos = target + Vec3::Y * spec.height;
            let id = launch(&mut self.next_entity_id, &mut self.events, from, self.sim_time);
            self.events.push(SimEvent::FlightEnd { id, kind: spec.kind, contact: true, stuck: None,
                launched_at: self.sim_time, from, from_at: self.sim_time, pos,
                at: self.sim_time + from.distance(pos) / spec.speed });
        }
        self.citizens[i].anim_time = elapsed.rem_euclid(end);
    }

    //客机替换快照时接住旧实体。只需在事件中传递编号和落点。
    pub fn replace_remote_creatures(
        &mut self, hostiles: ironvoxel::ecs::Dense<crate::HostileUnit>, wildlife: Vec<crate::WildCritter>, events: &[SimEvent],
    ) {
        let old_hostiles = std::mem::replace(&mut self.hostiles, hostiles);
        let old_animals = std::mem::replace(&mut self.wild_critters, wildlife);
        self.flight_removals.clear();
        let mut ends = crate::nav::FastIdMap::default();
        for &event in events {
            if let SimEvent::FlightImpact { at, effect: CombatEffect::Defeat { pos, actor: Some(id) } } = event
                && at > self.sim_time
            {
                ends.insert(id, (at, pos.to_array()));
            }
        }
        if ends.is_empty() { return; }
        for mut unit in old_hostiles {
            if let Some((at, pos)) = ends.remove(&unit.id) {
                unit.pos = pos;
                self.flight_removals.hostiles.push((unit, at));
            }
        }
        if ends.is_empty() { return; }
        for mut animal in old_animals {
            if let Some((at, pos)) = ends.remove(&animal.id) {
                animal.pos = pos;
                self.flight_removals.wildlife.push((animal, at));
            }
        }
    }
}

//命中与消失分开处理，目标失效时不会在空中播放受击效果。
pub(super) enum Arrival {
    Moving,
    Terrain(Vec3, glam::IVec3),
    Target(Vec3),
    Expired(Vec3),
}

//从上一步的动作剩余时间算出真正的出手时刻。步末的浮点尾差归到本步，下一步不再触发。
pub(super) fn release_time(previous: f32, mark: f32, now: f32, dt: f32) -> Option<f32> {
    let delay = previous - mark;
    if delay <= 1e-5 || delay > dt + 1e-5 { return None; }
    let elapsed = dt - delay;
    Some(if elapsed <= 1e-5 { now } else { now - elapsed })
}

//发射时就分配编号，让同一步内出手和命中的轨迹也能独立配对。
pub(super) fn launch(next_id: &mut u32, events: &mut Vec<SimEvent>, pos: Vec3, at: f32) -> u32 {
    let id = *next_id;
    *next_id += 1;
    events.push(SimEvent::FlightStart { id, pos, at });
    id
}

//动作沿局部负 Z 朝前，模拟的零朝向为正 Z。
pub(super) fn origin(spec: FlightSpec, feet: Vec3, yaw: f32) -> Vec3 {
    let [x, y, z] = spec.start;
    feet + Quat::from_rotation_y(yaw) * Vec3::new(-x, y, -z)
}

//初始朝向和防御预告都取出手时刻到受击点的三维向量。
pub(super) fn aim(spec: FlightSpec, start: Vec3, feet: Vec3) -> ([f32; 3], FlightDefense) {
    let delta = feet + Vec3::Y * spec.height - start;
    let remaining = delta.length() / spec.speed;
    let velocity = if remaining > 0.0 { delta / remaining } else { Vec3::ZERO };
    (velocity.to_array(), FlightDefense { remaining, response: Response::Incoming })
}

//求解发射速度和接触预告，提前量只在发射时估算两次。
pub(super) fn aim_at(spec: FlightSpec, start: Vec3, feet: Vec3, velocity: Vec3) -> ([f32; 3], FlightDefense) {
    use sh_assets::modifiers::Trajectory;
    let solve = |p| match spec.rules.mode {
        Trajectory::Tracking | Trajectory::Direct => aim(spec, start, p),
        Trajectory::Low => lob(spec, start, p + Vec3::Y * spec.height, spec.rules.gravity),
        Trajectory::High => lob_high_arc(start, p + Vec3::Y * spec.height, spec.rules.angle_deg, spec.rules.gravity),
    };
    let mut out = solve(feet);
    if spec.rules.lead && velocity != Vec3::ZERO {
        for _ in 0..2 { out = solve(feet + velocity * out.1.remaining); }
    }
    out
}

//朝目标身体点抛射：取低弧解；超出射程时按 45° 极限角尽力抛出，落点自然打空。
//target 已包含受击高度偏移（脚底 + spec.height）。
pub(super) fn lob(spec: FlightSpec, start: Vec3, target: Vec3, gravity: f32) -> ([f32; 3], FlightDefense) {
    let delta = target - start;
    let flat = Vec3::new(delta.x, 0.0, delta.z);
    let d = flat.length();
    let v = spec.speed;
    if v <= 0.0 {
        return ([0.0; 3], FlightDefense { remaining: 0.0, response: Response::Incoming });
    }
    let g = gravity.max(0.001);
    if d <= 1e-3 {
        let len = delta.length();
        let velocity = if len > 1e-4 { delta / len * v } else { Vec3::Y * v };
        return (velocity.to_array(), FlightDefense { remaining: len / v, response: Response::Incoming });
    }
    let v2 = v * v;
    let disc = v2 * v2 - g * (g * d * d + 2.0 * delta.y * v2);
    let (sin, cos) = if disc >= 0.0 {
        let tan = (v2 - disc.sqrt()) / (g * d);
        let cos = 1.0 / (1.0 + tan * tan).sqrt();
        (tan * cos, cos)
    } else {
        let c = std::f32::consts::FRAC_1_SQRT_2;
        (c, c)
    };
    let dir = flat / d;
    let velocity = dir * (v * cos) + Vec3::Y * (v * sin);
    let remaining = d / (v * cos).max(1e-4);
    (velocity.to_array(), FlightDefense { remaining, response: Response::Incoming })
}

//投石式高抛弹道：固定仰角，按落点反解初速，箭矢先冲上高空再砸到目标点。
//目标比起点高过这个仰角能到达的坡度时自动抬高仰角，始终保证有实数初速。
pub(super) fn lob_high_arc(start: Vec3, target: Vec3, angle_deg: f32, gravity: f32) -> ([f32; 3], FlightDefense) {
    let delta = target - start;
    let flat = Vec3::new(delta.x, 0.0, delta.z);
    let d = flat.length();
    let g = gravity.max(0.001);
    if d <= 1e-3 {
        let rise = delta.y.max(0.0);
        let vy = (2.0 * g * rise + 1.0).sqrt();
        return ([0.0, vy, 0.0], FlightDefense { remaining: 2.0 * vy / g, response: Response::Incoming });
    }
    //默认取数据里的仰角；目标高于这个坡度时抬到刚够得着（多留 0.2 的余量），最高 83 度。
    let tan = angle_deg.to_radians().tan().max(delta.y / d + 0.2).min(8.0);
    let reach = d * tan - delta.y;
    if reach <= 0.05 {
        //坡度超过上限（几乎在头顶正上方的高处），竖直上抛兜底。
        let vy = (2.0 * g * delta.y.max(0.0)).sqrt().max(1.0);
        return ([0.0, vy, 0.0], FlightDefense { remaining: 2.0 * vy / g, response: Response::Incoming });
    }
    let cos = (1.0 + tan * tan).sqrt().recip();
    let v = (g * d * d / (2.0 * cos * cos * reach)).sqrt();
    let dir = flat / d;
    let velocity = dir * (v * cos) + Vec3::Y * (v * tan * cos);
    let remaining = d / (v * cos).max(1e-4);
    (velocity.to_array(), FlightDefense { remaining, response: Response::Incoming })
}

impl GameWorld {
    //沿用出手时的预计时间。来袭者已经离场或由机关发射时，转向飞行物所在的位置。
    pub(super) fn advance_flight_defense(&mut self, shot: &mut CombatProjectile, dt: f32, clock_offset: f32) {
        let guard = &mut shot.defense;
        if matches!(guard.response, Response::None | Response::Deflected(_)) { return; }
        let (actor, source) = match shot.target {
            CombatTarget::Citizen(id) => {
                //目标可能在本步命中结算中被移出（例如被别的伤害打死），此时不再有防御反应。
                let Some(i) = self.citizens.index_of(id) else {
                    guard.response = Response::None;
                    return;
                };
                if self.citizens[i].is_incapacitated() { return; }
                let from = self.hostiles.index_of(shot.shooter_id).map(|j| Vec3::from_array(self.hostiles[j].pos));
                (Defender::Resident(i), from)
            }
            CombatTarget::Monster(id) => {
                //抛物线箭矢击杀目标后怪物已从场上移除，飞行中的其它箭矢到这一步只清掉防御预告。
                let Some(j) = self.hostiles.index_of(id) else {
                    guard.response = Response::None;
                    return;
                };
                if self.hostiles[j].hp <= 0.0 { return; }
                let from = self.citizens.by_id(shot.shooter_id).map(|c| c.pos);
                (Defender::Enemy(j), from)
            }
            _ => {
                guard.response = Response::None;
                return;
            }
        };
        guard.remaining -= dt;
        let from = source.unwrap_or_else(|| Vec3::from_array(shot.pos));
        self.advance_response(actor, from, guard.remaining, dt, clock_offset, &mut guard.response);
    }

    //防御成功的反馈跟随接触时刻，后续普通命中与附带状态都跳过。
    pub(super) fn deflect_flight(&mut self, actor: Defender, response: Response, pos: Vec3, at: f32) -> bool {
        let first = self.events.len();
        if !self.defended(actor, response, pos) { return false; }
        time_contacts(&mut self.events[first..], at);
        true
    }

    //出手和飞行途中都按稳定编号查询。已经拆除的构件和停战营地不再接受命中。
    pub(super) fn combat_target_position(&self, target: CombatTarget, truce: &[u32], from: Vec3) -> Option<Vec3> {
        match target {
            CombatTarget::Wildlife { id, .. } => self.hunt_position(id),
            CombatTarget::Pet(id) => self.wild_critters.iter()
                .find(|w| w.id == id && w.pet_combat.is_some_and(|p| p.hp > 0.0))
                .map(|w| Vec3::from_array(w.pos)),
            CombatTarget::Siege(target) => self.siege_position(target),
            CombatTarget::Citizen(id) => self.citizens.by_id(id)
                .filter(|c| !c.is_incapacitated()).map(|c| c.pos),
            CombatTarget::Monster(id) => self.hostiles.index_of(id).map(|i| &self.hostiles[i])
                .filter(|m| m.hp > 0.0 && !m.goblin_neutral(&self.towns)
                    && !m.camp_id.is_some_and(|id| truce.contains(&id)))
                .map(|m| Vec3::from_array(m.pos)),
            CombatTarget::Camp { id, part } => {
                let camp = self.camp_scenery().find(|camp| camp.id == id && !camp.peaceful_truce)?;
                camp.props.get(part).filter(|p| p.hp > 0.0).map(|_| self.camp_contact(camp, part, from))
            }
            CombatTarget::Root(id) => {
                self.campaigns.titan.roots.iter().find(|r| r.id == id && r.hp > 0.0)?;
                self.harvest_node(id).map(|node| node.pos)
            }
        }
    }

    //近战和飞行物共享拆除结算。同一步多次命中只触发一次掉落、放狼或清根。
    pub(super) fn hit_structure(&mut self, attacker: u32, target: CombatTarget, damage: f32, feet: Vec3, contact: Vec3, pierce: f32) {
        let (hp, camp_part) = match target {
            CombatTarget::Siege(target) => {
                self.hit_siege_target(target, damage, feet, contact, pierce);
                return;
            }
            CombatTarget::Camp { id, part } => {
                let Some((i, camp)) = self.enemy_camps.iter_mut().chain(&mut self.campaigns.crypt_ruins)
                    .enumerate().find(|(_, c)| c.id == id && !c.peaceful_truce) else { return };
                let Some(prop) = camp.props.get_mut(part) else { return };
                (&mut prop.hp, Some((i, part)))
            }
            CombatTarget::Root(id) => {
                let Some(root) = self.campaigns.titan.roots.iter_mut().find(|r| r.id == id) else { return };
                (&mut root.hp, None)
            }
            CombatTarget::Monster(_) | CombatTarget::Citizen(_) | CombatTarget::Wildlife { .. } | CombatTarget::Pet(_) => unreachable!("{}", lang::tr("sim.world_gameplay.target_demolition_must_camp_component")),
        };
        if *hp <= 0.0 { return; }
        *hp = (*hp - damage).max(0.0);
        self.events.push(SimEvent::Combat(CombatEffect::SurfaceImpact { pos: contact }));
        if *hp > 0.0 { return; }
        if let Some((i, part)) = camp_part {
            let active = self.enemy_camps.len();
            let camp = if i < active { &self.enemy_camps[i] } else { &self.campaigns.crypt_ruins[i - active] };
            if camp.has_layout() {
                let data = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.camp_needs_battle_data");
                camp.set_camp_piece(&mut self.terrain, data, part, false);
            }
            let kind = camp.kind;
            let owner = camp.owner;
            let origin = camp.prop_world_pos(&self.terrain, part);
            if i >= active && camp.alive_props() == 0 {
                self.campaigns.crypt_ruins.remove(i - active);
            }
            match kind {
                crate::CampKind::Ruin(color) => {
                    let data = self.resources.vanilla.clone().expect_text("sim.world_gameplay.monuments_need_defined_scenery");
                    let ruin = data.landmarks.entities[&color].ruin.as_ref().expect_text("sim.world_gameplay.monuments_need_matched_mark");
                    if let Some(loot) = &ruin.loot {
                        let owner = self.citizens.by_id(attacker).map(|c| c.owner)
                            .or_else(|| self.furniture.iter().find(|f| f.id == attacker).map(|f| f.owner));
                        if let Some(owner) = owner { self.drop_campaign_loot(owner, loot, origin); }
                    }
                }
                crate::CampKind::UndeadCrypt => self.crypt_loot(owner, part, origin),
                crate::CampKind::GoblinWolfOutpost => self.break_scout_piece(i, part),
                _ => {}
            }
        } else if let CombatTarget::Root(id) = target {
            self.finish_harvest_removals(&[id].into_iter().collect());
        }
        self.events.push(SimEvent::Combat(CombatEffect::Defeat { pos: feet + Vec3::Y * 0.8, actor: None }));
    }
}

//一次格挡或拆除可能产生多条反馈，沿用同一接触时刻，不影响其他模拟事件。
pub(super) fn time_contacts(events: &mut [SimEvent], at: f32) {
    for event in events {
        if let SimEvent::Combat(effect) = *event {
            *event = SimEvent::FlightImpact { at, effect };
        }
    }
}

impl CombatProjectile {
    //机关与技能弹矢记录开火方城镇；普通弓矢和敌军弹矢没有归属。
    pub fn owner(&self) -> Option<u8> {
        match self.attack {
            crate::combat::ProjectileAttack::Gizmo { owner, .. } => Some(owner),
            crate::combat::ProjectileAttack::Skill { owner, .. } => Some(owner),
            _ => None,
        }
    }

    //接触时刻和末段飞行用时，防御预告与画面使用同一段距离。
    pub(super) fn arrival_time(&self, pos: Vec3, now: f32, dt: f32) -> (f32, f32) {
        let from = Vec3::from_array(self.pos);
        let speed = Vec3::from_array(self.vel).length();
        let travel = if speed > 0.0 { (from.distance(pos) / speed).min(dt) } else { 0.0 };
        (now - (dt - travel), travel)
    }

    //返回接触时刻和末段飞行用时，防御预告与画面使用同一段距离。
    pub(super) fn finish(&self, events: &mut Vec<SimEvent>, pos: Vec3, now: f32, dt: f32, contact: bool) -> (f32, f32) {
        let from = Vec3::from_array(self.pos);
        let (at, travel) = self.arrival_time(pos, now, dt);
        events.push(SimEvent::FlightEnd {
            id: self.id, kind: self.kind, contact, stuck: None, launched_at: self.launched_at, from, from_at: now - dt, pos, at,
        });
        (at, travel)
    }

    //穿透弹矢抛出后扎进地形：结束事件带插地标记，客户端据落点和末段方向保留箭模型。
    pub(super) fn plant(&self, events: &mut Vec<SimEvent>, pos: Vec3, now: f32, dt: f32) -> (f32, f32) {
        let from = Vec3::from_array(self.pos);
        let (at, travel) = self.arrival_time(pos, now, dt);
        events.push(SimEvent::FlightEnd {
            id: self.id, kind: self.kind, contact: true, stuck: Some([self.rules.stick_seconds, self.rules.embed]), launched_at: self.launched_at, from, from_at: now - dt, pos, at,
        });
        (at, travel)
    }

    //每次模拟更新跟随当前目标，最后一小段只检查到受击点为止。
    pub(super) fn advance_to(&mut self, feet: Vec3, dt: f32, terrain: &VoxelWorld) -> Arrival {
        let pos = Vec3::from_array(self.pos);
        let target = feet + Vec3::Y * self.target_height;
        let delta = target - pos;
        let distance = delta.length();
        let Some(direction) = delta.try_normalize() else { return Arrival::Target(target) };
        let speed = Vec3::from_array(self.vel).length();
        let travel = (speed * dt).min(distance);
        if let Some(hit) = terrain.raycast_solid(pos, direction, travel) {
            return Arrival::Terrain(pos + direction * hit.distance, hit.cell);
        }
        if travel >= distance { return Arrival::Target(target); }
        if speed == 0.0 { return Arrival::Expired(pos); }
        self.pos = (pos + direction * travel).to_array();
        self.vel = (direction * speed).to_array();
        Arrival::Moving
    }
}

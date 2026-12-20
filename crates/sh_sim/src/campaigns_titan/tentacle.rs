use sh_assets::i18n::{self as lang, ExpectText as _};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::tentacles::{Motion, TentacleRules};

use super::{HOUR, TitanCrisis};
use crate::{GameWorld, MonsterKind};

//目标编号保持到退场结束，放开居民或摧毁建筑后也能辨别触手种类。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(super) enum Target {
    Building(u32),
    Citizen(u32),
    LostBuilding,
}

//倒计时、动作和受伤间隔都从生成时刻起算，读档时沿用原进度。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tentacle {
    pub unit: u32,
    pub pos: Vec3,
    pub yaw: f32,
    pub target_name: String,
    pub(super) target: Target,
    pub(super) started: f32,
    pub(super) next_tick: f32,
    pub(super) resolved: bool,
    pub(super) closing: bool,
    pub dying_at: Option<f32>,
}

impl TitanCrisis {
    //缠绕在钻出地面时即生效，不能等到抓举帧才停止派工。
    pub fn snared(&self, id: u32) -> bool {
        self.tentacles.iter().any(|t| t.captive() == Some(id))
    }
}

impl Tentacle {
    //退场时敌军列表已不含这只触手。
    pub fn kind(&self) -> MonsterKind {
        match self.target {
            Target::Building(_) | Target::LostBuilding => MonsterKind::BuildingTentacle,
            Target::Citizen(_) => MonsterKind::SnaringTentacle,
        }
    }

    //被击杀后立即释放，不等死亡动画结束。
    pub fn captive(&self) -> Option<u32> {
        match self.target {
            Target::Citizen(id) if !self.resolved && self.dying_at.is_none() => Some(id),
            _ => None,
        }
    }

    //只有抓取命中后的居民才跟随触手挂点。
    pub fn held(&self, now: f32, rules: &TentacleRules) -> Option<(u32, f32)> {
        let id = self.captive()?;
        let elapsed = now - self.started - rules.spawn.seconds() - rules.grab_at;
        (elapsed >= 0.0).then_some((id, elapsed))
    }

    //砸击的倒计时包含出地时间。触发后仍需播完收势，再转入缓慢呼吸。
    pub fn motion<'a>(&self, now: f32, rules: &'a TentacleRules) -> (&'a Motion, f32, bool) {
        if let Some(at) = self.dying_at {
            return (&rules.death, (now - at).max(0.0), false);
        }
        let age = (now - self.started).max(0.0);
        let after_spawn = age - rules.spawn.seconds();
        if after_spawn < 0.0 { return (&rules.spawn, age, false); }
        match self.target {
            Target::LostBuilding => (&rules.idle, after_spawn, true),
            Target::Citizen(_) if self.resolved => (&rules.idle, after_spawn, true),
            Target::Citizen(_) if after_spawn < rules.close.seconds() => (&rules.close, after_spawn, false),
            Target::Citizen(_) => (&rules.holding, after_spawn - rules.close.seconds(), true),
            Target::Building(_) => {
                let swing = age - rules.delay_hours * HOUR;
                if swing < 0.0 && !self.resolved {
                    (&rules.charging, after_spawn, true)
                } else if swing >= 0.0 && swing < rules.smash.seconds() {
                    (&rules.smash, swing, false)
                } else {
                    (&rules.idle, (swing - rules.smash.seconds()).max(0.0), true)
                }
            }
        }
    }

    //给玩家区分蓄力、可打断的砸击和事后的清理阶段。
    pub fn objective(&self, world: &GameWorld) -> String {
        if self.resolved || self.dying_at.is_some() { return lang::tr("sim.campaigns_titan.clear_remaining_tentacles").into(); }
        let name = &self.target_name;
        let rules = &world.resources.vanilla.as_ref().expect_text("sim.campaigns_titan.touching_requires_battle_data").tentacles;
        match self.target {
            Target::LostBuilding => lang::tr("sim.campaigns_titan.clear_remaining_tentacles").into(),
            Target::Building(_) => {
                let left = self.started + rules.delay_hours * HOUR - world.sim_time;
                if left > 0.0 {
                    lang::trf("sim.campaigns_titan.security_remaining_minutes", &[format_args!("{name}"), format_args!("{:.0}", (left * 60.0 / HOUR).ceil())])
                } else {
                    lang::trf("sim.campaigns_titan.s_hitting_kill_him_now", &[format_args!("{name}")])
                }
            }
            Target::Citizen(id) => {
                let hp = world.citizens.iter().find(|c| c.id == id).map_or(0.0, |c| c.hp.ceil());
                lang::trf("sim.campaigns_titan.rescue_life", &[format_args!("{name}"), format_args!("{hp:.0}")])
            }
        }
    }
}

impl GameWorld {
    //触手并不移动居民的寻路坐标。恢复时优先使用脚下地面，脚下已经施工时检查邻格。
    pub(super) fn release_captive(&mut self, id: u32) {
        let Some(i) = self.citizens.iter().position(|c| c.id == id) else { return };
        let cell = self.citizens[i].cell_pos();
        if !self.terrain.is_walkable(cell.x, cell.y, cell.z) {
            let dirs = [glam::IVec3::X, glam::IVec3::Z, glam::IVec3::NEG_X, glam::IVec3::NEG_Z];
            if let Some(p) = dirs.into_iter().map(|d| cell + d).find(|p| {
                self.terrain.is_walkable(p.x, p.y, p.z) && self.terrain.is_solid_support(p.x, p.y - 1, p.z)
            }) {
                self.citizens[i].pos = p.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
            }
        }
        let citizen = &mut self.citizens[i];
        if !citizen.is_incapacitated() {
            citizen.set_anim(crate::AnimState::Idle, true);
            citizen.bubble = None;
        }
    }

    //先解救再退场。已摧毁的建筑和已倒地的居民不能产生虚假的营救成功提示。
    fn begin_tentacle_death(&mut self, i: usize) {
        let t = &mut self.campaigns.titan.tentacles[i];
        t.dying_at = Some(self.sim_time);
        let pos = t.pos;
        let mut release = None;
        let title = match t.target {
            Target::Citizen(id) if !t.resolved => {
                release = Some(id);
                lang::message("sim.campaigns_titan.saved_2", &[format_args!("{}", t.target_name)])
            }
            Target::Building(_) if !t.resolved => lang::message("sim.campaigns_titan.saved", &[format_args!("{}", t.target_name)]),
            _ => "i18n(sim.campaigns_titan.residual_tentacles_cleared)".into(),
        };
        if let Some(id) = release { self.release_captive(id); }
        self.events.push(crate::SimEvent::TentacleDeath { pos, vanished: false });
        self.titan_alert(self.campaigns.titan.owner, title, "i18n(sim.campaigns_titan.when_tentacles_fall_weakens_titan)".into(), pos);
    }

    //战斗清理后再判定目标。死亡动作结束时只向泰坦结算一次反伤。
    pub(crate) fn step_tentacles(&mut self) {
        let data = self.resources.vanilla.clone().expect_text("sim.campaigns_titan.touching_requires_battle_data");
        let rules = &data.tentacles;
        let now = self.sim_time;
        for i in (0..self.campaigns.titan.tentacles.len()).rev() {
            let t = &self.campaigns.titan.tentacles[i];
            if let Some(at) = t.dying_at {
                if now >= at + rules.death.seconds() {
                    let t = self.campaigns.titan.tentacles.swap_remove(i);
                    self.events.push(crate::SimEvent::TentacleDeath { pos: t.pos, vanished: true });
                    self.damage_titan(rules.retaliation);
                }
                continue;
            }
            let actor_dead = !self.hostiles.iter().any(|m| m.id == t.unit && m.hp > 0.0);
            let ci = t.captive().and_then(|id| self.citizens.iter().position(|c| c.id == id && !c.is_incapacitated()));
            let t = &mut self.campaigns.titan.tentacles[i];
            if !t.resolved {
                match t.target {
                    Target::Building(id) if !self.buildings.iter().any(|b| b.id == id && b.phase == crate::ConstructionPhase::Completed) => {
                        t.target = Target::LostBuilding;
                        t.resolved = true;
                    }
                    Target::Citizen(_) if ci.is_none() => t.resolved = true,
                    _ => {}
                }
            }
            if actor_dead {
                self.begin_tentacle_death(i);
                continue;
            }
            if t.resolved || self.campaigns.titan.death_at.is_some() { continue; }
            match t.target {
                Target::Citizen(_) => {
                    let Some(ci) = ci else { continue };
                    if !t.closing && now >= t.started + rules.spawn.seconds() {
                        self.events.push(crate::SimEvent::TentacleClose { pos: t.pos });
                        t.closing = true;
                    }
                    if t.held(now, rules).is_some() && self.citizens[ci].anim_state != crate::AnimState::CarriedPanic {
                        self.citizens[ci].set_anim(crate::AnimState::CarriedPanic, true);
                    }
                    if now < t.next_tick { continue; }
                    t.next_tick += rules.tick_hours * HOUR;
                    self.lose_citizen_health(ci, rules.damage);
                    if self.citizens[ci].hp == 0.0 {
                        self.campaigns.titan.tentacles[i].resolved = true;
                        crate::survival_tasks::collapse(self, ci);
                    }
                }
                Target::Building(id) => {
                    if now < t.started + rules.delay_hours * HOUR + rules.impact_at { continue; }
                    t.resolved = true;
                    let pos = t.pos;
                    let title = lang::message("sim.campaigns_titan.destroyed_hands_city", &[format_args!("{}", t.target_name)]);
                    let message = match self.rebuild_destroyed_site(id) {
                        Ok(()) => "i18n(sim.campaigns_titan.clearing_remaining_tentacles_will_still)".into(),
                        Err(reason) => lang::message("sim.campaigns_titan.rebuild_blocked", &[format_args!("{reason}")]),
                    };
                    self.titan_alert(self.campaigns.titan.owner, title, message, pos);
                }
                Target::LostBuilding => {}
            }
        }
    }
}

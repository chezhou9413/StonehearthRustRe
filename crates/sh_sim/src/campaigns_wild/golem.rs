use sh_assets::i18n::{self as lang, ExpectText as _};
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::raids::wild::{Kind, Wander};

use crate::{GameWorld, calendar::SIM_SECONDS_PER_HOUR};

//石魔阵亡后，子代只继承事件身份，另起离场倒计时。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Walk {
    path: Option<Route>,
    until: f32,
    departing: Vec<(u32, f32)>,
}

//八个基准点由出生点和两条随机边长确定。
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Route {
    origin: IVec3,
    size: [i32; 2],
    index: usize,
    goal: IVec3,
    next: f32,
}

impl Walk {
    //生成时马上开始第一次巡游。
    pub(super) fn new(world: &mut GameWorld, origin: IVec3, rules: &Wander) -> Self {
        let size = std::array::from_fn(|_| world.loot_count(rules.radius.map(|n| n as u32)) as i32);
        Self {
            path: Some(Route { origin, size, index: 0, goal: origin, next: world.sim_time }),
            until: world.sim_time + rules.lifetime * SIM_SECONDS_PER_HOUR,
            departing: Vec::new(),
        }
    }

    //目标格在下一次定时选点前保持不变。
    pub(super) fn goal(&self) -> Option<IVec3> {
        self.path.as_ref().map(|route| route.goal)
    }

    //每次向相邻的顺时针或逆时针基准点移动，在其周围寻找同一连通区的落点。
    pub(super) fn step(&mut self, world: &mut GameWorld, owner: u8, wave: u32, rules: &Wander) -> bool {
        if world.sim_time >= self.until {
            return world.depart_wave(owner, wave, &mut self.departing, rules.departure);
        }
        let Some(route) = &mut self.path else { return true };
        if world.sim_time < route.next { return true; }
        route.next = world.wild_due(rules.interval, false);
        route.index = (route.index + if world.loot_count([0, 1]) == 0 { 1 } else { 7 }) % 8;
        let [x, z] = route.size;
        let [dx, dz] = [[0, 0], [x / 2, 0], [x, 0], [x, z / 2],
            [x, z], [x / 2, z], [0, z], [0, z / 2]][route.index];
        let center = route.origin + IVec3::new(dx, 0, dz);
        world.topology.ensure_fresh(&mut world.terrain);
        let Some(monster) = world.hostiles.iter().find(|h| h.wave_id == wave) else { return false };
        let region = world.topology.region_of(Vec3::from_array(monster.pos).floor().as_ivec3());
        let [min, max] = rules.radius;
        for p in world.placement_cells(center, min, max) {
            let Some((pos, area)) = world.encounter_ground(p.x, p.z) else { continue };
            let cell = Vec3::from_array(pos).floor().as_ivec3();
            if area == region && !world.is_plot_blocked_by_obstacle(cell) {
                route.goal = cell;
                break;
            }
        }
        true
    }
}

impl GameWorld {
    //只响应游荡石魔的击杀事件，普通袭击和压力测试中的同类不会分裂。
    pub(crate) fn split_wild_golem(&mut self, owner: u8, wave: u32, pos: Vec3) {
        let Some(i) = self.towns[owner as usize].story.wild.sites.iter().position(|s| s.kind == Kind::Golem && s.wave == wave) else { return };
        let data = self.resources.vanilla.clone().expect_text("sim.campaigns_wild.swimming_stones_need_definition_battle");
        let rules = &data.raid_parties.wild.golem;
        self.topology.ensure_fresh(&mut self.terrain);
        let Some((children, _)) = self.form_encounter(owner, pos.floor().as_ivec3(), std::slice::from_ref(&rules.children), 1, &[]) else {
            log::warn!("{}", lang::trf("sim.campaigns_wild.place_where_stones_fell_s", &[format_args!("{pos:?}")]));
            return;
        };
        let site = &mut self.towns[owner as usize].story.wild.sites[i];
        site.wave = children;
        site.sighted = true;
        site.walk = Some(Walk {
            path: None, until: self.sim_time + rules.lifetime * SIM_SECONDS_PER_HOUR, departing: Vec::new(),
        });
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }
}

use sh_assets::i18n::{self as lang, ExpectText as _};
use std::collections::VecDeque;

use glam::{IVec2, IVec3, Vec3};
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::goblin_tribute::{Outpost, Piece};

use super::{CampKind, CampRaider, GameModeKind, GameWorld, GoblinWarStage, MonsterKind, SIM_SECONDS_PER_HOUR};
use super::scout_letters::{Letters, Story};
use crate::{EnemyCamp, SimEvent, campaigns::CampProp, pathfinder::find_path_hostile, world_gameplay::step_along_voxel_path};

const CAGE: usize = 0;
const TENT: usize = 1;

//狼笼只在未决时存在，破笼与唤醒都必须先取走同一条记录。
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Cage {
    camp: u32,
    position: [f32; 3],
    wake_at: f32,
    wolves: Vec<[f32; 3]>,
}

//获救的狼沿地面离开，既不参与战斗，也不会被居民当成新的袭击者。
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Refugee {
    pos: [f32; 3],
    yaw: f32,
    path: VecDeque<IVec3>,
}

//战役计时与地图上的狼笼分开，脚本单独建立的据点不影响主线波数。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Scouts {
    pub(super) next_at: Option<f32>,
    spawned: u8,
    cages: Vec<Cage>,
    fleeing: Vec<Refugee>,
    pub(super) letters: Letters,
}

impl Scouts {
    //狼笼开启和下一座哨站的派发均按剩余时长恢复。
    pub(super) fn resume(&mut self, elapsed: f32) {
        if let Some(at) = &mut self.next_at { *at += elapsed; }
        for cage in &mut self.cages { cage.wake_at += elapsed; }
        self.letters.resume(elapsed);
    }
}

//读包时确定部件顺序，场景、受击和落物使用相同坐标。
pub(crate) fn prop(spec: &Piece) -> CampProp {
    CampProp {
        qb_path: spec.model.clone(), offset: [spec.offset[0] as f32, 0.0, spec.offset[1] as f32],
        yaw: spec.yaw, scale: spec.scale, hp: spec.health, max_hp: spec.health,
    }
}

//按栏杆最外侧确定笼内范围，守军选位和地面检查都需要保留中间的空地。
pub(crate) fn footprint(piece: &Piece) -> (IVec2, IVec2) {
    let base = IVec2::from_array(piece.offset);
    piece.bounds.iter().fold((base, base + IVec2::ONE), |(lo, hi), &(a, b)| {
        (lo.min(base + IVec2::new(a.x, a.z)), hi.max(base + IVec2::new(b.x, b.z)))
    })
}

impl GameWorld {
    //开发指令清场时同步撤下休眠狼、逃离动作和哨站任务。
    pub(crate) fn clear_scout_cages(&mut self) {
        for town in &mut self.towns {
            town.story.tribute.scouts.cages.clear();
            town.story.tribute.scouts.fleeing.clear();
        }
        let ids: Vec<_> = self.enemy_camps.iter().filter(|c| c.kind == CampKind::GoblinWolfOutpost)
            .map(|c| c.id).collect();
        for id in ids { self.close_camp_quest(id); }
    }

    //任务定位与小队命令共用主墓室和未开启狼笼的构件编号。
    pub fn camp_objective(&self, camp: &EnemyCamp) -> Option<usize> {
        match camp.kind {
            CampKind::UndeadCrypt => Some(self.resources.vanilla.as_ref()?.crypt.core),
            CampKind::GoblinWolfOutpost if self.scout_cage(camp.id).is_some() => Some(CAGE),
            _ => None,
        }
    }

    //任务窗口、进攻指令与头顶倒计时共用实际狼笼的格心和剩余分钟。
    pub fn scout_cage(&self, id: u32) -> Option<([f32; 3], u32)> {
        let cage = self.towns.iter().flat_map(|town| &town.story.tribute.scouts.cages).find(|c| c.camp == id)?;
        let minutes = (cage.wake_at - self.sim_time).max(0.0) * 60.0 / SIM_SECONDS_PER_HOUR;
        Some((cage.position, minutes.ceil() as u32))
    }

    //普通攻移只在旗帜紧邻尚未开启的笼子时优先攻击该构件。
    pub(crate) fn ordered_cage(&self, flag: Vec3) -> Option<(&EnemyCamp, usize)> {
        let cage = self.towns.iter().flat_map(|town| &town.story.tribute.scouts.cages)
            .find(|c| Vec3::from_array(c.position).distance_squared(flag) <= 1.0)?;
        let camp = self.enemy_camps.iter().find(|c| c.id == cage.camp && !c.peaceful_truce)?;
        Some((camp, CAGE))
    }

    //只向渲染器公开休眠和离场的姿态，出击的狼按普通战斗单位渲染。
    pub fn scout_wolves(&self) -> impl Iterator<Item = ([f32; 3], f32, bool)> + '_ {
        self.towns.iter().flat_map(|town| {
            let state = &town.story.tribute.scouts;
            let sleeping = state.cages.iter().flat_map(|c| c.wolves.iter().enumerate()
                .map(|(i, &p)| (p, i as f32 * 2.4, true)));
            sleeping.chain(state.fleeing.iter().map(|w| (w.pos, w.yaw, false)))
        })
    }

    //在距离内寻找不重叠且各个目标都能从城镇步行到达的地面。
    pub(crate) fn campaign_camp_site(&mut self, owner: u8, distance: [u32; 2], radius: u32, pieces: &[[i32; 2]]) -> Option<[f32; 3]> {
        self.find_camp_site(owner, distance, radius, pieces, |_, _| true)
    }

    //先检查整座营地的地面，再核对各构件、驻军和物资的落脚点。
    pub(crate) fn find_camp_site(&mut self, owner: u8, distance: [u32; 2], radius: u32, pieces: &[[i32; 2]],
        accepts: impl Fn(&Self, IVec3) -> bool) -> Option<[f32; 3]> {
        let spread = pieces.iter().fold(radius as i32, |r, &[x, z]| r.max(x.abs()).max(z.abs()));
        let cell = self.outside_town(owner, distance.map(|n| n as i32), spread, |world, p, region| {
            if !world.camp_site_clear(p, spread) { return false; }
            for &[x, z] in pieces {
                let cell = p + IVec3::new(x, 0, z);
                if world.topology.region_of(cell) != region || !world.terrain.is_walkable(cell.x, cell.y, cell.z)
                    || world.is_plot_blocked_by_obstacle(cell) || world.stockpile_lookup.contains_key(&cell) { return false; }
            }
            accepts(world, p)
        })?;
        Some((cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5)).to_array())
    }

    //狼笼、帐篷和火塘共享一个地面高度，笼内还要给狼留出站位。
    fn scout_site(&mut self, owner: u8, spec: &Outpost, distance: [u32; 2]) -> Option<[f32; 3]> {
        let [cx, cz] = spec.cage.offset;
        let [tx, tz] = spec.trainer_offset;
        let pieces = [spec.cage.offset, spec.fire.offset, spec.tent.offset, [cx + tx, cz + tz],
            spec.firewood.offset, spec.store.offset];
        let plots = spec.pieces().map(footprint);
        self.camp_on_plots(owner, distance, spec.radius, &pieces, &plots)
    }

    //不同营地的火塘共用与狼笼相同的地面、占地和堆场检查。
    pub(crate) fn camp_on_plots(&mut self, owner: u8, distance: [u32; 2], radius: u32, pieces: &[[i32; 2]],
        plots: &[(IVec2, IVec2)]) -> Option<[f32; 3]> {
        self.find_camp_site(owner, distance, radius, pieces, |world, p| {
            plots.iter().all(|&(lo, hi)| {
                let y = p.y - 1;
                (p.z + lo.y..p.z + hi.y).all(|z| (p.x + lo.x..p.x + hi.x).all(|x| {
                    world.terrain.surface_y(x, z) == Some(y) && world.terrain.is_dry_ground(x, z)
                        && world.terrain.is_walkable(x, y + 1, z)
                        && !world.is_plot_blocked_by_obstacle(IVec3::new(x, y + 1, z))
                        && !world.surface_stockpile_at(x, z)
                }))
            })
        })
    }

    //以部件为中心选取互不重叠的连通落脚格。
    fn scout_positions(&mut self, center: [f32; 3], offset: [i32; 2], radius: i32, count: u32,
        accepts: impl Fn(IVec2) -> bool) -> Vec<[f32; 3]> {
        let origin = Vec3::from_array(center).floor().as_ivec3();
        let region = self.topology.region_of(origin);
        let base = origin + IVec3::new(offset[0], 0, offset[1]);
        self.placement_cells(base, 0, radius).filter_map(|p| {
            if !accepts(IVec2::new(p.x - origin.x, p.z - origin.z)) { return None; }
            let (pos, r) = self.encounter_ground(p.x, p.z)?;
            (region == r && pos[1] == center[1] && !self.is_plot_blocked_by_obstacle(Vec3::from_array(pos).floor().as_ivec3())).then_some(pos)
        }).take(count as usize).collect()
    }

    //先确定全部驻军与笼内狼的位置，无法安置时不产生半座据点。
    pub(crate) fn place_scout_camp(&mut self, owner: u8, name: &str, distance: Option<[u32; 2]>) -> Option<u32> {
        let data = self.resources.vanilla.clone()?;
        let rules = &data.tribute.aftermath;
        let spec = &rules.outpost;
        let center = self.scout_site(owner, spec, distance.unwrap_or(spec.distance))?;
        let workers = self.loot_count(spec.workers);
        let count = self.loot_count(spec.wolves);
        let [cx, cz] = spec.cage.offset;
        let [tx, tz] = spec.trainer_offset;
        let [wx, _, wz] = spec.wolf_offset;
        let plots = spec.pieces().map(footprint);
        let outside = |p: IVec2| !plots.iter().any(|&(lo, hi)| p.cmpge(lo).all() && p.cmplt(hi).all());
        let trainer_cell = IVec2::new(cx + tx, cz + tz);
        let trainer = self.scout_positions(center, trainer_cell.to_array(), 0, 1, outside).pop()?;
        let mut guards = self.scout_positions(center, spec.worker_offset, spec.worker_range, workers,
            |p| outside(p) && p != trainer_cell && p != IVec2::from_array(spec.firewood.offset));
        let (lo, hi) = plots[CAGE];
        let wolves = self.scout_positions(center, [cx + wx, cz + wz], spec.wolf_range, count,
            |p| p.cmpgt(lo).all() && p.cmplt(hi - IVec2::ONE).all());
        if guards.len() != workers as usize || wolves.len() != count as usize { return None; }
        let mut units = vec![(MonsterKind::GoblinWorker, None); guards.len()];
        units.push((MonsterKind::GoblinWolfTrainer, None));
        guards.push(trainer);
        let id = self.place_enemy_camp(owner, CampKind::GoblinWolfOutpost, name, center, units);
        for (h, pos) in self.hostiles.iter_mut().filter(|h| h.camp_id == Some(id)).zip(guards) {
            h.pos = pos;
            h.spawn_pos = pos;
        }
        let camp = self.enemy_camps.last_mut().unwrap();
        camp.props = spec.pieces().into_iter().map(prop).collect();
        camp.install_layout(&mut self.terrain, &data);
        let position = camp.prop_world_pos(&self.terrain, CAGE).to_array();
        let wake_at = self.sim_time + rules.wake_hours * SIM_SECONDS_PER_HOUR;
        self.towns[owner as usize].story.tribute.scouts.cages.push(Cage { camp: id, position, wake_at, wolves });
        self.scout_camp(id);
        let (speaker, portrait) = self.faction_herald_identity(owner);
        self.register_camp_quest(id, &format!("goblin_act2_{id}"), name.into(),
            "i18n(sim.campaigns_tribute.breaking_wolf_cage_before_wolves)".into(), speaker, portrait, None);
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        Some(id)
    }

    //战斗命中只在耐久归零时进入这里，正常唤醒不会触发逃脱对话。
    pub(crate) fn break_scout_piece(&mut self, ci: usize, pi: usize) {
        let camp = &self.enemy_camps[ci];
        if camp.kind != CampKind::GoblinWolfOutpost { return; }
        let pos = camp.prop_world_pos(&self.terrain, pi);
        let id = camp.id;
        let owner = camp.owner;
        let data = self.resources.vanilla.clone().unwrap();
        self.events.push(SimEvent::ObjectDestroyed { pos });
        if pi == TENT {
            self.drop_campaign_loot(owner, &data.tribute.aftermath.outpost.tent_loot, pos);
        } else if pi == CAGE {
            let state = &mut self.towns[owner as usize].story.tribute.scouts;
            let Some(i) = state.cages.iter().position(|c| c.camp == id) else { return };
            let cage = state.cages.swap_remove(i);
            self.release_raid_stores(id);
            self.topology.ensure_fresh(&mut self.terrain);
            for start in cage.wolves {
                let cell = Vec3::from_array(start).floor().as_ivec3();
                let goal = self.raid_exit(owner, cell, &data.tribute);
                let path = find_path_hostile(&self.terrain, cell, goal).unwrap_or_default().into();
                self.towns[owner as usize].story.tribute.scouts.fleeing.push(Refugee { pos: start, yaw: 0.0, path });
            }
            self.post_scout_letter(owner, Story::Escape, cage.position, None);
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //计时到期撤走驯狼师并释放原先的狼，移除动作不进入击杀奖励。
    fn wake_scout_wolves(&mut self, owner: u8, cage: Cage, waves: &mut Vec<CampRaider>) {
        let Some(camp) = self.enemy_camps.iter_mut().find(|c| c.id == cage.camp) else { return };
        let center = camp.center;
        let data = self.resources.vanilla.clone().expect_text("sim.campaigns_tribute.post_needs_battle_data");
        camp.set_camp_piece(&mut self.terrain, &data, CAGE, false);
        camp.props[CAGE].hp = 0.0;
        self.topology.ensure_fresh(&mut self.terrain);
        self.events.push(SimEvent::GoblinDeparted { pos: Vec3::from_array(cage.position) });
        self.hostiles.retain(|h| {
            if h.camp_id != Some(cage.camp) || h.kind != MonsterKind::GoblinWolfTrainer || h.hp <= 0.0 { return true; }
            self.enemy_memory.remove(&h.id);
            self.events.push(SimEvent::GoblinDeparted { pos: Vec3::from_array(h.pos) });
            false
        });
        self.release_raid_stores(cage.camp);
        self.new_raid_party(owner, cage.camp, super::mission::Source::Outpost, data.tribute.cleanup_hours);
        waves.extend(cage.wolves.into_iter().map(|pos| (cage.camp, MonsterKind::GoblinWolf, center, Some(pos))));
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //推进逃离、唤醒、建营和各条来信的独立时钟。
    pub(crate) fn step_scout_camps(&mut self, owner: u8, dt: f32, waves: &mut Vec<CampRaider>) {
        let state = &mut self.towns[owner as usize].story.tribute.scouts;
        let speed = if state.fleeing.is_empty() { 0.0 } else {
            let data = self.resources.vanilla.as_ref().expect_text("sim.campaigns_tribute.we_need_monster_template_forward");
            let key = &data.tribute.aftermath.outpost.tame_template;
            data.monsters_gm.monsters[key].speed * crate::animal_work::SPEED_UNIT
        };
        state.fleeing.retain_mut(|w| {
            step_along_voxel_path(&self.terrain, &mut w.pos, &mut w.yaw, &mut w.path, speed, dt);
            if !w.path.is_empty() { return true; }
            self.events.push(SimEvent::GoblinDeparted { pos: Vec3::from_array(w.pos) });
            false
        });
        while let Some(i) = self.towns[owner as usize].story.tribute.scouts.cages.iter().position(|c| self.sim_time >= c.wake_at) {
            let cage = self.towns[owner as usize].story.tribute.scouts.cages.swap_remove(i);
            self.wake_scout_wolves(owner, cage, waves);
        }
        let state = &self.towns[owner as usize].story.tribute.scouts;
        let place = self.game_mode != GameModeKind::Peaceful && state.next_at.is_some_and(|t| t <= self.sim_time);
        let mail = state.letters.due(self.sim_time);
        if !place && !mail { return; }
        let Some(data) = self.resources.vanilla.clone() else { return };
        let rules = &data.tribute.aftermath;
        if mail { self.step_scout_letters(owner, rules); }
        if !place { return; }
        let n = self.towns[owner as usize].story.tribute.scouts.spawned + 1;
        let name = lang::message("sim.campaigns_tribute.front_wolf_cage_outpost", &[format_args!("{n}"), format_args!("{}", rules.camp_count)]);
        let Some(id) = self.place_scout_camp(owner, &name, None) else {
            log::warn!("{}", lang::trf("sim.campaigns_tribute.front_outpost_connected_locations_wait", &[format_args!("{n}")]));
            self.towns[owner as usize].story.tribute.scouts.next_at = Some(self.sim_time + data.tribute.check_hours * SIM_SECONDS_PER_HOUR);
            return;
        };
        self.towns[owner as usize].story.goblin_war = GoblinWarStage::ForwardScoutsActive;
        let [base, extra] = rules.interval;
        let next = (n < rules.camp_count).then(|| self.sim_time + (base + self.next_rand_f32() * extra) * SIM_SECONDS_PER_HOUR);
        let state = &mut self.towns[owner as usize].story.tribute.scouts;
        state.spawned = n;
        state.next_at = next;
        if next.is_none() { self.finish_scout_wave(owner, rules); }
        self.scout_hint(owner, self.scout_cage(id).unwrap().0, rules);
    }

}

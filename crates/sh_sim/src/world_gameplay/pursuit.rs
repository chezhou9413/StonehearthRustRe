use sh_assets::i18n::ExpectText as _;
use glam::{IVec3, Vec3};
use rayon::prelude::*;

use super::{enemy_siege, ranged::AttackArea};
use crate::{GameWorld, HostileUnit, VoxelWorld, pathfinder::{find_path_hostile, nearby_path}};

//当步的追击意图。跨步只保留轮转位置，目标和站位随战况重新计算。
pub(super) struct Route {
    pub mi: usize,
    pub start: IVec3,
    pub goal: Option<IVec3>,
    pub breach: bool,
    pub zone: Option<(Vec3, f32)>,
    pub castle: Option<(Vec3, f32)>,
    pub patrol: bool,
}

impl HostileUnit {
    //已处理请求按单位编号错开复查时间。
    pub(crate) fn schedule_repath(&mut self) {
        self.repath_timer = 1.0 + (self.id % 10) as f32 * 0.12;
    }

    //脚下失去支撑或架子已与地面断开时沿本列落地，不能穿过实墙、楼板或门。
    pub(super) fn land_after_construction(&mut self, terrain: &VoxelWorld, cell: IVec3) {
        let below = cell - IVec3::Y;
        if terrain.is_blocked(below.x, below.y, below.z) { return; }
        let y = terrain.landing_y(below);
        if !terrain.is_walkable(cell.x, y, cell.z)
            || (y..cell.y).any(|h| terrain.hostile_blocked(IVec3::new(cell.x, h, cell.z))) { return; }
        self.pos[1] = y as f32;
        self.moving = false;
        self.path.clear();
        self.repath_timer = 0.0;
    }
}

//临时站板和梯子都可能在施工中与目标层断开。
pub(super) fn on_support(terrain: &VoxelWorld, cell: IVec3) -> bool {
    terrain.is_ladder(cell.x, cell.y, cell.z)
        || terrain.nav_flags(cell.x, cell.y - 1, cell.z) & crate::voxel_world::NAV_SCAFFOLD != 0
}

//索敌结果按怪物顺序收集。破门和守护目标可能需要第二次搜索，事先为它们预留额度。
pub(super) fn take_batch(routes: &mut Vec<Route>, cursor: &mut usize, targets: &[Option<usize>]) {
    const SEARCHES_PER_TICK: usize = 16;
    if routes.is_empty() { return; }
    let first = routes.partition_point(|r| r.mi < *cursor);
    routes.rotate_left(first);
    let mut left = SEARCHES_PER_TICK;
    for (i, r) in routes.iter().enumerate() {
        let secondary = r.breach && (r.goal.is_some() || targets[r.mi].is_some())
            || r.castle.is_some() && targets[r.mi].is_some();
        let cost = 1 + usize::from(secondary);
        if cost > left {
            *cursor = r.mi;
            routes.truncate(i);
            return;
        }
        left -= cost;
    }
    *cursor = 0;
}

//只有追击确实失败时才收集可破坏设施的作业位，同一批的破门者共用。
pub(super) fn solve(world: &GameWorld, routes: &[Route], targets: &[Option<usize>]) -> Vec<Option<Vec<IVec3>>> {
    if routes.is_empty() { return Vec::new(); }
    let _timing = sh_assets::profile::system("sim.world_gameplay.enemy_pursues_path");
    let data = world.resources.vanilla.as_deref().expect_text("sim.world_gameplay.we_need_monster_template_pursuit");
    let mut paths: Vec<_> = routes.par_iter().map(|r| {
        let m = &world.hostiles[r.mi];
        let weapon = m.ranged(data);
        let target = targets[r.mi];
        let chase = if (weapon.is_some() || r.zone.is_some()) && let Some(ci) = target {
            AttackArea::enemy(weapon, m.range(data), r.zone).path(world, r.start, world.citizens[ci].pos, true)
        } else if r.castle.is_some() && target.is_none() { None }
            else { r.goal.and_then(|g| find_path_hostile(&world.terrain, r.start, g)) };
        chase.or_else(|| {
            let (to, range) = r.castle?;
            AttackArea::enemy(weapon, range, r.zone).path(world, r.start, to, true)
        })
    }).collect();
    if routes.iter().zip(&paths).any(|(r, p)| r.breach && p.is_none()) {
        let stands = world.siege_stands();
        paths.par_iter_mut().zip(routes.par_iter()).for_each(|(path, r)| {
            if r.breach && path.is_none() {
                *path = enemy_siege::breach_path(&world.terrain, r.start, &stands, world.hostiles[r.mi].target_town, r.zone);
            }
        });
    }
    //追击与破门都失败时，先沿架子走回最近的常设地面，再从新位置索敌。
    let terrain = &world.terrain;
    for (path, r) in paths.iter_mut().zip(routes) {
        if path.is_none() && on_support(terrain, r.start) {
            *path = nearby_path(terrain, r.start, |_, p| !terrain.hostile_blocked(p),
                |p| p != r.start && terrain.walkable_after_teardown(p, false));
        }
    }
    paths
}

//按窃贼出手次序预订身边的货物，再从后向前取走，避免多人拾取时物品下标错位。
pub(super) fn steal(world: &mut GameWorld, thieves: Vec<(usize, [f32; 3])>, nearby: &mut Vec<usize>) {
    if thieves.is_empty() { return; }
    world.sync_appeal_index();
    let mut picks = Vec::new();
    for (mi, point) in thieves {
        let thief = &world.hostiles[mi];
        if thief.hp <= 0.0 || thief.carried_loot.is_some() { continue; }
        let pos = Vec3::from_array(point);
        world.spatial.loose_items.query_radius(pos, 2.6, nearby);
        let found = nearby.iter().copied().filter(|&i| {
            let it = &world.dropped_items[i];
            it.camp_loot.is_none() && it.reserved_by.is_none() && it.pos.distance_squared(pos) <= 2.6 * 2.6
                && thief.target_town.is_none_or(|owner| world.drop_owner(it) == Some(owner))
        }).min();
        if let Some(i) = found {
            world.dropped_items[i].reserved_by = Some(thief.id);
            picks.push((i, mi));
        }
    }
    if picks.is_empty() { return; }
    picks.sort_unstable();
    for (i, mi) in picks.into_iter().rev() {
        let it = world.remove_ground_item(i);
        let thief = &mut world.hostiles[mi];
        thief.carried_loot = Some(it.as_carried());
        thief.path.clear();
        thief.repath_timer = 0.0;
    }
    world.ledger.mark_dirty();
}

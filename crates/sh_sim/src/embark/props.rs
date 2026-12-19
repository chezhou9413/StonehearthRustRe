use std::f32::consts::{FRAC_PI_2, PI};

use glam::{IVec3, Vec3};

use crate::{GameWorld, PropKind, WorldProp};

impl PropKind {
    //占地沿用落营时的尺寸，上界不包含在内。
    pub fn bounds(self, center: IVec3) -> (IVec3, IVec3) {
        match self {
            Self::CampStandard => (center, center + IVec3::new(1, 4, 1)),
            Self::Firepit => (center - IVec3::new(1, 0, 1), center + IVec3::new(2, 2, 2)),
        }
    }
}

impl WorldProp {
    pub const INITIAL_SCALE: f32 = 0.1;

    //营地模型原始朝向为半圈，操作步数从该方向算起。
    pub fn yaw_for(turns: u8) -> f32 {
        PI + f32::from(turns) * FRAC_PI_2
    }

    //重新搬迁时从场上的实际朝向开始。
    pub fn turns(&self) -> u8 {
        (((self.yaw - PI) / FRAC_PI_2).round() as i32).rem_euclid(4) as u8
    }
}

impl GameWorld {
    //客户端预览和房主结算共同校验归属、地面支撑与完整的占地空间。
    pub fn camp_move_error(&self, owner: u8, prop: &WorldProp, cell: IVec3, turns: u8) -> Option<&'static str> {
        if owner != prop.owner { return Some("只能移动本城的营地设施"); }
        if turns > 3 { return Some("朝向无效"); }
        let old = prop.pos.floor().as_ivec3();
        if cell == old {
            return (turns == prop.turns()).then_some("请移动位置或调整朝向");
        }
        if self.town_celebrating(owner) { return Some("请在庆典结束后再移动营地设施"); }
        if !self.terrain.in_bounds(cell.x, cell.y, cell.z) { return Some("已超出地图范围"); }
        if self.territory_at(cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5)) != owner {
            return Some("只能放在本城领地内");
        }
        let (lo, hi) = prop.kind.bounds(cell);
        let (old_lo, old_hi) = prop.kind.bounds(old);
        for z in lo.z..hi.z {
            for x in lo.x..hi.x {
                if !self.terrain.fixture_support_at(IVec3::new(x, cell.y - 1, z))
                    || self.terrain.get(x, cell.y, z).is_water() {
                    return Some("需要完整、干燥的平地支撑");
                }
                for y in lo.y..hi.y {
                    let p = IVec3::new(x, y, z);
                    let own = p.cmpge(old_lo).all() && p.cmplt(old_hi).all();
                    if self.terrain.blocked_for_move(p, usize::from(own)) || self.is_plot_blocked_by_obstacle(p)
                        || self.terrain.is_ladder(x, y, z) || self.terrain.is_portal(x, y, z) {
                        return Some("占地内有障碍，或空间不足");
                    }
                }
            }
        }
        let covers = |p: IVec3| p.cmpge(lo).all() && p.cmplt(hi).all();
        if self.box_overlaps_plan(lo, hi, Some(prop.id)) {
            return Some("与已有分区、家具或建筑重叠");
        }
        if self.citizens.iter().any(|c| covers(c.cell_pos())) || self.dropped_items.iter().any(|d| covers(d.cell)) {
            return Some("请避开居民和地面物品");
        }
        None
    }

    //直接更新原实体，保留升级后的模型、祝福、燃料和点燃状态。
    pub(crate) fn move_camp_prop(&mut self, owner: u8, id: u32, cell: IVec3, turns: u8) {
        let Some(i) = self.props.iter().position(|p| p.id == id) else { return };
        let prop = &self.props[i];
        if self.camp_move_error(owner, prop, cell, turns).is_some() { return; }
        let old = prop.pos.floor().as_ivec3();
        if old != cell {
            let (lo, hi) = prop.kind.bounds(old);
            self.terrain.remove_collision_box(lo, hi);
            let (lo, hi) = prop.kind.bounds(cell);
            self.terrain.add_collision_box(lo, hi);
            let pos = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
            if prop.kind == PropKind::Firepit {
                self.release_firepit_visitors(id);
            } else if prop.pos == self.player_camp(owner) {
                //联机合并城镇时可能保留多面旗帜，只有主旗会带动领地中心。
                if owner == 0 { self.camp_center = pos; }
                if let Some(player) = self.players.iter_mut().find(|p| p.player_id == owner) {
                    player.camp_center = pos.to_array();
                }
            }
            self.props[i].pos = pos;
        }
        self.props[i].yaw = WorldProp::yaw_for(turns);
    }
}

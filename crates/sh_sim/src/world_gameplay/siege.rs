use glam::{IVec3, Vec3};

use crate::{CampKind, EnemyCamp, GameWorld, combat::CombatTarget};
use crate::pathfinder::find_path_to_any;

use super::combat_sight;

impl GameWorld {
    //主墓室和狼笼可按任务标记进攻，直接点击墙面时也能单独拆除相应构件。
    pub(super) fn ordered_camp_piece(&self, flag: Vec3, from: Vec3) -> Option<(CombatTarget, Vec3)> {
        let cell = flag.floor().as_ivec3();
        if let Some((camp, part)) = self.ordered_cage(flag) {
            return Some((CombatTarget::Camp { id: camp.id, part }, self.camp_contact(camp, part, from)));
        }
        for camp in self.camp_scenery().filter(|c| c.has_layout() && !c.peaceful_truce) {
            let data = self.resources.vanilla.as_ref().expect("营地需要战役数据");
            let center = Vec3::from_array(camp.center);
            if center.distance_squared(flag) > (camp.layout_radius(data) * 2.0).powi(2) { continue; }
            let target = |part| (CombatTarget::Camp { id: camp.id, part }, camp.piece_contact(data, part, from));
            if camp.kind == CampKind::UndeadCrypt && center.distance_squared(flag) <= 1.0 && camp.props[data.crypt.core].hp > 0.0 {
                return Some(target(data.crypt.core));
            }
            for (part, prop) in camp.props.iter().enumerate() {
                if prop.hp <= 0.0 || camp.is_decoration(data, part) { continue; }
                if camp.piece_boxes(data, part).any(|(lo, hi)| {
                    cell.x >= lo.x && cell.x < hi.x && cell.z >= lo.z && cell.z < hi.z
                        && cell.y >= lo.y - 1 && cell.y <= hi.y
                }) {
                    return Some(target(part));
                }
            }
        }
        None
    }

    //同一营地的索敌、朝向、近战生效点以及飞行终点按相同的外墙轮廓计算。
    pub(super) fn camp_contact(&self, camp: &EnemyCamp, part: usize, from: Vec3) -> Vec3 {
        if camp.has_layout() {
            let data = self.resources.vanilla.as_ref().expect("营地需要战役数据");
            camp.piece_contact(data, part, from)
        } else {
            camp.prop_world_pos(&self.terrain, part)
        }
    }

    //飞行物提前撞到栏杆或侧柱时，接触格必须属于当前目标。
    pub(super) fn hits_camp_wall(&self, target: CombatTarget, cell: IVec3) -> bool {
        let CombatTarget::Camp { id, part } = target else { return false };
        let Some(camp) = self.camp_scenery().find(|c| c.id == id && c.has_layout()) else { return false };
        let data = self.resources.vanilla.as_ref().expect("营地需要战役数据");
        camp.piece_boxes(data, part).any(|(lo, hi)| cell.cmpge(lo).all() && cell.cmplt(hi).all())
    }

    //只在需要新路径时枚举外围落脚格，让寻路器一次选出可达的墙边或入口。
    pub(super) fn siege_path(&self, camp: &EnemyCamp, part: usize, start: IVec3) -> Option<Vec<IVec3>> {
        let data = self.resources.vanilla.as_ref().expect("营地需要战役数据");
        let mut goals = Vec::new();
        let mut consider = |x, z| {
            let Some(y) = self.terrain.surface_y(x, z) else { return };
            let p = IVec3::new(x, y + 1, z);
            if !self.terrain.is_walkable(x, p.y, z) || !self.topology.are_connected(start, p) { return; }
            let feet = p.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
            let contact = camp.piece_contact(data, part, feet);
            if feet.distance_squared(contact) <= 2.6 * 2.6 && combat_sight(&self.terrain, feet, contact) {
                goals.push(p);
            }
        };
        for (lo, hi) in camp.piece_boxes(data, part) {
            for r in 1..=2 {
                let (left, right) = (lo.x - r, hi.x + r - 1);
                let (front, back) = (lo.z - r, hi.z + r - 1);
                for x in left..=right {
                    consider(x, front);
                    consider(x, back);
                }
                for z in front + 1..back {
                    consider(left, z);
                    consider(right, z);
                }
            }
        }
        if goals.is_empty() { return None; }
        find_path_to_any(&self.terrain, start, &goals)
    }
}

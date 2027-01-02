use sh_assets::i18n::ExpectText as _;
use glam::{IVec3, Vec3};

use crate::{CampKind, Citizen, CitizenTask, EnemyCamp, GameWorld, combat::CombatTarget};
use crate::pathfinder::work_path;

use super::ranged::AttackArea;

impl GameWorld {
    //指定构件时不转火。整营清剿先迎击附近守军，再拆除建筑，最后追击可见的剩余守军。
    pub(super) fn siege_target(&self, c: &Citizen, id: u32, part: Option<usize>, sight: f32)
        -> Option<(CombatTarget, Vec3)> {
        let excluded = self.siege_exclusions(c);
        let guard = if part.is_none() {
            let locked = c.fighting_monster();
            self.camp_defenders(id).filter(|h| self.hostile_in_view(h) && !excluded.contains(&CombatTarget::Monster(h.id)))
                .min_by(|a, b| {
                    let distance = |h: &crate::HostileUnit| Vec3::from_array(h.pos).distance_squared(c.pos);
                    (Some(a.id) != locked).cmp(&(Some(b.id) != locked)).then_with(|| distance(a).total_cmp(&distance(b)))
                })
                .map(|h| (CombatTarget::Monster(h.id), Vec3::from_array(h.pos)))
        } else { None };
        if guard.is_some_and(|(_, pos)| pos.distance_squared(c.pos) <= sight * sight) { return guard; }
        let Some(camp) = self.camp_scenery().find(|site| site.id == id && !site.peaceful_truce) else { return guard };
        let data = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.camp_needs_battle_data");
        let piece = |part| {
            let target = CombatTarget::Camp { id, part };
            (camp.attackable_piece(data, part) && !excluded.contains(&target))
                .then(|| (target, self.camp_contact(camp, part, c.pos)))
        };
        if let Some(part) = part { return piece(part); }
        //绕墙时保留已选构件，避免相邻两座建筑交替打断行走。
        if let CitizenTask::Fight { target: Some(CombatTarget::Camp { id: current, part }), .. } = c.task
            && current == id && let Some(target) = piece(part) { return Some(target); }
        (0..camp.props.len()).filter_map(piece)
            .min_by(|a, b| a.1.distance_squared(c.pos).total_cmp(&b.1.distance_squared(c.pos))).or(guard)
    }

    //主墓室和狼笼可按任务标记进攻，直接点击墙面时也能单独拆除相应构件。
    pub(super) fn ordered_camp_piece(&self, flag: Vec3, from: Vec3) -> Option<(CombatTarget, Vec3)> {
        let cell = flag.floor().as_ivec3();
        if let Some((camp, part)) = self.ordered_cage(flag) {
            return Some((CombatTarget::Camp { id: camp.id, part }, self.camp_contact(camp, part, from)));
        }
        for camp in self.camp_scenery().filter(|c| c.has_layout() && !c.peaceful_truce) {
            let data = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.camp_needs_battle_data");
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
            let data = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.camp_needs_battle_data");
            camp.piece_contact(data, part, from)
        } else {
            camp.prop_world_pos(&self.terrain, part)
        }
    }

    //飞行物提前撞到栏杆或侧柱时，接触格必须属于当前目标。
    pub(super) fn hits_camp_wall(&self, target: CombatTarget, cell: IVec3) -> bool {
        let CombatTarget::Camp { id, part } = target else { return false };
        let Some(camp) = self.camp_scenery().find(|c| c.id == id && c.has_layout()) else { return false };
        let data = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.camp_needs_battle_data");
        camp.piece_boxes(data, part).any(|(lo, hi)| cell.cmpge(lo).all() && cell.cmplt(hi).all())
    }

    //只在需要新路径时枚举外围落脚格，让寻路器一次选出可达的墙边或入口。
    pub(super) fn siege_path(&self, owner: u8, camp: &EnemyCamp, part: usize, start: IVec3, area: AttackArea) -> Option<Vec<IVec3>> {
        let data = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.camp_needs_battle_data");
        let mut goals = Vec::new();
        let mut consider = |x, z| {
            let Some(y) = self.terrain.surface_y(x, z) else { return };
            let p = IVec3::new(x, y + 1, z);
            if !self.terrain.is_walkable(x, p.y, z) || !self.topology.are_connected(start, p) { return; }
            let feet = p.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
            let contact = self.camp_contact(camp, part, feet);
            if p != start && area.can_attack(&self.terrain, feet, contact) {
                goals.push(p);
            }
        };
        let mut perimeter = |lo: IVec3, hi: IVec3| {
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
        };
        if camp.has_piece_bounds(data, part) {
            for (lo, hi) in camp.piece_boxes(data, part) { perimeter(lo, hi); }
        } else {
            let base = camp.prop_world_pos(&self.terrain, part).floor().as_ivec3();
            perimeter(base, base + IVec3::ONE);
        }
        if goals.is_empty() { return None; }
        work_path(self, Some(owner), start, &goals)
    }
}

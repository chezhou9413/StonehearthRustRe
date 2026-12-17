use glam::{IVec3, Vec3};

use crate::{Citizen, GameWorld};

impl GameWorld {
    //围绕城镇尝试不同方位，只使用远离旗帜且能走到居民所在区域的陆地。
    pub(crate) fn encounter_origin(&mut self, radius: f32) -> Option<[f32; 3]> {
        self.origin_reachable_by(radius, |_| true)
    }

    //指定哪些居民能接应本次遭遇，避免邮车出现在仅其他城镇能到达的孤岛上。
    pub(crate) fn origin_reachable_by(&mut self, radius: f32, accepts: impl Fn(&Citizen) -> bool) -> Option<[f32; 3]> {
        let regions: std::collections::HashSet<_> = self.citizens.iter().filter(|c| !c.is_incapacitated())
            .filter(|c| accepts(c))
            .map(|c| self.topology.region_of(c.cell_pos())).filter(|id| *id != 0).collect();
        self.origin_in_regions(self.camp_center, radius, |region| regions.contains(&region))
    }

    //以受袭城镇为中心，避开其他城镇驻地并保证来袭者能到达本城。
    pub(crate) fn raid_origin(&mut self, owner: u8, radius: f32) -> Option<[f32; 3]> {
        self.topology.ensure_fresh(&mut self.terrain);
        let center = Vec3::from_array(self.players.iter().find(|p| p.player_id == owner)?.camp_center);
        let regions: std::collections::HashSet<_> = self.citizens.iter().filter(|c| c.owner == owner && !c.is_incapacitated())
            .map(|c| self.topology.region_of(c.cell_pos())).filter(|id| *id != 0).collect();
        self.origin_in_regions(center, radius, |region| regions.contains(&region))
    }

    //为外派和送别寻找本城可达的外围入口与营火旁站立格。
    pub(crate) fn town_arrival(&mut self, owner: u8) -> Option<(Vec3, Vec3)> {
        self.topology.ensure_fresh(&mut self.terrain);
        let (center, pos, region) = self.arrival_ground(owner)?;
        let start = self.origin_in_regions(center, 34.0, |id| id == region).unwrap_or(pos);
        Some((Vec3::from_array(start), Vec3::from_array(pos)))
    }

    //定居检查与实际迁入共用营地落脚点，界面查询不消耗随机数。
    pub(crate) fn arrival_ground(&self, owner: u8) -> Option<(Vec3, [f32; 3], u32)> {
        let center = self.players.iter().find(|p| p.player_id == owner)
            .map_or(self.camp_center, |p| Vec3::from_array(p.camp_center));
        let home = center.floor().as_ivec3();
        let regions: std::collections::HashSet<_> = self.citizens.iter().enumerate().filter(|(_, c)| c.owner == owner)
            .filter_map(|(i, _)| self.departure_cell(i))
            .map(|p| self.topology.region_of(p)).filter(|id| *id != 0).collect();
        for r in 2_i32..=8 {
            for dx in -r..=r {
                for dz in -r..=r {
                    if dx.abs().max(dz.abs()) != r { continue; }
                    let Some((pos, region)) = self.camp_ground(home.x + dx, home.z + dz, home.y,
                        |id| regions.is_empty() || regions.contains(&id)) else { continue; };
                    return Some((center, pos, region));
                }
            }
        }
        None
    }

    //营地铺路后，原地表的站位可能被覆盖。再检查营地同层和相邻台阶上的永久地面。
    pub(crate) fn camp_ground(&self, x: i32, z: i32, level: i32, accepts: impl Fn(u32) -> bool)
        -> Option<([f32; 3], u32)> {
        if let Some(ground) = self.encounter_ground(x, z).filter(|&(_, id)| accepts(id)) {
            return Some(ground);
        }
        let surface = self.terrain.surface_y(x, z)?;
        for y in [level, level + 1, level - 1, surface + 2] {
            if self.terrain.nav_flags(x, y - 1, z) & crate::voxel_world::NAV_BUILT_SOLID == 0
                || !self.terrain.is_walkable(x, y, z) || self.terrain.is_ladder(x, y, z)
                || !self.terrain.get(x, y, z).is_air() { continue; }
            let cell = IVec3::new(x, y, z);
            let id = self.topology.region_of(cell);
            if id != 0 && accepts(id) {
                return Some(((cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5)).to_array(), id));
            }
        }
        None
    }

    //从指定的连通区域选择一个离所有营地足够远的入口。
    pub(crate) fn origin_in_regions(&mut self, center: Vec3, radius: f32, accepts: impl Fn(u32) -> bool) -> Option<[f32; 3]> {
        let angle = self.next_rand_f32() * std::f32::consts::TAU;
        for i in 0..32 {
            let a = angle + i as f32 * 2.39996;
            let r = radius * (1.0 + (i % 3) as f32 * 0.12);
            let x = (center.x + a.cos() * r).floor() as i32;
            let z = (center.z + a.sin() * r).floor() as i32;
            let Some((pos, region)) = self.encounter_ground(x, z) else { continue; };
            if accepts(region) && self.players.iter().filter(|p| p.is_camp_placed).all(|p| {
                let dx = pos[0] - p.camp_center[0];
                let dz = pos[2] - p.camp_center[2];
                dx*dx + dz*dz >= (radius * 0.75).powi(2)
            }) { return Some(pos); }
        }
        None
    }

    //从集结点散开时重新取脚底高度，周围是悬崖或水面时在集结点出场。
    pub(crate) fn formation_ground(&self, rally: [f32; 3], dx: f32, dz: f32) -> Option<[f32; 3]> {
        let (home, region) = self.encounter_ground(rally[0].floor() as i32, rally[2].floor() as i32)?;
        let cell = self.encounter_ground((home[0]+dx).floor() as i32, (home[2]+dz).floor() as i32);
        Some(cell.filter(|(_, id)| *id == region).map_or(home, |(pos, _)| pos))
    }

    //校验地表、积水和楼层连通编号。
    pub(crate) fn encounter_ground(&self, x: i32, z: i32) -> Option<([f32; 3], u32)> {
        let ground = self.terrain.surface_y(x, z)?;
        let y = ground + 1;
        if !self.terrain.is_dry_ground(x, z) || !self.terrain.is_walkable(x, y, z) { return None; }
        let region = self.topology.region_of(IVec3::new(x, y, z));
        (region != 0).then(|| ((Vec3::new(x as f32 + 0.5, y as f32, z as f32 + 0.5)).to_array(), region))
    }
}

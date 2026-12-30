use glam::IVec3;
use sh_sim::pathfinder::{find_path_to_any, mounted_path, mounted_stand};
use super::Inspector;

//脚下格的三个坐标必须完整提供。
pub(super) fn cell(text: &str) -> Option<IVec3> {
    let mut xyz = text.split(',');
    let mut coord = || xyz.next()?.parse().ok();
    let p = IVec3::new(coord()?, coord()?, coord()?);
    xyz.next().is_none().then_some(p)
}

impl Inspector<'_> {
    //模拟命令和界面预览都按本城已探索范围查询。
    fn explored(&self, p: IVec3) -> bool {
        self.world.terrain.in_bounds(p.x, p.y, p.z)
            && self.world.terrain_explored_for(self.owner, p.as_vec3() + glam::Vec3::splat(0.5))
    }

    //按需检查地表、净空和占用。净空从脚下格开始向上计算。
    pub(super) fn cell_info(&self, p: IVec3, field: &str, n: i64) -> Option<i64> {
        let t = &self.world.terrain;
        if !self.explored(p) { return Some(sh_mod_api::INVALID); }
        Some(match field {
            "surface_y" => i64::from(t.surface_y(p.x, p.z)?),
            "walk" => t.is_walkable(p.x, p.y, p.z).into(),
            "ride" => mounted_stand(t, p).into(),
            "clear" if (1..=i64::from(t.size_y())).contains(&n) =>
                (p.y..p.y + n as i32).all(|y| !t.is_blocked(p.x, y, p.z)).into(),
            "farm" => self.world.farm_zone_at(p).unwrap_or(0).into(),
            "stockpile" => self.world.stockpile_zone_at(p).unwrap_or(0).into(),
            "building" => self.world.buildings_at(p).next().map_or(0, |s| s.id.into()),
            _ => return None,
        })
    }

    //只返回本次寻路的途经格。到达起点、无法抵达与输入错误分别报告。
    pub(super) fn find_route(&mut self, start: &str, targets: &str, mode: i64) -> Option<i64> {
        self.route.clear();
        let start = cell(start)?;
        if !self.explored(start) || targets.len() > 4096 { return Some(sh_mod_api::INVALID); }
        let goals = targets.split(';').map(cell).collect::<Option<Vec<_>>>()?;
        if goals.iter().any(|&p| !self.explored(p)) { return Some(sh_mod_api::INVALID); }
        let t = &self.world.terrain;
        let path = match mode {
            0 if t.is_walkable(start.x, start.y, start.z) => {
                if goals.contains(&start) { return Some(0); }
                find_path_to_any(t, start, &goals)
            }
            0 => None,
            1 => mounted_path(t, start, &goals),
            _ => return None,
        };
        let Some(path) = path else { return Some(-1) };
        if path.iter().any(|&p| !self.explored(p)) { return Some(-1); }
        self.route = path;
        Some(self.route.len() as i64)
    }
}

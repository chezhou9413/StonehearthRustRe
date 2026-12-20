use sh_assets::i18n as lang;
use glam::IVec3;
use sh_assets::fixtures::Requirement;
use crate::{GameWorld, ResourceId};

impl GameWorld {
    //普通安装使用现状，蓝图预览和正式提交还要扣除开挖区域、计入将要砌好的墙柱。
    pub fn fixture_requirement_error(
        &self, id: ResourceId, cell: IVec3, angle: i32,
        planned: impl Fn(IVec3) -> (bool, bool),
    ) -> Option<&'static str> {
        let rule = self.resources.fixtures.rules.get(&id)?;
        for req in &rule.requires {
            let p = cell + req.offset(angle);
            if !self.terrain.in_bounds(p.x, p.y, p.z) { return Some(lang::tr("sim.installation.spare_parts_required_checked_beyond")); }
            let (built, removed) = planned(p);
            match *req {
                Requirement::Support { .. } if !built && (removed || !self.terrain.fixture_support_at(p)) =>
                    return Some(lang::tr("sim.installation.accessories_lack_support_block_given")),
                Requirement::Air { .. } if built || (!removed && (!self.terrain.get(p.x, p.y, p.z).is_air()
                    || self.terrain.is_blocked(p.x, p.y, p.z))) =>
                    return Some(lang::tr("sim.installation.spare_parts_space_needs_left")),
                Requirement::Water { minimum, .. } if built || removed || crate::hydrology::stored_mass(self, p) < minimum =>
                    return Some(lang::tr("sim.installation.s_enough_water_assigned_location")),
                _ => {}
            }
        }
        None
    }

    //调用方只能切换自己声明且已安装在本城的状态。空名表示恢复基础外观。
    pub fn fixture_state(&self, owner: u8, ns: &str, id: u32, name: &str) -> Option<Option<u16>> {
        let f = self.furniture.iter().find(|f| f.id == id && f.owner == owner && f.built && !f.should_restock)?;
        let rule = self.resources.fixtures.rules.get(&self.resources.find(&f.uri)?)?;
        if rule.package != ns { return None; }
        Some(if name.is_empty() { None } else { Some(*rule.states.get(name)?) })
    }

    //表现状态与家具一起同步，保留占地、领地、库存和生产预约。
    pub fn set_fixture_state(&mut self, owner: u8, id: u32, state: Option<u16>) {
        if let Some(f) = self.furniture.iter_mut().find(|f| f.id == id && f.owner == owner && f.built)
            && f.visual_state != state {
            f.visual_state = state;
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }
}

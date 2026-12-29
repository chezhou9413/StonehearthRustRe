use super::{Applied, DevCreatureConfig};
use crate::{CritterKind, GameWorld, MonsterKind};
use glam::{IVec3, Vec3};

impl GameWorld {
    //普通召唤只接受声明的动作和本城居民。全部落点检查通过后统一支付，随后直接生成。
    pub(super) fn summon_mod_unit(&mut self, owner: u8, action: &str, uri: &str, citizen: u32, cell: IVec3) -> Applied {
        let r = self.resources.clone();
        let unit = r.creatures.mod_units.iter().find(|d| d.entity == uri).ok_or("未注册该单位")?;
        let rule = unit.summon.as_ref().filter(|v| v.action == action).ok_or("该动作没有召唤此单位的权限")?;
        let c = self.citizens.by_id(citizen).filter(|c| c.owner == owner && !c.is_incapacitated() && !self.on_expedition(c))
            .ok_or("召唤者不在本城或无法行动")?;
        if !self.terrain.in_bounds(cell.x, cell.y, cell.z) { return Err("召唤位置超出地图".into()); }
        let cell = if unit.aquatic {
            crate::wildlife::water_landing(&self.terrain, cell, 0).ok_or("此处没有可用水域")?
        } else {
            if !self.terrain.is_walkable(cell.x, cell.y, cell.z) || !self.terrain.get(cell.x, cell.y, cell.z).is_air() {
                return Err("该单位需要可站立的陆地".into());
            }
            cell
        };
        let pos = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
        if c.pos.distance_squared(pos) > f32::from(rule.radius).powi(2) || !self.sees_opponent(c, pos) {
            return Err("召唤地点太远或被遮挡".into());
        }
        if self.citizens.iter().any(|c| c.cell_pos() == cell)
            || self.hostiles.iter().any(|m| Vec3::from_array(m.pos).floor().as_ivec3() == cell)
            || self.wild_critters.iter().any(|a| Vec3::from_array(a.pos).floor().as_ivec3() == cell)
            || self.livestock.iter().any(|a| Vec3::from_array(a.pos).floor().as_ivec3() == cell) {
            return Err("目标格已有单位".into());
        }
        let gm = &r.vanilla.as_ref().ok_or("缺少生物目录")?.monsters_gm;
        let cost = [(r.find(&rule.item).ok_or("未知召唤费用")?, u32::from(rule.count))];
        let cap = usize::from(rule.limit);
        let (id, name) = if let Some((i, def)) = gm.mod_critters.iter().enumerate().find(|(_, d)| d.entity == uri) {
            let kind = CritterKind::Modded(i as u16);
            if self.wild_critters.iter().filter(|a| a.summoned_by == Some(owner) && a.kind == kind).count() >= cap {
                return Err("本城该单位已达上限".into());
            }
            if !self.settle_mod_cost(owner, &cost, None) { return Err("召唤物资不足".into()); }
            let index = self.spawn_critter(kind, cell);
            self.wild_critters[index].summoned_by = Some(owner);
            if def.attack {
                self.arm_companion(index, owner, DevCreatureConfig {
                    level: 1, hp: def.max_health, power: def.power, armor: def.armor, speed_mult: 1.0, attack_speed: 1.0,
                });
            }
            (self.wild_critters[index].id, &def.display_name)
        } else {
            let def = gm.mod_monsters.iter().find(|d| d.entity == uri).ok_or("缺少召唤模板")?;
            if self.hostiles.iter().filter(|m| m.target_town == Some(owner) && m.template.as_ref() == Some(&def.tuning_key)).count() >= cap {
                return Err("本城该敌对单位已达上限".into());
            }
            let worth = self.players.iter().find(|p| p.player_id == owner).ok_or("找不到召唤城镇")?.net_worth;
            if !self.settle_mod_cost(owner, &cost, None) { return Err("召唤物资不足".into()); }
            let mut m = self.make_hostile(MonsterKind::from_mod_base(&def.base_kind), pos.to_array(), worth, Some(def.tuning_key.clone()));
            let id = m.id;
            m.target_town = Some(owner);
            m.custom_name = Some(def.display_name.clone());
            self.hostiles.push(m);
            (id, &def.display_name)
        };
        self.ledger.mark_dirty();
        Ok((id, 1, format!("已召唤{name}")))
    }
}

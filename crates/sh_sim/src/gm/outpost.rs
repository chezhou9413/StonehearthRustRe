use crate::{GameWorld, HostileUnit};
use serde::{Deserialize, Serialize};
use sh_assets::encounters::Camp;
use sh_assets::vanilla::geomancy::TerrainShape;
use sh_assets::settlement_events::Actor;

//营地的陈设与居民不进入玩家库存；战斗结束时在原营地恢复和平状态。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Outpost {
    pub center: [f32; 3],
    pub pieces: Vec<(String, [f32; 3], f32)>,
    pub residents: Vec<(Actor, [f32; 3])>,
    pub friendly: bool,
}

//只保存覆盖了战斗模板的外观和破门能力。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Appearance {
    pub model: Option<String>,
    pub outfit: Option<String>,
    pub siege: bool,
    pub scale: Option<f32>,
}

//守军和出击队采用同一套人物属性。
pub(super) fn actor_stats(actor: &Actor, h: &mut HostileUnit) -> Appearance {
    h.custom_name = Some(actor.name.clone());
    h.hp = f32::from(actor.health);
    h.max_hp = h.hp;
    h.armor = f32::from(actor.armor);
    h.stats.courage = f32::from(actor.courage);
    h.stats.menace = f32::from(actor.menace);
    h.stats.reward = f32::from(actor.reward);
    Appearance { model: Some(actor.model.clone()), outfit: actor.outfit.clone(), siege: false, scale: Some(0.1) }
}

impl GameWorld {
    //先确认所有来客都能落脚，陈设沿各自的地表高度安放。
    pub(super) fn establish_outpost(&mut self, owner: u8, camp: &Camp, residents: &[Actor], shape: Option<&TerrainShape>) -> bool {
        let seats: Vec<_> = camp.anchors.iter().map(|p| p.map(i32::from)).collect();
        let radius = camp.pieces.iter().flat_map(|p| p.offset).map(|n| u32::from(n.unsigned_abs())).max().unwrap() + 1;
        let Some(center) = self.find_camp_site(owner, camp.spawn_range.map(u32::from), radius, &seats, |world, cell| {
            shape.is_none_or(|s| s.cells().all(|p| {
                let q = cell + p;
                world.terrain.in_bounds(q.x, q.y, q.z) && !world.construction_at(q)
                    && !world.stockpile_lookup.contains_key(&q) && !world.farm_lookup.contains_key(&q)
            }))
        }) else { return false };
        if let Some(shape) = shape {
            let origin = glam::Vec3::from_array(center).floor().as_ivec3();
            let below = self.terrain.get(origin.x, origin.y - 1, origin.z);
            self.cast_landmark(owner, shape, origin, 0, below);
        }
        let ground = |[dx, dz]: [i8; 2]| {
            let (x, z) = (center[0] + f32::from(dx), center[2] + f32::from(dz));
            if shape.is_some() { return [x, center[1], z]; }
            let y = self.terrain.surface_y(x.floor() as i32, z.floor() as i32).map_or(center[1], |v| (v + 1) as f32);
            [x, y, z]
        };
        let pieces = camp.pieces.iter().map(|p| {
            let mut pos = ground(p.offset);
            pos[1] += f32::from(p.height);
            (p.model.clone(), pos, f32::from(p.turns) * std::f32::consts::FRAC_PI_2)
        }).collect();
        let residents = residents.iter().cloned().zip(camp.anchors.iter().copied().map(ground)).collect();
        self.town_mut(owner).story.gm.outpost = Some(Outpost { center, pieces, residents, friendly: true });
        true
    }

    //战斗期间由实际战斗单位接管来客模型，避免一人同时出现在两处。
    pub(super) fn defend_outpost(&mut self, owner: u8, start: usize) {
        let gm = &mut self.towns[owner as usize].story.gm;
        let camp = gm.outpost.as_mut().unwrap();
        camp.friendly = false;
        for (h, (actor, pos)) in self.hostiles.iter_mut().skip(start).zip(&camp.residents) {
            h.pos = *pos;
            h.spawn_pos = *pos;
            h.raiding = false;
            h.guard = Some(crate::combat::Guard { leash: f32::from(actor.leash), leave: None });
            gm.wave_members.insert(h.id, actor_stats(actor, h));
        }
    }
}

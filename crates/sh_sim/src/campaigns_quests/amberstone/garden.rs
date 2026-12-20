use sh_assets::i18n as lang;
use glam::IVec3;
use crate::HarvestKind;
use super::{BulletinKind, GameWorld, HOODED};

//营地布局沿地面两个轴展开，所有植物都按各自的朝向落地。
impl GameWorld {
    //先寻找能容纳整片植物的空地，再加入采集、寻路和场景索引。
    pub(super) fn plant_clan_garden(&mut self, owner: u8, sugar: bool) {
        let (name, kind, scale) = if sugar {
            ("01_strange_trading_reward_b", HarvestKind::Sugarbell, 0.15)
        } else {
            ("01_strange_trading_reward_a", HarvestKind::GiftBerry, 0.16)
        };
        let Some(info) = self.clan_encounter(name).and_then(|e| e.get("create_camp_info")) else {
            log::error!("{}", lang::trf("sim.campaigns_quests.lack_definition_amberstone_plantation_area", &[format_args!("{name}")]));
            return;
        };
        let Some(pieces) = info["pieces"].as_object() else { return };
        let offsets: Vec<_> = pieces.values().map(|p| {
            let x = p["position"]["x"].as_i64().unwrap_or_default() as i32;
            let z = p["position"]["y"].as_i64().unwrap_or_default() as i32;
            let yaw = (p["rotation"].as_f64().unwrap_or_default() as f32).to_radians();
            (x, z, yaw)
        }).collect();
        let range = &info["spawn_range"];
        let start = range["min"].as_i64().unwrap_or_default() as i32;
        let end = range["max"].as_i64().unwrap_or_default() as i32;
        let first = self.next_rand_f32() * std::f32::consts::TAU;
        let radius = (self.next_rand_u32() % (end - start + 1) as u32) as i32;
        let mut cells = Vec::with_capacity(offsets.len());
        let home = self.player_camp(owner);
        for step in (0..=end - start).step_by(5) {
            let distance = (start + (radius + step) % (end - start + 1)) as f32;
            for i in 0..64 {
                let angle = first + i as f32 * std::f32::consts::TAU / 64.0;
                let x = (home.x + distance * angle.cos()) as i32;
                let z = (home.z + distance * angle.sin()) as i32;
                cells.clear();
                for &(dx, dz, yaw) in &offsets {
                    let (tx, tz) = (x + dx, z + dz);
                    let Some(y) = self.terrain.surface_y(tx, tz) else { break };
                    let cell = IVec3::new(tx, y + 1, tz);
                    if !self.terrain.is_dry_ground(tx, tz) || !self.terrain.is_walkable(tx, y + 1, tz)
                        || !self.harvest_site_free(kind, cell) { break; }
                    cells.push((cell, yaw));
                }
                if cells.len() != offsets.len() { continue; }
                let focus = cells[cells.len() / 2].0.as_vec3().to_array();
                for &(cell, yaw) in &cells { self.try_spawn_harvest_node(kind, cell, yaw, scale); }
                self.clan_message(owner, BulletinKind::Info, "i18n(sim.campaigns_quests.gift_hood)",
                    &lang::message("sim.campaigns_quests.travelers_planted_them_outside_city", &[format_args!("{}", cells.len()), format_args!("{}", kind.label())]),
                    HOODED, None, Vec::new(), Some(focus));
                return;
            }
        }
        self.clan_note(owner, "i18n(sim.campaigns_quests.out_city_planting_blocked)", "i18n(sim.campaigns_quests.travelers_t_find_dry_space)", HOODED);
    }
}

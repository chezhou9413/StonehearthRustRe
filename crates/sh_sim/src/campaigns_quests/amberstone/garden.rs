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
        let number = |n: &serde_json::Value| n.as_u64().and_then(|v| u16::try_from(v).ok()).map(u32::from);
        let (Some(start), Some(end), Some(radius)) = (number(&range["min"]), number(&range["max"]), number(&info["radius"])) else {
            log::error!("{}", lang::trf("sim.campaigns_quests.lack_definition_amberstone_plantation_area", &[format_args!("{name}")]));
            return;
        };
        let points: Vec<_> = offsets.iter().map(|&(x, z, _)| [x, z]).collect();
        let site = self.find_camp_site(owner, [start, end], radius, &points, |world, origin| {
            points.iter().all(|&[x, z]| world.harvest_site_free(kind, origin + IVec3::new(x, 0, z)))
        });
        if let Some(focus) = site {
            let origin = glam::Vec3::from_array(focus).floor().as_ivec3();
            let mut planted = 0;
            for (x, z, yaw) in offsets {
                if self.try_spawn_harvest_node(kind, origin + IVec3::new(x, 0, z), yaw, scale) { planted += 1; }
            }
            if planted > 0 {
                self.clan_message(owner, BulletinKind::Info, "i18n(sim.campaigns_quests.gift_hood)",
                    &lang::message("sim.campaigns_quests.travelers_planted_them_outside_city", &[format_args!("{planted}"), format_args!("{}", kind.label())]),
                    HOODED, None, Vec::new(), Some(focus));
                return;
            }
        }
        self.clan_note(owner, "i18n(sim.campaigns_quests.out_city_planting_blocked)", "i18n(sim.campaigns_quests.travelers_t_find_dry_space)", HOODED);
    }
}

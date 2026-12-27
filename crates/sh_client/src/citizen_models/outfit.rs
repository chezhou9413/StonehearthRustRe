use sh_assets::{AssetDatabase, i18n as lang, qb::QbModel};
use sh_sim::{CitizenRace, OutfitStyle};

use super::equipment;

//场景与头像共用清单内的分层服装，商人可以自带指定的衣帽组合。
pub(crate) fn layers<'a>(assets: &'a AssetDatabase, style: OutfitStyle, race: CitizenRace, female: bool,
    trader: Option<&'a [String]>) -> Result<&'a [String], String> {
    let uri = match trader {
        Some([]) => "stonehearth:outfits:trader_outfit",
        Some(parts) => return Ok(parts),
        None => match style {
            OutfitStyle::JobDefault => "stonehearth:worker:outfit",
            OutfitStyle::Winter => "stonehearth:worker:outfit:winter",
            OutfitStyle::Northern => "northern_alliance:worker:outfit:winter",
            OutfitStyle::Fine => "stonehearth:worker:outfit:2",
            OutfitStyle::RayyaDesert => "rayyas_children:worker:outfit",
            OutfitStyle::RayyaGold => "rayyas_children:decoration:exotic_trade:outfit_worker_goldthread",
            OutfitStyle::ArmorCloth => "stonehearth:armor:cloth_padded_vest",
            OutfitStyle::ArmorLeather => "stonehearth:armor:leather_vest",
            OutfitStyle::ArmorIron => "stonehearth:armor:iron_mail",
            OutfitStyle::ArmorSteel => "stonehearth:armor:steel_mail",
        },
    };
    assets.resources.find(uri)
        .and_then(|id| assets.resources.get(id).meta.equipment.as_ref())
        .map(|gear| equipment::layers(&gear.models, race, female))
        .filter(|parts| !parts.is_empty())
        .ok_or_else(|| lang::trf("client.citizen_models.missing_outfit", &[format_args!("{uri}")]))
}

//服饰缺件时报告实际文件，避免套上另一套工装掩盖资源问题。
pub(super) fn load(assets: &AssetDatabase, path: &str) -> Result<QbModel, String> {
    assets.load_qb(path).map_err(|e| lang::trf("client.citizen_models.loading_professional_clothing_failed",
        &[format_args!("{path}"), format_args!("{e}")]))
}

//原生哥布林的背心与护甲直接绑定专用骨架。
pub(super) fn goblin_vest(style: OutfitStyle) -> Option<&'static str> {
    match style {
        OutfitStyle::JobDefault => Some("stonehearth/entities/monsters/goblins/goblin/goblin_armor_vest.qb"),
        OutfitStyle::ArmorLeather => Some("stonehearth/entities/monsters/goblins/goblin/goblin_armor_leather.qb"),
        OutfitStyle::ArmorIron => Some("stonehearth/entities/monsters/goblins/goblin/goblin_armor_breastplate.qb"),
        _ => None,
    }
}

//兔人的两款身体按毛色编号交替使用。
pub(crate) fn rabbit(variant: usize, female: bool) -> (String, &'static str) {
    const FUR: [&str; 4] = [
        "stonehearth/data/materials/material_maps/rabbit_biped_fur_brown_material_map.json",
        "stonehearth/data/materials/material_maps/rabbit_biped_fur_cream_material_map.json",
        "stonehearth/data/materials/material_maps/rabbit_biped_fur_gray_material_map.json",
        "stonehearth/data/materials/material_maps/rabbit_biped_fur_pink2_material_map.json",
    ];
    let gender = if female { "female" } else { "male" };
    let body = if variant & 1 == 0 { "body.qb" } else { "body_2.qb" };
    (format!("stonehearth/entities/rabbit_biped/{gender}/{body}"), FUR[variant % FUR.len()])
}

//兽人的身体和头部使用同一性别的模型。
pub(crate) fn orc(female: bool) -> (&'static str, &'static str) {
    if female {
        ("stonehearth/entities/monsters/orcs/orc/female/orc_female_body.qb",
         "stonehearth/entities/monsters/orcs/orc/female/orc_female_head.qb")
    } else {
        ("stonehearth/entities/monsters/orcs/orc/male/orc_male_body.qb",
         "stonehearth/entities/monsters/orcs/orc/male/orc_male_head.qb")
    }
}

//普通哥布林和沙漠哥布林按外观编号区分。
pub(crate) fn goblin(variant: usize) -> &'static str {
    if variant & 1 == 0 { "stonehearth/entities/monsters/goblins/goblin/goblin_body.qb" }
    else { "stonehearth/entities/monsters/goblins/goblin/goblin_desert/goblin_body_desert.qb" }
}

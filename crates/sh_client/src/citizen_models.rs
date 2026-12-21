use sh_assets::i18n as lang;
use std::collections::{HashMap, HashSet};

use sh_assets::AssetDatabase;
use sh_assets::qb::{QbMatrix, QbModel};
use sh_assets::rig::{RigSkeleton, normalize_bone_name};
use sh_sim::{Citizen, CitizenRace, GameWorld, GearSlot, HumanAppearanceSpec, JobId, OutfitStyle};

use crate::model_cache::{BodyMeshes, CitizenRigKind, CitizenTemplate};

mod equipment;
pub(crate) use equipment::{equipment_parts, weapons_drawn, work_parts};

//护甲改变身体网格，头饰仅在遮挡发型时影响身体模板，手持物不占用新模板。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CitizenVisualKey {
    pub race: CitizenRace,
    pub child: bool,
    pub goblin_profile: Option<u8>,
    pub is_female: bool,
    pub variant: u8,
    pub golem: Option<sh_sim::ResourceId>,
    pub human_spec: Option<HumanAppearanceSpec>,
    pub hair_dye: Option<(u16, u8)>,
    pub symptom: Option<usize>,
    pub epic_beard: bool,
    pub job: JobId,
    pub outfit: OutfitStyle,
    pub kingdom: u8,
    pub armor: Option<sh_sim::ResourceId>,
    pub boots: Option<sh_sim::ResourceId>,
    pub covered_hair: bool,
}

impl CitizenVisualKey {
    //模型缓存按实体定义区分魔像，奖励版可以使用独立外观。
    pub fn from_citizen(world: &GameWorld, c: &Citizen) -> Self {
        let spec = HumanAppearanceSpec::decode(c.appearance_id);
        let is_female = spec.is_female;
        let goblin_profile = if c.race == CitizenRace::Goblin {
            world.birth_kingdom(c)
                .filter(|&i| world.resources.vanilla.as_ref().unwrap().kingdoms[i as usize].goblin_models.is_some())
        } else { None };
        let (variant, human_spec) = match c.race {
            CitizenRace::Custom(i) => {
                let n = world.resources.vanilla.as_ref().unwrap().races.defs[i as usize].bodies.len();
                ((spec.hair_style as usize % n) as u8, None)
            }
            CitizenRace::Human => (0, Some(spec)),
            CitizenRace::Rabbit => ((c.appearance_id % 4) as u8, None),
            CitizenRace::Orc => ((c.appearance_id % 2) as u8, None),
            CitizenRace::Goblin if goblin_profile.is_some() => {
                let style = if c.appearance_id & HumanAppearanceSpec::CUSTOM_FLAG != 0 { c.appearance_id as u8 } else { c.id as u8 };
                (style, None)
            }
            CitizenRace::Goblin => ((c.appearance_id % 2) as u8, None),
            CitizenRace::Construct => ((c.appearance_id % 3) as u8, None),
        };
        Self {
            race: c.race,
            child: world.is_child(c),
            goblin_profile,
            golem: c.golem.map(|item| item.kind),
            is_female,
            variant,
            human_spec,
            symptom: c.condition_appearance(&world.resources),
            hair_dye: c.buffs.guest_effects(&world.resources).find_map(|(id, variant, e)|
                matches!(e, sh_assets::encounters::GuestEffectKind::HairDye { .. }).then_some((id, variant))),
            epic_beard: c.race == CitizenRace::Human && !is_female && c.has_trait_uri("stonehearth:traits:magnificent_beard"),
            job: c.job,
            outfit: c.outfit_style,
            kingdom: if c.job == JobId::Worker { 0 } else { world.player_kingdom(c.owner) as u8 },
            armor: c.gear.slot(GearSlot::Torso).map(|it| it.resource),
            boots: c.gear.slot(GearSlot::Boots).map(|it| it.resource),
            covered_hair: (matches!(c.race, CitizenRace::Human | CitizenRace::Custom(_)) || goblin_profile.is_some())
                && equipment::models_for(world, c, GearSlot::Helmet).is_some_and(|m| m.covers_hair),
        }
    }
}

//规范化服装/异族体素的骨骼名（剥离如 torso_140 数字后缀，并将耳/眉/帽/尾挂到对应父骨）
pub fn map_citizen_bone_name(raw: &str) -> String {
    let base = strip_numeric_suffix(raw);
    let norm = normalize_bone_name(base);
    match norm {
        "hat" | "helmet" | "hood" | "rightEar" | "leftEar" | "eyeBrowR" | "eyeBrowL" | "jaw"
        | "beard" | "mustache" | "hair" => "head".to_string(),
        "tail" => "pelvis".to_string(),
        "chest" => "torso".to_string(),
        other => other.to_string(),
    }
}

fn strip_numeric_suffix(name: &str) -> &str {
    if let Some((head, tail)) = name.rsplit_once('_')
        && !tail.is_empty()
        && tail.bytes().all(|b| b.is_ascii_digit())
    {
        return head;
    }
    name
}

//按种族、性别、职业与装束风格优先选择最契合的 .qb 服装候选表
fn outfit_qb_candidates(key: CitizenVisualKey) -> Vec<String> {
    let mut list = Vec::with_capacity(6);
    let f = key.is_female;
    let r = key.race;

    match key.outfit {
        OutfitStyle::JobDefault => {
            if key.job == JobId::Worker {
                match (r, f) {
                    (CitizenRace::Rabbit, true) => {
                        list.push("stonehearth/jobs/worker/worker_outfit/worker_outfit_rabbit_female.qb".into());
                    }
                    (CitizenRace::Rabbit, false) => {
                        list.push("stonehearth/jobs/worker/worker_outfit/worker_outfit_rabbit_male.qb".into());
                    }
                    (CitizenRace::Orc, true) => {
                        list.push("stonehearth/jobs/worker/worker_outfit/worker_outfit_orc_female.qb".into());
                    }
                    (CitizenRace::Orc, false) => {
                        list.push("stonehearth/jobs/worker/worker_outfit/worker_outfit_orc_male.qb".into());
                    }
                    (CitizenRace::Goblin, _) => {
                        list.push("stonehearth/entities/monsters/goblins/goblin/goblin_armor_vest.qb".into());
                    }
                    (CitizenRace::Human, true) => {
                        list.push("stonehearth/jobs/worker/worker_outfit/worker_outfit_female.qb".into());
                    }
                    (CitizenRace::Human, false) | (CitizenRace::Custom(_), _) | (CitizenRace::Construct, _) => {}
                }
                list.push("stonehearth/jobs/worker/worker_outfit/worker_outfit.qb".into());
            } else {
                let base = key.job.outfit_qb_path();
                let stem = base.trim_end_matches(".qb");
                match r {
                    CitizenRace::Rabbit => {
                        list.push(format!("{stem}_rabbit.qb"));
                    }
                    CitizenRace::Orc => {
                        list.push(format!("{stem}_orc_{}.qb", if f { "female" } else { "male" }));
                    }
                    _ => {}
                }
                if f {
                    list.push(format!("{stem}_female.qb"));
                }
                list.push(base.to_string());
            }
        }
        OutfitStyle::Winter => {
            match (r, f) {
                (CitizenRace::Rabbit, true) => list.push("stonehearth/jobs/worker/winter_worker_outfit/winter_worker_outfit_rabbit_female.qb".into()),
                (CitizenRace::Rabbit, false) => list.push("stonehearth/jobs/worker/winter_worker_outfit/winter_worker_outfit_rabbit_male.qb".into()),
                (CitizenRace::Orc, true) => list.push("stonehearth/jobs/worker/winter_worker_outfit/winter_worker_outfit_orc_female.qb".into()),
                (CitizenRace::Orc, false) => list.push("stonehearth/jobs/worker/winter_worker_outfit/winter_worker_outfit_orc_male.qb".into()),
                (_, true) => list.push("stonehearth/jobs/worker/winter_worker_outfit/winter_worker_outfit_female.qb".into()),
                _ => {}
            }
            list.push("stonehearth/jobs/worker/winter_worker_outfit/winter_worker_outfit.qb".into());
        }
        OutfitStyle::Fine => {
            match (r, f) {
                (CitizenRace::Rabbit, true) => list.push("stonehearth/jobs/worker/worker_outfit_2/worker_outfit_2_rabbit_female.qb".into()),
                (CitizenRace::Rabbit, false) => list.push("stonehearth/jobs/worker/worker_outfit_2/worker_outfit_2_rabbit_male.qb".into()),
                (CitizenRace::Orc, true) => list.push("stonehearth/jobs/worker/worker_outfit_2/worker_outfit_2_orc_female.qb".into()),
                (CitizenRace::Orc, false) => list.push("stonehearth/jobs/worker/worker_outfit_2/worker_outfit_2_orc_male.qb".into()),
                (_, true) => list.push("stonehearth/jobs/worker/worker_outfit_2/worker_outfit_2_female.qb".into()),
                _ => {}
            }
            list.push("stonehearth/jobs/worker/worker_outfit_2/worker_outfit_2.qb".into());
        }
        OutfitStyle::RayyaDesert => {
            if f {
                list.push("rayyas_children/jobs/worker/worker_outfit/worker_outfit_female.qb".into());
            }
            list.push("rayyas_children/jobs/worker/worker_outfit/worker_outfit.qb".into());
        }
        OutfitStyle::RayyaGold => {
            let p = "rayyas_children/entities/decoration/exotic_trade_monument/outfit_worker_goldthread/outfit_worker_goldthread";
            match (r, f) {
                (CitizenRace::Rabbit, true) => list.push(format!("{p}_rabbit_female.qb")),
                (CitizenRace::Rabbit, false) => list.push(format!("{p}_rabbit.qb")),
                (CitizenRace::Orc, true) => list.push(format!("{p}_female_orc.qb")),
                (CitizenRace::Orc, false) => list.push(format!("{p}_orc.qb")),
                (_, true) => list.push(format!("{p}_female.qb")),
                _ => {}
            }
            list.push(format!("{p}.qb"));
        }
        OutfitStyle::Northern => {
            if f {
                list.push("northern_alliance/jobs/worker/winter_worker_outfit/winter_worker_outfit_female.qb".into());
            }
            list.push("northern_alliance/jobs/worker/winter_worker_outfit/winter_worker_outfit.qb".into());
        }
        OutfitStyle::ArmorCloth => {
            if r == CitizenRace::Orc {
                list.push(format!("stonehearth/entities/armor/cloth_padded_vest/cloth_padded_vest_orc_{}.qb", if f { "female" } else { "male" }));
            }
            if f {
                list.push("stonehearth/entities/armor/cloth_padded_vest/cloth_padded_vest_female.qb".into());
            }
            list.push("stonehearth/entities/armor/cloth_padded_vest/cloth_padded_vest.qb".into());
        }
        OutfitStyle::ArmorLeather => {
            if r == CitizenRace::Orc {
                list.push(format!("stonehearth/entities/armor/leather_vest/leather_vest_orc_{}.qb", if f { "female" } else { "male" }));
            } else if r == CitizenRace::Goblin {
                list.push("stonehearth/entities/monsters/goblins/goblin/goblin_armor_leather.qb".into());
            }
            if f {
                list.push("stonehearth/entities/armor/leather_vest/leather_vest_female.qb".into());
            }
            list.push("stonehearth/entities/armor/leather_vest/leather_vest.qb".into());
        }
        OutfitStyle::ArmorIron => {
            if r == CitizenRace::Orc {
                list.push(format!("stonehearth/entities/armor/iron_mail/iron_mail_orc_{}.qb", if f { "female" } else { "male" }));
            } else if r == CitizenRace::Goblin {
                list.push("stonehearth/entities/monsters/goblins/goblin/goblin_armor_breastplate.qb".into());
            }
            if f {
                list.push("stonehearth/entities/armor/iron_mail/iron_mail_female.qb".into());
            }
            list.push("stonehearth/entities/armor/iron_mail/iron_mail.qb".into());
        }
        OutfitStyle::ArmorSteel => {
            if f {
                list.push("stonehearth/entities/armor/steel_mail/steel_mail_female.qb".into());
            }
            list.push("stonehearth/entities/armor/steel_mail/steel_mail.qb".into());
        }
    }
    list.push("stonehearth/jobs/worker/worker_outfit/worker_outfit.qb".into());
    list
}

fn load_first_qb(assets: &AssetDatabase, candidates: &[String]) -> Option<QbModel> {
    for path in candidates {
        if let Ok(m) = assets.load_qb(path) {
            return Some(m);
        }
    }
    None
}

//魔像的胸、颌和六足各有自己的骨点，直接按对应骨架绑定。
fn build_golem_template(
    device: &wgpu::Device,
    assets: &AssetDatabase,
    rig: &RigSkeleton,
    rig_kind: CitizenRigKind,
    key: CitizenVisualKey,
    meshes: &mut BodyMeshes,
) -> Result<CitizenTemplate, String> {
    let item = assets.resources.get(key.golem.ok_or(lang::tr("client.citizen_models.stone_assistant_doesn_t_have"))?);
    let path = item.meta.furniture.as_ref().ok_or_else(|| lang::trf("client.citizen_models.lack_deployment_model", &[format_args!("{}", item.uri)]))?.placed_qb.as_str();
    let model = assets.load_qb(path).map_err(|e| lang::trf("client.citizen_models.loading_magic_image_model_failed", &[format_args!("{path}"), format_args!("{e}")]))?;
    let mut grouped: HashMap<String, Vec<QbMatrix>> = HashMap::new();
    for m in model.matrices {
        let bone = normalize_bone_name(strip_numeric_suffix(&m.name)).to_owned();
        grouped.entry(bone).or_default().push(m);
    }
    let parts = meshes.bind(device, rig, grouped);
    Ok(CitizenTemplate { rig_kind, render_scale: item.scale, parts })
}

//为各套外形烘焙可共享的 GPU 骨骼部件模板
pub fn build_citizen_variant(
    device: &wgpu::Device,
    assets: &AssetDatabase,
    rig: &RigSkeleton,
    rig_kind: CitizenRigKind,
    key: CitizenVisualKey,
    meshes: &mut BodyMeshes,
) -> Result<CitizenTemplate, String> {
    let mut grouped: HashMap<String, Vec<QbMatrix>> = HashMap::new();
    let push_mat = |map: &mut HashMap<String, Vec<QbMatrix>>, m: QbMatrix| {
        let bone = map_citizen_bone_name(&m.name);
        map.entry(bone).or_default().push(m);
    };

    //护甲模型含独立的手指、肩膀和脚部矩阵，按职业服装的方式逐骨骼合并。
    let job = key.job.catalog_alias(&assets.vanilla.jobs);
    let clothes = if let Some(id) = key.armor {
        assets.resources.get(id).meta.equipment.as_ref().map(|e| &e.models)
    } else if key.outfit == OutfitStyle::JobDefault && key.job != JobId::Worker {
        assets.vanilla.jobs.get(key.kingdom, job)
            .and_then(|job| job.military_gear.iter().find(|piece| piece.slot == "torso"))
            .map(|piece| &piece.models)
    } else { None };
    let goblin = key.goblin_profile.and_then(|i| assets.vanilla.kingdoms[i as usize].goblin_models.as_ref());
    let custom = match key.race {
        CitizenRace::Custom(i) => Some(&assets.vanilla.races.defs[i as usize]),
        _ => None,
    };
    //自定义种族只覆盖明确指定的职业，其他职业沿用装备表和职业制服。
    let costume = custom.and_then(|d| d.outfits.get(job)).or_else(|| {
        goblin.map(|g| g.outfits.get(job).unwrap_or(&g.outfits["stonehearth:jobs:worker"]))
    });
    let mut outfit_opt = if key.child { None } else if let Some(outfit) = costume.filter(|_| key.armor.is_none()) {
        let path = if key.is_female { outfit.female.as_ref().unwrap_or(&outfit.body) } else { &outfit.body };
        Some(assets.load_qb(path).map_err(|e| lang::trf("client.citizen_models.loading_professional_clothing_failed", &[format_args!("{path}"), format_args!("{e}")]))?)
    } else if let Some(path) = clothes.and_then(|m| equipment::variant(m, key.race, key.is_female)) {
        Some(assets.load_qb(path).map_err(|e| lang::trf("client.citizen_models.loading_professional_clothing_failed", &[format_args!("{path}"), format_args!("{e}")]))?)
    } else if key.race != CitizenRace::Construct {
        load_first_qb(assets, &outfit_qb_candidates(key))
    } else { None };
    //鞋子由左右脚的独立矩阵组成，合入衣物后随步态分别移动。
    let boots = if let Some(id) = key.boots {
        assets.resources.get(id).meta.equipment.as_ref().map(|eq| &eq.models)
    } else {
        assets.vanilla.jobs.get(key.kingdom, job)
            .and_then(|d| d.military_gear.iter().find(|item| item.slot == "boots")).map(|item| &item.models)
    };
    if !key.child && let Some(path) = boots.and_then(|m| equipment::variant(m, key.race, key.is_female)) {
        let shoes = assets.load_qb(path).map_err(|e| format!("{path} {e}"))?;
        if let Some(outfit) = &mut outfit_opt {
            outfit.matrices.retain(|m| !shoes.matrices.iter().any(|s| s.name == m.name));
            outfit.matrices.extend(shoes.matrices);
        } else { outfit_opt = Some(shoes); }
    }
    let mut outfit_bones: HashSet<String> = HashSet::new();
    let appearance = key.symptom.and_then(|id| assets.resources.sleep_rules().health.special.as_ref()?.conditions[id].appearance.as_ref());

    match key.race {
        CitizenRace::Construct => return build_golem_template(device, assets, rig, rig_kind, key, meshes),
        CitizenRace::Human => {
            let spec = key
                .human_spec
                .unwrap_or_else(|| HumanAppearanceSpec::decode(key.variant as usize));
            let colors = if let Some(a) = appearance {
                a.human.each_ref().map(String::as_str)
            } else {
                let hair = match key.hair_dye {
                    Some((id, variant)) => {
                        let sh_assets::encounters::GuestEffectKind::HairDye { colors } =
                            &assets.resources.encounters.guest_effects[id as usize].effect else { unreachable!() };
                        colors[variant as usize].as_str()
                    }
                    None => spec.hair_material_path(),
                };
                [hair, spec.skin_material_path(), spec.eyes_material_path()]
            };
            let remap = assets.build_color_remap("stonehearth:color_map:human", &colors).ok();
            if let Some(ref mut of) = outfit_opt {
                if let Some(ref r) = remap {
                    r.apply_to_model(of);
                }
                for m in &of.matrices {
                    outfit_bones.insert(map_citizen_bone_name(&m.name));
                }
            }
            let gdir = if spec.is_female { "female" } else { "male" };
            let mut body = assets
                .load_qb(&format!("stonehearth/entities/humans/{gdir}/body.qb"))
                .map_err(|e| lang::trf("client.citizen_models.loading_human_body_failed", &[format_args!("{e}")]))?;
            let mut head = assets
                .load_qb(&format!("stonehearth/entities/humans/{gdir}/head.qb"))
                .map_err(|e| lang::trf("client.citizen_models.failed_load_human_head", &[format_args!("{e}")]))?;
            let mut eyes = assets
                .load_qb(&format!("stonehearth/entities/humans/{gdir}/eyes.qb"))
                .map_err(|e| lang::trf("client.citizen_models.failed_load_human_eyes", &[format_args!("{e}")]))?;
            //职业服装也可能自带帽子，按实际穿戴的模型决定是否显示发型。
            let has_hat = outfit_opt.as_ref().is_some_and(|outfit| outfit.matrices.iter().any(|m| m.name == "hat"));
            let mut hair = if key.covered_hair || has_hat { None } else {
                spec.hair_model_path().and_then(|p| assets.load_qb(p).ok())
            };
            //华丽胡须取代普通胡型，沿用该居民的发色映射。
            let mut face_hair = if key.epic_beard {
                Some(assets.load_qb("stonehearth/entities/humans/male/beard_epic.qb")
                    .map_err(|e| lang::trf("client.citizen_models.loading_gorgeous_beard_failed", &[format_args!("{e}")]))?)
            } else {
                spec.face_hair_model_path().and_then(|p| assets.load_qb(p).ok())
            };
            if let Some(ref r) = remap {
                r.apply_to_model(&mut body);
                r.apply_to_model(&mut head);
                r.apply_to_model(&mut eyes);
                if let Some(ref mut h) = hair {
                    r.apply_to_model(h);
                }
                if let Some(ref mut fh) = face_hair {
                    r.apply_to_model(fh);
                }
            }
            if let Some(of) = outfit_opt {
                for m in of.matrices {
                    push_mat(&mut grouped, m);
                }
            }
            for m in body.matrices {
                let b = map_citizen_bone_name(&m.name);
                if !outfit_bones.contains(&b) {
                    push_mat(&mut grouped, m);
                }
            }
            for m in head.matrices { push_mat(&mut grouped, m); }
            for m in eyes.matrices { push_mat(&mut grouped, m); }
            if let Some(h) = hair {
                for m in h.matrices { push_mat(&mut grouped, m); }
            }
            if let Some(fh) = face_hair {
                for m in fh.matrices {
                    grouped.entry("head".to_string()).or_default().push(m);
                }
            }
        }
        CitizenRace::Custom(i) => {
            let def = &assets.vanilla.races.defs[i as usize];
            let body = assets.load_qb(&def.bodies[key.variant as usize]).map_err(|e| e.to_string())?;
            if let Some(of) = outfit_opt {
                for m in of.matrices {
                    outfit_bones.insert(map_citizen_bone_name(&m.name));
                    push_mat(&mut grouped, m);
                }
            }
            if !key.covered_hair && let Some(path) = costume.and_then(|o| o.helmet.as_ref()) {
                for m in assets.load_qb(path).map_err(|e| e.to_string())?.matrices { push_mat(&mut grouped, m); }
            }
            for m in body.matrices {
                let bone = map_citizen_bone_name(&m.name);
                if matches!(m.name.as_str(), "leftEar" | "rightEar" | "tail" | "tailTip") {
                    grouped.entry(m.name.clone()).or_default().push(m);
                } else if bone == "head" || !outfit_bones.contains(&bone) {
                    push_mat(&mut grouped, m);
                }
            }
        }
        CitizenRace::Rabbit => {
            const FUR_MAPS: [&str; 4] = [
                "stonehearth/data/materials/material_maps/rabbit_biped_fur_brown_material_map.json",
                "stonehearth/data/materials/material_maps/rabbit_biped_fur_cream_material_map.json",
                "stonehearth/data/materials/material_maps/rabbit_biped_fur_gray_material_map.json",
                "stonehearth/data/materials/material_maps/rabbit_biped_fur_pink2_material_map.json",
            ];
            let fur = appearance.map_or(FUR_MAPS[key.variant as usize % FUR_MAPS.len()], |a| a.rabbit.as_str());
            let remap = assets
                .build_color_remap("stonehearth:color_map:rabbit_biped:skin", &[fur])
                .ok();
            let gdir = if key.is_female { "female" } else { "male" };
            let bfile = if (key.variant & 1) == 0 { "body.qb" } else { "body_2.qb" };
            let mut body = assets
                .load_qb(&format!("stonehearth/entities/rabbit_biped/{gdir}/{bfile}"))
                .map_err(|e| lang::trf("client.citizen_models.loading_rabbit_s_body_failed", &[format_args!("{e}")]))?;
            if let Some(ref r) = remap {
                r.apply_to_model(&mut body);
            }
            if let Some(of) = outfit_opt {
                for m in &of.matrices {
                    outfit_bones.insert(map_citizen_bone_name(&m.name));
                }
                for m in of.matrices {
                    push_mat(&mut grouped, m);
                }
            }
            for m in body.matrices {
                let b = map_citizen_bone_name(&m.name);
                if !outfit_bones.contains(&b) || b == "head" || b == "pelvis" && m.name == "tail" {
                    push_mat(&mut grouped, m);
                }
            }
        }
        CitizenRace::Orc => {
            let (body_p, head_p) = if key.is_female {
                (
                    "stonehearth/entities/monsters/orcs/orc/female/orc_female_body.qb",
                    "stonehearth/entities/monsters/orcs/orc/female/orc_female_head.qb",
                )
            } else {
                (
                    "stonehearth/entities/monsters/orcs/orc/male/orc_male_body.qb",
                    "stonehearth/entities/monsters/orcs/orc/male/orc_male_head.qb",
                )
            };
            let mut body = assets.load_qb(body_p).map_err(|e| lang::trf("client.citizen_models.loading_orc_body_failed", &[format_args!("{e}")]))?;
            let mut head = assets.load_qb(head_p).map_err(|e| lang::trf("client.citizen_models.loading_head_orc_failed", &[format_args!("{e}")]))?;
            if let Some(a) = appearance {
                let map = assets.build_color_remap("stonehearth_ace:color_map:orc", &[&a.orc]).map_err(|e| e.to_string())?;
                map.apply_to_model(&mut body);
                map.apply_to_model(&mut head);
                if let Some(of) = &mut outfit_opt { map.apply_to_model(of); }
            }
            if let Some(of) = outfit_opt {
                for m in &of.matrices {
                    outfit_bones.insert(map_citizen_bone_name(&m.name));
                }
                for m in of.matrices {
                    push_mat(&mut grouped, m);
                }
            }
            for m in body.matrices {
                let b = map_citizen_bone_name(&m.name);
                if !outfit_bones.contains(&b) {
                    push_mat(&mut grouped, m);
                }
            }
            for m in head.matrices {
                push_mat(&mut grouped, m);
            }
        }
        CitizenRace::Goblin => {
            let body_p = if key.child {
                assets.vanilla.kingdoms[key.goblin_profile.unwrap() as usize].nursery.as_ref().unwrap().child.as_str()
            } else if let Some(g) = goblin { g.body.as_str() } else if (key.variant & 1) == 0 {
                "stonehearth/entities/monsters/goblins/goblin/goblin_body.qb"
            } else {
                "stonehearth/entities/monsters/goblins/goblin/goblin_desert/goblin_body_desert.qb"
            };
            let body = assets.load_qb(body_p).map_err(|e| lang::trf("client.citizen_models.loading_goblin_body_failed", &[format_args!("{e}")]))?;
            if let Some(g) = goblin.filter(|_| !key.child) {
                let style = key.variant as usize;
                let hair = &g.hair[style % g.hair.len()];
                let tattoo = &g.tattoos[(style / g.hair.len()) % g.tattoos.len()];
                let hat = costume.and_then(|o| o.helmet.as_ref()).unwrap_or(hair);
                for part in std::iter::once(tattoo).chain((!key.covered_hair).then_some(hat)) {
                    let model = assets.load_qb(part).map_err(|e| lang::trf("client.citizen_models.load_goblin_accessories_failed", &[format_args!("{part}"), format_args!("{e}")]))?;
                    for m in model.matrices { push_mat(&mut grouped, m); }
                }
            }
            if let Some(of) = outfit_opt {
                for m in &of.matrices {
                    outfit_bones.insert(map_citizen_bone_name(&m.name));
                }
                for m in of.matrices {
                    push_mat(&mut grouped, m);
                }
            }
            for m in body.matrices {
                let b = map_citizen_bone_name(&m.name);
                if !outfit_bones.contains(&b) || b == "head" {
                    push_mat(&mut grouped, m);
                }
            }
        }
    }

    let parts = meshes.bind(device, rig, grouped);
    Ok(CitizenTemplate { rig_kind, render_scale: custom.map_or(1.0, |d| d.scale) * if key.child { 0.08 } else { 0.1 }, parts })
}

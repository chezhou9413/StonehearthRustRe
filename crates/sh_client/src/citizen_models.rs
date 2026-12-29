use sh_assets::i18n as lang;
use std::collections::{HashMap, HashSet};

use sh_assets::AssetDatabase;
use sh_assets::qb::{QbMatrix, QbModel};
use sh_assets::rig::{RigSkeleton, normalize_bone_name};
use sh_sim::{Citizen, CitizenRace, GameWorld, GearSlot, HumanAppearanceSpec, JobId, OutfitStyle};

use crate::model_cache::{BodyMeshes, CitizenRigKind, CitizenTemplate};

mod equipment;
pub(crate) mod outfit;
pub(crate) use equipment::{equipment_parts, weapons_drawn, work_parts};

//只去掉两层实际重叠的体素，保留耳罩、花环和发丝之间的空隙。
fn mask_overlap(skin: &mut QbMatrix, hair: &QbMatrix) {
    let start = skin.pos.max(hair.pos);
    let end = (skin.pos + glam::UVec3::from_array(skin.size).as_ivec3())
        .min(hair.pos + glam::UVec3::from_array(hair.size).as_ivec3());
    for z in start.z..end.z {
        for y in start.y..end.y {
            for x in start.x..end.x {
                let p = glam::IVec3::new(x, y, z);
                let h = (p - hair.pos).as_uvec3();
                if hair.get(h.x, h.y, h.z)[3] == 0 { continue; }
                let s = (p - skin.pos).as_uvec3();
                let index = s.x + skin.size[0] * (s.y + skin.size[1] * s.z);
                skin.voxels[index as usize] = [0; 4];
            }
        }
    }
}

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
    //开局缓存与来客均使用居民的基础外观，不携带职业和状态覆盖。
    pub fn preset(index: usize) -> Self {
        let spec = sh_sim::APPEARANCE_PRESETS[index];
        Self {
            race: CitizenRace::Human, child: false, goblin_profile: None,
            is_female: spec.is_female, variant: 0, golem: None, human_spec: Some(spec),
            hair_dye: None, symptom: None, epic_beard: false, job: JobId::Worker,
            outfit: OutfitStyle::JobDefault, kingdom: 0, armor: None, boots: None, covered_hair: false,
        }
    }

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
            CitizenRace::Goblin if goblin_profile.is_some() => {
                let style = if c.appearance_id & HumanAppearanceSpec::CUSTOM_FLAG != 0 { c.appearance_id as u8 } else { c.id as u8 };
                (style, None)
            }
            CitizenRace::Orc | CitizenRace::Goblin => ((c.appearance_id % 2) as u8, None),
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

//每件衣物一次完成骨骼映射和占位登记，身体只补齐没有被衣物替代的部位。
fn attach_outfit(grouped: &mut HashMap<String, Vec<QbMatrix>>, outfit: Option<QbModel>) -> HashSet<String> {
    let mut bones = HashSet::new();
    if let Some(outfit) = outfit {
        for part in outfit.matrices {
            let bone = map_citizen_bone_name(&part.name);
            bones.insert(bone.clone());
            grouped.entry(bone).or_default().push(part);
        }
    }
    bones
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
    visitor: Option<(&[String], Option<&str>)>,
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
    let mut outfit_opt = if key.child || key.race == CitizenRace::Construct {
        None
    } else if let Some(outfit) = costume.filter(|_| key.armor.is_none()) {
        let path = if key.is_female { outfit.female.as_ref().unwrap_or(&outfit.body) } else { &outfit.body };
        Some(outfit::load(assets, path)?)
    } else if key.race == CitizenRace::Goblin && clothes.is_none()
        && let Some(vest) = outfit::goblin_vest(key.outfit) {
        Some(outfit::load(assets, vest)?)
    } else {
        let layers = match clothes {
            Some(models) => equipment::layers(models, key.race, key.is_female),
            None => outfit::layers(assets, key.outfit, key.race, key.is_female, visitor.map(|v| v.0))?,
        };
        let Some((first, rest)) = layers.split_first() else {
            return Err(lang::trf("client.citizen_models.missing_outfit", &[format_args!("{job}")]));
        };
        let mut outfit = outfit::load(assets, first)?;
        for path in rest { outfit.matrices.extend(outfit::load(assets, path)?.matrices); }
        Some(outfit)
    };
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
    let appearance = key.symptom.and_then(|id| assets.resources.sleep_rules().health.special.as_ref()?.conditions[id].appearance.as_ref());

    match key.race {
        CitizenRace::Construct => return build_golem_template(device, assets, rig, rig_kind, key, meshes),
        CitizenRace::Human => {
            let spec = key.human_spec.unwrap();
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
            let remap = assets.build_color_remap("stonehearth:color_map:human", &colors)
                .map_err(|e| lang::trf("client.model_cache.failed_construct_colour_map_resident", &[format_args!("{e}")]))?;
            if let Some(outfit) = &mut outfit_opt { remap.apply_to_model(outfit); }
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
            //只有明确遮发的头盔替换整套发型，服装内的头饰单独裁剪。
            let mut hair = if key.covered_hair { None } else {
                spec.hair_model_path().map(|p| assets.load_qb(p)).transpose().map_err(|e| e.to_string())?
            };
            let mut face_hair = spec.face_hair_model_path(key.epic_beard).map(|p| assets.load_qb(p)).transpose().map_err(|e| e.to_string())?;
            remap.apply_to_model(&mut body);
            remap.apply_to_model(&mut head);
            remap.apply_to_model(&mut eyes);
            if let Some(h) = &mut hair {
                remap.apply_to_model(h);
                if let Some(outfit) = &outfit_opt {
                    for hat in outfit.matrices.iter().filter(|m| m.name == "hat") {
                        for layer in &mut h.matrices { mask_overlap(layer, hat); }
                    }
                }
            }
            if let Some(fh) = &mut face_hair { remap.apply_to_model(fh); }
            let outfit_bones = attach_outfit(&mut grouped, outfit_opt);
            for m in body.matrices {
                let b = map_citizen_bone_name(&m.name);
                if !outfit_bones.contains(&b) {
                    push_mat(&mut grouped, m);
                }
            }
            //发际线与皮肤使用同一骨骼坐标，重叠处只保留发型的表面。
            if let Some(hair) = &hair {
                for skin in &mut head.matrices {
                    for layer in &hair.matrices {
                        mask_overlap(skin, layer);
                    }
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
            if let Some((_, Some(path))) = visitor {
                let mut hat = outfit::load(assets, path)?;
                remap.apply_to_model(&mut hat);
                for m in hat.matrices { push_mat(&mut grouped, m); }
            }
        }
        CitizenRace::Custom(i) => {
            let def = &assets.vanilla.races.defs[i as usize];
            let body = assets.load_qb(&def.bodies[key.variant as usize]).map_err(|e| e.to_string())?;
            let outfit_bones = attach_outfit(&mut grouped, outfit_opt);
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
            let (path, fur) = outfit::rabbit(key.variant as usize, key.is_female);
            let fur = appearance.map_or(fur, |a| a.rabbit.as_str());
            let mut body = assets.load_qb(&path)
                .map_err(|e| lang::trf("client.citizen_models.loading_rabbit_s_body_failed", &[format_args!("{e}")]))?;
            assets.build_color_remap("stonehearth:color_map:rabbit_biped:skin", &[fur])
                .map_err(|e| e.to_string())?.apply_to_model(&mut body);
            let outfit_bones = attach_outfit(&mut grouped, outfit_opt);
            for m in body.matrices {
                let b = map_citizen_bone_name(&m.name);
                if !outfit_bones.contains(&b) || b == "head" || b == "pelvis" && m.name == "tail" {
                    push_mat(&mut grouped, m);
                }
            }
        }
        CitizenRace::Orc => {
            let (body_p, head_p) = outfit::orc(key.is_female);
            let mut body = assets.load_qb(body_p).map_err(|e| lang::trf("client.citizen_models.loading_orc_body_failed", &[format_args!("{e}")]))?;
            let mut head = assets.load_qb(head_p).map_err(|e| lang::trf("client.citizen_models.loading_head_orc_failed", &[format_args!("{e}")]))?;
            if let Some(a) = appearance {
                let map = assets.build_color_remap("stonehearth_ace:color_map:orc", &[&a.orc]).map_err(|e| e.to_string())?;
                map.apply_to_model(&mut body);
                map.apply_to_model(&mut head);
                if let Some(of) = &mut outfit_opt { map.apply_to_model(of); }
            }
            let outfit_bones = attach_outfit(&mut grouped, outfit_opt);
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
            } else if let Some(g) = goblin { g.body.as_str() } else { outfit::goblin(key.variant as usize) };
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
            let outfit_bones = attach_outfit(&mut grouped, outfit_opt);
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

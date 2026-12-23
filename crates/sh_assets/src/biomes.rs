use crate::i18n as lang;
use crate::{error::{AssetError, Result}, manifest::ModRegistry, palette::{BiomeKind, Climate}, vfs::ModVfs};

//生态和生成表均使用清单别名或完整虚拟路径，允许独立合并补丁。
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition {
    id: String,
    climate: Climate,
    ecology: String,
    generation: String,
    card: String,
    dragon_castle: Option<String>,
    cavern: Option<Cavern>,
    archipelago: Option<Archipelago>,
    mount: Option<Mount>,
}

//群岛在原版宏块高度图上划分海陆，海拱和风道随海岸生成。
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Archipelago {
    pub sea: i32,
    pub ocean_percent: u8,
    pub lift_radius: i32,
}

//共享伙伴可在其他群系骑乘，速度以每秒格数表示。
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Mount {
    #[serde(default)]
    pub all_biomes: bool,
    //名称和头像只用于显示，不参与联机玩法校验。
    #[serde(skip_serializing)]
    pub name: Option<String>,
    #[serde(skip_serializing)]
    pub icon: Option<String>,
    pub model: String,
    pub rig: String,
    pub cruise: f32,
    pub dive: f32,
    pub scale: f32,
    pub seat: [f32; 3],
    pub flap_seconds: f32,
    pub sounds: [String; 3],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fire_drake: Option<FireDrake>,
}

//喷火伙伴与普通坐骑共用骨架和飞行参数，头部和嘴尖使用骨架的体素坐标。
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct FireDrake {
    #[serde(skip_serializing)]
    pub name: String,
    #[serde(skip_serializing)]
    pub icon: String,
    pub model: String,
    pub head: [f32; 3],
    pub mouth: [f32; 3],
    pub range: f32,
    pub radius: f32,
    pub power: f32,
    pub interval_ticks: u16,
    pub fireball: FireballSpec,
}

//火球的射程、飞行速度和两种爆炸半径由坐骑模组提供。
#[derive(Clone, Copy, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct FireballSpec {
    pub range: f32,
    pub speed: f32,
    pub radius: f32,
    pub crater: f32,
    pub power: f32,
    pub cooldown_ticks: u16,
}

impl Mount {
    //选中面板和骑乘提示共用模组指定的物种名。
    pub fn display_name(&self, fire_drake: bool) -> &str {
        if fire_drake && let Some(d) = &self.fire_drake { return lang::label(&d.name); }
        lang::label(self.name.as_deref().unwrap_or("@client.walk.mount"))
    }
}

//河带参数和栖息地居民都由所属群系提供，开局按王国的家园筛选。
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Cavern {
    pub river_spacing: u16,
    pub river_width: u16,
    pub wildlife: Vec<CaveAnimal>,
    pub guardians: Vec<Guardian>,
}

//三类巢区分别靠近水面、菌林和裸岩。
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Habitat { Bank, Grove, Ridge }

//基础物种决定骨架、捕猎和宠物行为，外观与群居数量由洞穴定义。
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct CaveAnimal {
    pub habitat: Habitat,
    pub base: crate::vanilla::trapping::Species,
    pub name: String,
    pub model: String,
    pub scale: f32,
    pub group: u8,
}

//守巢生物沿用战斗目录的调校、伤害和掉落。
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Guardian {
    pub habitat: Habitat,
    pub entity: String,
    pub leash: f32,
}

//显示顺序和存档目录使用同一编号，跨包引用使用完整标识。
#[derive(Clone, Debug)]
pub struct Biome {
    pub kind: BiomeKind,
    pub id: String,
    pub ecology: String,
    pub generation: String,
    pub card: String,
    pub dragon_castle: Option<String>,
    pub cavern: Option<Cavern>,
    pub archipelago: Option<Archipelago>,
    pub mount: Option<Mount>,
    pub mount_slot: u8,
}

//固定前三个内置编号，扩展按加载顺序追加。
pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry) -> Result<Vec<Biome>> {
    let mut out = BiomeKind::ALL.map(|kind| Biome {
        kind, id: format!("stonehearth:biome:{}", kind.key()),
        ecology: format!("stonehearth/data/biome/{}.json", kind.key()),
        generation: kind.generation_json_path().into(), card: kind.card_image().into(), dragon_castle: None,
        cavern: None, archipelago: None, mount: None, mount_slot: kind.slot,
    }).to_vec();
    for package in registry.summaries() {
        let Some(path) = &package.biome_defs else { continue };
        let defs: Vec<Definition> = registry.definition(vfs, path)?;
        for d in defs {
            if !d.id.split_once(':').is_some_and(|(ns, name)| ns == package.namespace && !name.trim().is_empty())
                || out.iter().any(|b| b.id == d.id) {
                return Err(AssetError::Definition(lang::trf("assets.biomes.duplicated", &[format_args!("{path}"), format_args!("{}", d.id)])));
            }
            let slot = u8::try_from(out.len()).map_err(|_| AssetError::Definition(lang::tr("assets.biomes.total_number_groups_exceeded").into()))?;
            let card = registry.resolve_uri(&d.card, path)?;
            if !vfs.contains_file(&card) { return Err(AssetError::Definition(lang::trf("assets.biomes.missing_group_image", &[format_args!("{path}"), format_args!("{card}")]))); }
            let dragon_castle = d.dragon_castle.map(|uri| registry.resolve_uri(&uri, path)).transpose()?;
            if let Some(brush) = &dragon_castle && !vfs.contains_file(brush) {
                return Err(AssetError::Definition(lang::trf("assets.biomes.lack_castle_landmarks", &[format_args!("{path}"), format_args!("{brush}")])));
            }
            let mut cavern = d.cavern;
            if let Some(c) = &mut cavern {
                let invalid = |key: &str| AssetError::Definition(lang::trf("assets.biomes.cavern_invalid", &[format_args!("{}", d.id), format_args!("{key}")]));
                if c.river_width < 4 || c.river_spacing < 96 || c.river_width > c.river_spacing / 3
                    || c.wildlife.len() > 256 { return Err(invalid(path)); }
                for species in &mut c.wildlife {
                    species.model = registry.resolve_uri(&species.model, path)?;
                    if !vfs.contains_file(&species.model) || !(1..=8).contains(&species.group)
                        || species.scale <= 0.0 || !species.scale.is_finite() { return Err(invalid(&species.model)); }
                }
            }
            let invalid = |field: &str| AssetError::Definition(format!("{} · {} · {field}", d.id, path));
            if let Some(a) = &d.archipelago {
                if cavern.is_some() || !(8..=256).contains(&a.sea)
                    || !(1..=90).contains(&a.ocean_percent) || !(16..=128).contains(&a.lift_radius) {
                    return Err(invalid("archipelago"));
                }
            }
            let mut mount = d.mount;
            if let Some(m) = &mut mount {
                if !(10.0..=50.0).contains(&m.cruise) || !(m.cruise..=80.0).contains(&m.dive)
                    || !(0.05..=0.2).contains(&m.scale) || !(0.4..=3.0).contains(&m.flap_seconds)
                    || m.seat.iter().any(|v| !v.is_finite() || v.abs() > 8.0) { return Err(invalid("mount")); }
                if let Some(drake) = &m.fire_drake
                    && (drake.name.trim().is_empty() || !(1.0..=64.0).contains(&drake.range)
                        || !(0.1..=drake.range).contains(&drake.radius)
                        || !drake.power.is_finite() || drake.power <= 0.0 || drake.interval_ticks == 0
                        || drake.head.iter().chain(&drake.mouth).any(|v| !v.is_finite() || v.abs() * m.scale > 12.0)) {
                    return Err(invalid("mount.fire_drake"));
                }
                if let Some(b) = m.fire_drake.as_ref().map(|d| d.fireball)
                    && (!(1.0..=128.0).contains(&b.range) || !(1.0..=150.0).contains(&b.speed)
                        || !(0.5..=12.0).contains(&b.radius) || !(0.5..=b.radius.min(5.0)).contains(&b.crater)
                        || !b.power.is_finite() || b.power <= 0.0 || b.cooldown_ticks == 0) {
                    return Err(invalid("mount.fire_drake.fireball"));
                }
                let drake_files = m.fire_drake.iter_mut().flat_map(|d| [&mut d.model, &mut d.icon]);
                for file in [&mut m.model, &mut m.rig].into_iter().chain(&mut m.sounds).chain(&mut m.icon).chain(drake_files) {
                    *file = registry.resolve_uri(file, path)?;
                    if !vfs.contains_file(file) { return Err(invalid(file)); }
                }
            }
            out.push(Biome {
                archipelago: d.archipelago, mount, mount_slot: slot,
                kind: BiomeKind { slot, climate: d.climate }, id: d.id, card, dragon_castle, cavern,
                ecology: registry.resolve_uri(&d.ecology, path)?,
                generation: registry.resolve_uri(&d.generation, path)?,
            });
        }
    }
    //只引用来源编号，所有地图共用已上传的骨架、网格和音频。
    if let Some(slot) = out.iter().rev().find(|b| b.mount.as_ref().is_some_and(|m| m.all_biomes)).map(|b| b.kind.slot) {
        for biome in &mut out {
            if biome.mount.is_none() { biome.mount_slot = slot; }
        }
    }
    Ok(out)
}

use sh_assets::i18n as lang;
use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;
use sh_assets::AssetDatabase;

use super::read_clip;

//同一动作可有多个并行的声音轨道。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Cue {
    HitSpark,
    ClericCast,
    ClericHealed,
    ClericPulse,
    ClericPulseTarget,
    FireHit,
    Burning,
    Walk,
    Chop,
    Mine,
    Hoe(usize),
    Wrench(usize),
    Gizmo(sh_sim::ResourceId),
    TreeFall,
    HarvestBerry,
    HarvestPlant,
    Applaud,
    ApplaudUp,
    Confetti,
    WatchPet,
    WatchUp,
    LightFire,
    CastGeomancer,
    Whistle,
    PatchStone,
    ShelfSale,
    Furious,
    DanceHandsUp,
    DanceShuffle,
    DanceMonkey,
    BuildDrag,
    BuildPaint(usize),
    BuildingCelebration,
    BuildingNotice(crate::activity_overlays::Notice),
    BuildingDemolition,
    SupportRemoved,
    Animal(&'static str, &'static str),
    Carry,
    Run,
    MealPickup,
    MealServe,
    Eat { seated: bool, gender: sh_sim::CitizenGender },
    Sleep,
    Promote,
    //弓手常规射击、速射与双箭动作音轨。
    BowShot,
    Ranged(sh_sim::ResourceId),
    BowFast,
    BowDouble,
    //居民近战正手、反手、旋风与重击动作音轨。
    MonsterMelee(u64),
    MeleeSwing,
    MeleeTwoHanded,
    Thrust,
    MeleeBackhand,
    MeleeSpin,
    PowerSpike,
    //腐化居民正手与反手远程施法动作音轨。
    CorruptForehand,
    CorruptBackhand,
    //树精法师近身喷火正手与反手动作音轨。
    EntlingMageForehand,
    EntlingMageBackhand,
    //哥布林骨架正手与反手攻击动作音轨（供死灵法师等使用）。
    GoblinForehand,
    GoblinBackhand,
    LevelUp,
    Equip(usize),
    Craft(usize),
    Bench(sh_assets::defs::ResourceId),
    Door(sh_assets::defs::ResourceId, bool),
    ItemCreated,
    TrapperWork(bool),
    Snared,
    TrapHarvest,
    PlaceItem,
    CraftPutdown,
    TablePutdown,
    LowerPatient(bool),
    WorkerHammer,
    Fire,
    Windchime,
    Flies,
    Fountain,
    WetStone,
    DryStone,
    Lightning,
    CorruptLightning(bool),
    HearthBlessing,
    Ward(sh_sim::ResourceId, bool),
    Portal,
    Dispatch,
    DragonDeparture,
    CryptGuards,
    StoryArrival,
    TownUpgrade(usize),
    MarketStall(u8),
    Alter(u16),
    Symptom(usize),
    Purify,
    Guest(usize),
    TitanSummon(bool),
    TitanRelic(bool),
    Block,
    Dodge,
    Parry,
    TentacleSnare,
    TentacleSpawn,
    TentacleVanish,
    TentacleClose,
    TentacleDeath,
    TitanCast,
    TitanDeath,
    TitanAction(&'static str),
    Slayer(&'static str),
}

impl Cue {
    //用餐音轨随内容包里的动作时长一起刷新。
    pub(super) fn is_meal(self) -> bool {
        matches!(self, Self::MealPickup | Self::MealServe | Self::Eat { .. })
    }

    //这些持续声源依赖当前内容包的配方和工位目录。
    pub(super) fn is_work(self) -> bool {
        matches!(self, Self::Craft(_) | Self::Bench(_) | Self::WorkerHammer)
    }
}

//保留效果文件中的时间窗、空间参数与 one_of 候选音频。
pub(super) struct Layer {
    pub clips: Arc<[Arc<[u8]>]>,
    pub start: f32,
    pub end: Option<f32>,
    pub period: Option<f32>,
    pub looped: bool,
    pub volume: f32,
    pub min_distance: f32,
    pub falloff: f32,
    pub limit: usize,
}

impl Layer {
    //同一轮加载共享音频数据，比较候选片段无需扫描文件内容。
    pub(super) fn same_loop(&self, other: &Self) -> bool {
        self.looped && other.looped && self.start == other.start && self.end == other.end
            && self.clips.len() == other.clips.len()
            && self.clips.iter().zip(other.clips.iter()).all(|(a, b)| Arc::ptr_eq(a, b))
    }
}

//工匠敲击和研磨跟随动作片段循环，工位制作速度不改变敲击间隔。
fn animation_period(assets: &AssetDatabase, cue: Cue, effect: &str, animation: &Value) -> Option<f32> {
    if let Cue::Wrench(index) = cue { return Some(assets.vanilla.constants.engineer.actions[index].duration()); }
    if let Cue::Guest(index) = cue {
        let action = &assets.vanilla.celebrations.actions[index];
        let seconds = action.animation.duration_sec() / action.speed;
        return (seconds > 0.0).then_some(seconds);
    }
    let file = animation["animation"].as_str()?;
    let path = if let Cue::Animal(rig, _) = cue {
        let rig = match rig {
            "golems/golem_ogre" => "monster/ogre",
            "golems/golem_beetle" => "critters/beetle",
            "critters/red_fox_wolf" => "critters/wolf",
            other => other,
        };
        format!("stonehearth/data/rigs/entities/{rig}/animations/{file}")
    } else if effect.starts_with("stonehearth/data/rigs/entities/rabbit_biped/effects/") {
        format!("stonehearth/data/rigs/entities/rabbit_biped/animations/{file}")
    } else if matches!(cue, Cue::Craft(_)) {
        match sh_assets::vanilla::recipes::work::animation_uri(assets, effect, file, "male") {
            Ok(path) => path,
            Err(err) => {
                log::warn!("{}", lang::trf("client.audio.job_effects_could_parse_action", &[format_args!("{effect}"), format_args!("{file}"), format_args!("{err}")]));
                return None;
            }
        }
    } else {
        format!("stonehearth/data/rigs/entities/humans/animations/male/{file}")
    };
    match assets.load_animation(file, &path) {
        Ok(clip) => {
            let seconds = clip.duration_sec() / animation["speed"].as_f64().unwrap_or(1.0) as f32;
            (seconds.is_finite() && seconds > 0.0).then_some(seconds)
        }
        Err(err) => {
            log::warn!("{}", lang::trf("client.audio.could_read_production_action_time", &[format_args!("{path}"), format_args!("{err}")]));
            None
        }
    }
}

//人物动作、动物和环境的常驻音轨。
pub(super) fn load(
    assets: &AssetDatabase,
    media: &mut HashMap<String, Arc<[u8]>>,
) -> HashMap<Cue, Vec<Layer>> {
    let human = |name: &str| format!("stonehearth/data/rigs/entities/humans/effects/{name}.json");
    let spell = &assets.vanilla.constants.cleric_spell;
    let mut definitions = vec![
        (Cue::ClericCast, spell.sound.clone()),
        (Cue::ClericHealed, spell.healed.clone()),
        (Cue::ClericPulse, spell.pulse.clone()),
        (Cue::ClericPulseTarget, spell.pulse_target.clone()),
        (Cue::Walk, human("walk")),
        (Cue::Chop, human("chop")),
        (Cue::Mine, human("mine")),
        (Cue::TreeFall, "stonehearth:effects:terrain:tree_harvest".into()),
        (Cue::HarvestBerry, "stonehearth:effects:harvest_berry_effect".into()),
        (Cue::HarvestPlant, "stonehearth:effects:harvest_plants_effect".into()),
        (Cue::ItemCreated, "stonehearth:effects:item_created".into()),
        (Cue::TrapperWork(true), "stonehearth:effects:trap_arm".into()),
        (Cue::TrapperWork(false), "stonehearth:effects:trap_trigger".into()),
        (Cue::Snared, "stonehearth:effects:abilities:snare_trap".into()),
        (Cue::TrapHarvest, "stonehearth:effects:gib_effect".into()),
        (Cue::CraftPutdown, human("carry_putdown")),
        (Cue::TablePutdown, human("carry_putdown_on_table")),
        (Cue::LowerPatient(false), human("carry_putdown_gentle")),
        (Cue::LowerPatient(true), human("carry_putdown_gentle_on_bed")),
        (Cue::Applaud, human("emote_applaud")),
        (Cue::ApplaudUp, human("emote_applaud_upward")),
        (Cue::Confetti, human("emote_confetti")),
        (Cue::WatchPet, human("emote_watch_pet")),
        (Cue::WatchUp, human("emote_watch_upward_effects")),
        (Cue::LightFire, human("light_fire")),
        (Cue::CastGeomancer, human("cast_geomancer")),
        (Cue::Whistle, human("whistle")),
        (Cue::PatchStone, "stonehearth:effects:summon_stone_radiate".into()),
        (Cue::ShelfSale, "stonehearth:effects:poof_sell_effect:small".into()),
        (Cue::Furious, "stonehearth:effects:buff:hothead".into()),
        (Cue::DanceHandsUp, human("emote_dance_handsup")),
        (Cue::DanceShuffle, human("emote_dance_shuffle")),
        (Cue::DanceMonkey, human("emote_dance_themonkey")),
        (Cue::BuildingCelebration, "stonehearth:effects:building_celebration_effect".into()),
        (Cue::BuildingDemolition, "stonehearth:effects:building_destruction_effect".into()),
        (Cue::SupportRemoved, "stonehearth:effects:object_destroyed".into()),
        (Cue::Run, human("run")),
        (Cue::Carry, human("carry_walk")),
        (Cue::Sleep, human("sleep")),
        (Cue::Promote, human("promote")),
        (Cue::LevelUp, "stonehearth:effects:level_up".into()),
        (Cue::HitSpark, "stonehearth:effects:hit_sparks:hit_effect".into()),
        (Cue::TentacleSnare, assets.vanilla.tentacles.snare_effect.clone()),
        (Cue::TentacleSpawn, assets.vanilla.tentacles.spawn.effect.clone()),
        (Cue::TentacleClose, assets.vanilla.tentacles.close.effect.clone()),
        (Cue::TentacleDeath, assets.vanilla.tentacles.death.effect.clone()),
        (Cue::TentacleVanish, "stonehearth:effects:death".into()),
        (Cue::TitanCast, "stonehearth/data/rigs/entities/titan/corrupt_squid/effects/cast.json".into()),
        (Cue::TitanDeath, "stonehearth/data/rigs/entities/titan/corrupt_squid/effects/death.json".into()),
        (Cue::Fire, "stonehearth:effects:firepit_effect".into()),
        (Cue::Windchime, assets.vanilla.tribute.aftermath.invasion.chime_effect.clone()),
        (Cue::Flies, "stonehearth:effects:rotten_food".into()),
        (Cue::Fountain, "stonehearth:effects:fountain:craftsman_statue".into()),
        (Cue::WetStone, "stonehearth:effects:wet_stone_weep".into()),
        (Cue::DryStone, "stonehearth:effects:dry_stone_heat".into()),
        (Cue::Lightning, "stonehearth:effects:lightning_effect".into()),
        (Cue::HearthBlessing, "stonehearth:effects:heal_aura_effect:aoe_effect".into()),
        (Cue::Portal, "stonehearth:effects:corruption:firepit".into()),
        (Cue::CorruptLightning(false), "stonehearth:effects:lightning_effect:corrupted".into()),
        (Cue::CorruptLightning(true), "stonehearth:effects:lightning_effect2:corrupted".into()),
        (Cue::Dispatch, "stonehearth:effects:poof_effect:small".into()),
        (Cue::DragonDeparture, "stonehearth:effects:poof_effect:grey".into()),
        (Cue::CryptGuards, "stonehearth:effects:poof_effect".into()),
        (Cue::StoryArrival, "stonehearth/data/effects/spawn_entity/spawn_entity.json".into()),
        (Cue::TitanSummon(false), "stonehearth:effects:titan_summoning:gong".into()),
        (Cue::TitanSummon(true), "stonehearth:effects:titan_summoning:slayer".into()),
        (Cue::TitanRelic(false), assets.vanilla.orc_war.recruitment.cleanse.effect.clone()),
        (Cue::TitanRelic(true), assets.vanilla.orc_war.recruitment.monument.effect.clone()),
    ];
    for (index, path) in crate::model_cache::CitizenRigKind::HOE_EFFECTS.into_iter().enumerate() {
        definitions.push((Cue::Hoe(index), path.into()));
    }
    for (index, action) in assets.vanilla.constants.engineer.actions.iter().enumerate() {
        definitions.push((Cue::Wrench(index), action.effect.to_owned()));
    }
    //只登记带声音轨的物种动作，声音候选、距离和并发上限均取自效果。
    for (rig, action) in [
        ("monster/goblins/goblin", "work"),
        ("golems/golem_beetle", "carry_pickup"), ("golems/golem_beetle", "carry_putdown"),
        ("golems/golem_beetle", "carry_walk"), ("golems/golem_beetle", "carry_putdown_on_table"),
        ("golems/golem_ogre", "run"), ("golems/golem_ogre", "carry_walk"),
        ("golems/golem_ogre", "carry_putdown"), ("golems/golem_ogre", "carry_putdown_on_table"),
        ("golems/golem_ogre", "mine"), ("golems/golem_ogre", "chop"),
        ("golems/golem_ogre", "hoe"), ("golems/golem_ogre", "work"),
        ("critters/red_fox_wolf", "run"), ("critters/red_fox_wolf", "idle_look_around"),
        ("critters/beetle", "run"), ("critters/deer", "run"), ("critters/rabbit", "run"),
        ("critters/boar", "sleep"), ("critters/boar", "eat"), ("critters/wolf", "eat"),
        ("critters/wolf", "sleep"), ("monster/avian/ostrich", "run"), ("monster/avian/ostrich", "eat"),
        ("pets/collie", "run"), ("pets/kitten", "run"), ("pets/kitten", "emote_cute"),
        ("pets/koda", "emote_cute"),
    ] {
        definitions.push((Cue::Animal(rig, action), format!("stonehearth/data/rigs/entities/{rig}/effects/{action}.json")));
    }
    for name in ["spawn", "emote_laugh", "on_hit", "on_hit_large", "on_hit_blast"] {
        definitions.push((Cue::TitanAction(name), format!("stonehearth/data/rigs/entities/titan/corrupt_squid/effects/{name}.json")));
    }
    for name in ["charging", "charged", "fire"] {
        definitions.push((Cue::Slayer(name), format!("stonehearth/data/rigs/entities/gizmos/titan_slayer/effects/{name}.json")));
    }
    definitions.extend(assets.vanilla.celebrations.actions.iter().enumerate()
        .map(|(i, action)| (Cue::Guest(i), action.effect.clone())));
    definitions.extend(assets.vanilla.celebrations.effects.iter().enumerate()
        .map(|(i, effect)| (Cue::TownUpgrade(i), effect.uri.clone())));
    definitions.extend(assets.resources.encounters.alterations.effects.iter().enumerate().map(|(i, uri)| (Cue::Alter(i as u16), uri.clone())));
    if let Some(rules) = &assets.resources.sleep_rules().health.special {
        definitions.extend(rules.conditions.iter().enumerate().filter_map(|(i, def)|
            def.visual.as_ref().map(|uri| (Cue::Symptom(i), uri.clone()))));
    }
    if let Some(uri) = &assets.resources.tonics().purify_effect { definitions.push((Cue::Purify, uri.clone())); }
    if let Some(market) = &assets.resources.encounters.market {
        definitions.extend(market.effects.iter().enumerate().map(|(i, uri)| (Cue::MarketStall(i as u8), uri.clone())));
    }
    definitions.extend(meal_tracks());
    definitions.extend(door_tracks(assets));
    if let Some(effect) = &assets.vanilla.constants.archery.arrows.fire_effect {
        definitions.push((Cue::FireHit, effect.clone()));
    }
    let mut effects = load_tracks(assets, media, definitions);
    //点燃声跟随命中事件，燃烧循环跟随目标身上的状态。
    if let Some(layers) = effects.remove(&Cue::FireHit) {
        let (sustained, once) = layers.into_iter().partition(|layer| layer.looped);
        effects.insert(Cue::FireHit, once);
        effects.insert(Cue::Burning, sustained);
    }
    effects
}

//取餐与分餐只播放动作自带的声音。不同骨架共用音频数据，分别计算进食周期。
pub(super) fn meal_tracks() -> Vec<(Cue, String)> {
    let human = |name: &str| format!("stonehearth/data/rigs/entities/humans/effects/{name}.json");
    let mut tracks = vec![(Cue::MealPickup, human("carry_pickup")), (Cue::MealServe, human("fiddle"))];
    for gender in [sh_sim::CitizenGender::Male, sh_sim::CitizenGender::Female] {
        tracks.push((Cue::Eat { seated: true, gender }, human("sitting_on_chair_eat")));
        tracks.push((Cue::Eat { seated: false, gender }, human("eat")));
    }
    tracks
}

//门开合音轨按资源编号索引，模组热重载时需与家具目录同步刷新。
pub(super) fn door_tracks(assets: &AssetDatabase) -> Vec<(Cue, String)> {
    let mut definitions = Vec::new();
    for item in &assets.resources.items {
        if let Some(door) = item.meta.furniture.as_ref().and_then(|s| s.door.as_ref()) {
            definitions.push((Cue::Door(item.id, true), door.effect("open")));
            definitions.push((Cue::Door(item.id, false), door.effect("close")));
        }
    }
    definitions
}

//按效果标识去重，首次加载和切换内容包共同刷新物品到声音的映射。
pub(super) fn item_tracks(assets: &AssetDatabase, media: &mut HashMap<String, Arc<[u8]>>,
    effects: &mut HashMap<Cue, Vec<Layer>>) -> HashMap<sh_sim::ResourceId, Cue> {
    let mut by_uri: HashMap<&str, Cue> = HashMap::new();
    let mut cues = HashMap::new();
    let mut tracks = Vec::new();
    //弓手射箭和居民近战、防御音轨随内容包一并刷新。
    for weapon in assets.vanilla.constants.archery.weapons.values() {
        tracks.push((Cue::Ranged(weapon.item), weapon.effect.clone()));
    }
    tracks.push((Cue::BowShot, assets.vanilla.constants.archery.normal.effect.clone()));
    tracks.push((Cue::BowFast, assets.vanilla.constants.archery.fast.effect.clone()));
    tracks.push((Cue::BowDouble, assets.vanilla.constants.archery.double.effect.clone()));
    let human = |name: &str| format!("stonehearth/data/rigs/entities/humans/effects/{name}.json");
    use sh_assets::vanilla::jobs::MeleeMotion;
    for (cue, motion) in [
        (Cue::MeleeSwing, MeleeMotion::Forehand), (Cue::MeleeBackhand, MeleeMotion::Backhand),
        (Cue::MeleeSpin, MeleeMotion::Spin), (Cue::PowerSpike, MeleeMotion::Power),
        (Cue::MeleeTwoHanded, MeleeMotion::TwoHanded),
    ] {
        tracks.push((cue, human(motion.effect())));
    }
    if assets.vanilla.constants.melee.thrust.iter().any(Option::is_some) {
        tracks.push((Cue::Thrust, human(MeleeMotion::Thrust.effect())));
    }
    tracks.push((Cue::Block, human("combat_1h_shield_block")));
    tracks.push((Cue::Parry, human("combat_1h_parry")));
    tracks.push((Cue::Dodge, human("combat_1h_dodge")));
    let corrupt = |name: &str| format!("stonehearth/data/rigs/entities/corruption/corrupt_hearthling/effects/{name}.json");
    tracks.push((Cue::CorruptForehand, corrupt("combat_1h_forehand")));
    tracks.push((Cue::CorruptBackhand, corrupt("combat_1h_backhand")));
    //同一骨架的多个遭遇共用音轨，树精法师使用跨越收势的延迟播放。
    let mut sounds = std::collections::BTreeMap::new();
    for def in assets.vanilla.monsters_gm.monsters.values() {
        if def.key == "forest/entling_mage" { continue; }
        for (id, path) in def.moves.sounds() {
            sounds.insert(*id, path);
        }
    }
    tracks.extend(sounds.into_iter().map(|(id, path)| (Cue::MonsterMelee(id), path.clone())));
    let entling_mage = |name: &str| format!("stonehearth/data/rigs/entities/monster/forest/entling_mage/effects/{name}.json");
    tracks.push((Cue::EntlingMageForehand, entling_mage("combat_1h_forehand")));
    tracks.push((Cue::EntlingMageBackhand, entling_mage("combat_1h_backhand")));
    let goblin = |name: &str| format!("stonehearth/data/rigs/entities/monster/goblins/goblin/effects/{name}.json");
    tracks.push((Cue::GoblinForehand, goblin("combat_1h_forehand")));
    tracks.push((Cue::GoblinBackhand, goblin("combat_1h_backhand")));
    for def in &assets.resources.items {
        if let Some(spec) = &def.meta.siege_gizmo {
            tracks.push((Cue::Gizmo(def.id), spec.effect.clone()));
        }
        if let Some(spec) = &def.meta.titan_ward {
            for (hit, uri) in [(false, &spec.area_effect), (true, &spec.target_effect)] {
                if let Some(uri) = uri { tracks.push((Cue::Ward(def.id, hit), uri.clone())); }
            }
        }
        let Some(uri) = def.meta.equipment.as_ref().and_then(|e| e.equip_effect.as_deref())
            .filter(|uri| !uri.is_empty()) else { continue };
        let cue = *by_uri.entry(uri).or_insert_with(|| {
            let cue = Cue::Equip(cues.len());
            tracks.push((cue, uri.to_owned()));
            cue
        });
        cues.insert(def.id, cue);
    }
    effects.extend(load_tracks(assets, media, tracks));
    cues
}

//施工动作、安装完成和工地提示在热重载时一起刷新。
pub(super) fn building_tracks(assets: &AssetDatabase) -> [(Cue, String); 4] {
    use crate::activity_overlays::Notice;
    [
        (Cue::WorkerHammer, sh_assets::vanilla::construction::WORK_EFFECT.into()),
        (Cue::PlaceItem, "stonehearth:effects:place_item".into()),
        (Cue::BuildingNotice(Notice::Material), assets.building_monitor.material_effect.clone()),
        (Cue::BuildingNotice(Notice::Blocked), assets.building_monitor.blocked_effect.clone()),
    ]
}

//首次加载和热重载共用音量、时长、延迟及衰减参数。
pub(super) fn load_tracks(
    assets: &AssetDatabase, media: &mut HashMap<String, Arc<[u8]>>,
    definitions: impl IntoIterator<Item = (Cue, String)>,
) -> HashMap<Cue, Vec<Layer>> {
    let mut effects = HashMap::new();
    for (cue, uri) in definitions {
        let effect = match assets.registry.load_merged_json(&assets.vfs, &uri) {
            Ok(effect) => effect,
            Err(err) => {
                log::warn!("{}", lang::trf("client.audio.could_load_field_view_effects", &[format_args!("{uri}"), format_args!("{err}")]));
                continue;
            }
        };
        let Some(tracks) = effect["tracks"].as_object() else {
            log::warn!("{}", lang::trf("client.audio.scene_effect_missing_tracks", &[format_args!("{uri}")]));
            continue;
        };
        let mut layers = Vec::new();
        let mut period = match cue {
            Cue::Eat { seated, gender } => {
                let lengths = &assets.vanilla.constants.meals.animation_seconds;
                Some(lengths[usize::from(seated)][usize::from(gender == sh_sim::CitizenGender::Female)])
            }
            _ => None,
        };
        for track in tracks.values().filter(|v| v["type"] == "sound_effect") {
            let audio = &track["track"];
            let names = match audio {
                Value::String(s) => vec![s.as_str()],
                Value::Object(_) if audio["type"] == "one_of" => audio["items"].as_array()
                    .into_iter().flatten().filter_map(Value::as_str).collect(),
                _ => {
                    log::warn!("{}", lang::trf("client.audio.scene_sound_include_unrecognized_tracks", &[format_args!("{uri}"), format_args!("{audio}")]));
                    continue;
                }
            };
            let clips: Vec<_> = names.into_iter().filter_map(|name| read_clip(assets, media, name)).collect();
            if clips.is_empty() {
                log::warn!("{}", lang::trf("client.audio.scene_sound_track_play", &[format_args!("{uri}")]));
                continue;
            }
            let start = sh_assets::rig::effect_start_seconds(track);
            let end = track["end_time"].as_f64().filter(|&ms| ms > 0.0).map(|ms| ms as f32 * 0.001)
                .or_else(|| track["duration"].as_f64().filter(|&ms| ms > 0.0).map(|ms| start + ms as f32 * 0.001));
            let looped = track["loop"].as_bool().unwrap_or(false);
            if !looped && matches!(cue, Cue::Chop | Cue::Mine | Cue::Wrench(_) | Cue::WorkerHammer | Cue::Craft(_) | Cue::Animal(_, "run") | Cue::Guest(_)
                | Cue::Animal("golems/golem_ogre", "mine" | "work" | "chop")) && period.is_none() {
                let animation = tracks.values().find(|t| t["type"] == "animation_effect")
                    .unwrap_or(&effect["tracks"]["animation"]);
                period = animation_period(assets, cue, &uri, animation);
            }
            layers.push(Layer {
                clips: clips.into(),
                start,
                end,
                period: if looped { None } else { period },
                looped,
                volume: track["volume"].as_f64().unwrap_or(100.0) as f32 * 0.01,
                min_distance: track["min_distance"].as_f64().unwrap_or(1.0) as f32,
                falloff: track["falloff"].as_f64().unwrap_or(1.0) as f32,
                limit: track["max_instances"].as_u64().unwrap_or(super::MAX_SFX_VOICES as u64) as usize,
            });
        }
        if !layers.is_empty() {
            effects.insert(cue, layers);
        }
    }
    effects
}

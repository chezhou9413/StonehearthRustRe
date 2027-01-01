use sh_assets::i18n as lang;
use std::time::{Duration, Instant};

use serde_json::Value;
use sh_assets::AssetDatabase;
use std::{collections::HashMap, sync::Arc};
use sh_sim::{GameWorld, KingdomKind, WeatherKind};

use super::{AudioEngine, MixerCmd, Scope, Shot, choose_index, read_clip, music::{PendingPlaylist, Playlist}};

//当前背景曲表。城镇使用本地王国、等级和昼夜选择，不用季节拼文件名。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BgmTrack {
    Title,
    InGame(KingdomKind, Option<u8>, u8, bool),
    Theme(&'static str, bool),
    Combat,
    CombatEnding,
    Titan,
    Instrument(u16),
    Seasonal(usize, sh_assets::encounters::festival::Music),
    Festival(Option<u8>),
}

impl BgmTrack {
    //取出已合并王国模组覆盖的曲表，仅在缺少整个王国定义时使用默认王国。
    fn info<'a>(self, music: &'a Value, assets: &AssetDatabase) -> &'a Value {
        let profile = |slot: u8| music["kingdoms"].get(&assets.vanilla.kingdoms[slot as usize].id);
        match self {
            Self::Title => &music["title"],
            Self::Theme(key, night) => &music[key][if night { "night" } else { "day" }],
            Self::Combat => &music["combat"]["combat_playlist"],
            Self::CombatEnding => &music["combat"]["kill_combat_music"],
            Self::Titan => &music["titanstorm"],
            Self::Instrument(index) => &music["instruments"][index as usize],
            Self::Seasonal(index, cue) => {
                let event = assets.resources.encounters.festivals.values().nth(index).unwrap();
                &music[&event.music[&cue]]
            }
            Self::Festival(slot) => slot.and_then(profile).and_then(|k| k.get("celebration")).unwrap_or(&music["celebration"]),
            Self::InGame(kingdom, slot, tier, night) => {
                let kingdom_uri = match kingdom {
                    KingdomKind::Ascendancy => "stonehearth:kingdoms:ascendancy",
                    KingdomKind::RayyasChildren => "rayyas_children:kingdoms:rayyas_children",
                    KingdomKind::NorthernAlliance => "northern_alliance:kingdoms:northern_alliance",
                };
                let kingdoms = &music["kingdoms"];
                let data = slot.and_then(profile).or_else(|| kingdoms.get(kingdom_uri)).unwrap_or_else(|| {
                    log::warn!("{}", lang::trf("client.audio.s_kingdom_list_use_list", &[format_args!("{kingdom_uri}")]));
                    &kingdoms["stonehearth:kingdoms:ascendancy"]
                });
                let phase = if night { "night" } else { "day" };
                &data[format!("tier_to_{phase}_music_track")][format!("idle_{phase}_music_tier_{tier}")]
            }
        }
    }

    //设置页展示当前曲表的名称。
    pub(super) fn label(self) -> String {
        match self {
            Self::Title => lang::tr("client.audio.original_main_title").into(),
            Self::Theme(key, _) => lang::tr(if key == "candledark" { "ace_candledark" } else { "ace_frostfeast" }).into(),
            Self::Combat => lang::tr("client.audio.fight_have_fun").into(),
            Self::CombatEnding => lang::tr("client.audio.battle_over").into(),
            Self::Titan => lang::tr("client.audio.storm_titan").into(),
            Self::Instrument(_) => lang::tr("client.audio.town_plays").into(),
            Self::Seasonal(..) => lang::tr("client.audio.festival_music").into(),
            Self::Festival(_) => lang::tr("client.audio.town_celebration").into(),
            Self::InGame(_, Some(_), tier, night) => lang::trf("client.audio.kingdom_t_theme", &[format_args!("{tier}"),
                format_args!("{}", if night { lang::tr("client.audio.night") } else { lang::tr("client.audio.day") })]),
            Self::InGame(kingdom, None, tier, night) => lang::trf("client.audio.t_theme", &[format_args!("{}", kingdom.short_label()),
                    format_args!("{tier}"),
                    format_args!("{}", if night { lang::tr("client.audio.night") } else { lang::tr("client.audio.day") })]),
        }
    }
}

//启动和切换模组时都从当前资源表读取节庆、天气与演奏配置。
pub(super) fn load_constants(assets: &AssetDatabase) -> Value {
    let load = |uri| assets.registry.load_merged_json(&assets.vfs, uri).unwrap_or_else(|err| {
        log::error!("{}", lang::trf("client.audio.could_load_original_sound_configuration", &[format_args!("{err}")]));
        Value::Null
    });
    let mut data = load("stonehearth:data:sound_constants");
    if assets.registry.summaries().iter().any(|m| m.namespace == "stonehearth_ace") {
        //节庆由清单合并，扩展天气的昼夜环境声单独登记在 ACE 声音表。
        let mut ace = load("stonehearth_ace:data:sound_constants");
        if let Some(ambient) = ace.get_mut("ambient") {
            sh_assets::manifest::merge_json(&mut data["ambient"], ambient.take());
        }
    }
    let options = &assets.resources.encounters.alterations.options;
    if options.iter().any(|a| a.music.is_some()) {
        data["music"]["instruments"] = Value::Array(options.iter().map(|a| {
            a.music.as_ref().map_or(Value::Null, |m| serde_json::json!({"track":m.tracks, "volume":m.volume}))
        }).collect());
    }
    data
}

//日出、日落和战斗结束音来自同一张合并后的声音表，各采样保留自己的音量。
struct Stinger {
    bytes: Arc<[u8]>,
    volume: f32,
}

pub(super) struct Stingers {
    rooster: Vec<Stinger>,
    daybreak: Option<Stinger>,
    owl: Option<Stinger>,
    nightfall: Option<Stinger>,
    victory: Option<Stinger>,
}

impl Stingers {
    //在挂载资源时解析音轨，昼夜交替不再访问文件。
    pub(super) fn load(assets: &AssetDatabase, media: &mut HashMap<String, Arc<[u8]>>, constants: &Value) -> Self {
        let mut load = |info: &Value| {
            let bytes = read_clip(assets, media, info["track"].as_str()?)?;
            let volume = info["volume"].as_f64().unwrap_or(100.0) as f32 * 0.01;
            Some(Stinger { bytes, volume })
        };
        let sounds = &constants["sounds"];
        Self {
            rooster: constants["rooster_sounds"].as_array().into_iter().flatten().filter_map(&mut load).collect(),
            daybreak: load(&sounds["daybreak_sound"]),
            owl: load(&sounds["owl_sound"]),
            nightfall: load(&sounds["nightfall_sound"]),
            victory: load(&sounds["combat_finished_sound"]),
        }
    }
}

impl AudioEngine {
    //报时音没有世界坐标，左右声道等响。
    fn play_stinger(&self, sound: Option<&Stinger>) {
        if let (Some(tx), Some(sound)) = (&self.tx, sound) {
            let _ = tx.send(MixerCmd::PlaySfx(Shot {
                bytes: sound.bytes.clone(), gain: [sound.volume; 2], origin: None, delay: 0.0,
                duration: None, limit: None, door: None, scope: Scope::World,
            }));
        }
    }

    //升阶弹窗关闭前，沿用玩家上一次确认的等级。
    pub fn set_pending_tier(&mut self, tier: Option<u8>) {
        self.pending_tier = tier;
    }

    //读档和重新加入同一张地图也要清除旧动作，下一帧立即按新世界重选曲目。
    pub fn reset_world_audio(&mut self) {
        self.scene.clear(self.tx.as_ref());
        self.current_bgm = None;
        self.pending_bgm = None;
        self.last_hour = None;
        self.pending_tier = None;
        self.combat_ends_at = None;
        self.last_played.clear();
    }

    //切换音乐并在回到标题页时清理上一局的场景声源。
    pub fn set_bgm_track(&mut self, track: BgmTrack, assets: &AssetDatabase) {
        if self.current_bgm == Some(track) || self.tx.is_none() {
            return;
        }
        if track == BgmTrack::Title {
            self.set_ambient(None, assets);
            self.reset_world_audio();
        }
        let info = track.info(&self.sound_constants["music"], assets);
        let fade_ms = self.sound_constants["default_fade_in"].as_u64().unwrap_or(0);
        self.current_bgm = Some(track);
        match PendingPlaylist::prepare(assets, &self.media, info, fade_ms) {
            Ok(pending) => self.pending_bgm = Some(pending),
            Err(err) => self.finish_bgm(Err(err)),
        }
        self.poll_music();
    }

    //环境声与音乐各自淡入淡出，战斗中遵循空曲目的渐弱配置。
    fn set_ambient(&mut self, key: Option<(&str, bool)>, assets: &AssetDatabase) {
        let previous = self.current_ambient.as_ref().map(|(name, night)| (name.as_str(), *night));
        if previous == key { return; }
        let lookup = |key: Option<(&str, bool)>| match key {
            Some((name, night)) => &self.sound_constants["ambient"][name][if night { "night" } else { "day" }],
            None => &self.sound_constants["music"]["combat"]["ambient"],
        };
        let info = lookup(key);
        let unchanged = info == lookup(previous);
        self.current_ambient = key.map(|(name, night)| (name.to_owned(), night));
        //晴转多云和雨中跨昼夜可能沿用同一曲表，保留选中的采样和播放进度。
        if unchanged { return; }
        let fade_ms = self.sound_constants["default_fade_in"].as_u64().unwrap_or(0);
        match PendingPlaylist::prepare(assets, &self.media, info, fade_ms) {
            Ok(pending) => self.pending_ambient = Some(pending),
            Err(err) => self.finish_ambient(Err(err)),
        }
        self.poll_music();
    }

    //背景乐和环境声独立就绪，已缓存的曲目在请求当帧提交。
    pub(super) fn poll_music(&mut self) {
        if let Some(result) = self.pending_bgm.as_mut().and_then(|p| p.poll(&mut self.media)) {
            self.finish_bgm(result);
        }
        if let Some(result) = self.pending_ambient.as_mut().and_then(|p| p.poll(&mut self.media)) {
            self.finish_ambient(result);
        }
    }

    //配乐读取失败时保留可在设置中查看的诊断。
    fn finish_bgm(&mut self, result: Result<Playlist, String>) {
        self.pending_bgm = None;
        self.last_error = None;
        let playlist = result.unwrap_or_else(|err| {
            let message = lang::trf("client.audio.could_play_because", &[format_args!("{}", self.current_bgm.unwrap().label()), format_args!("{err}")]);
            log::error!("{message}");
            self.last_error = Some(message);
            Playlist::silence(self.sound_constants["default_fade_in"].as_u64().unwrap_or(0))
        });
        if let Some(tx) = &self.tx { let _ = tx.send(MixerCmd::SetBgm(playlist)); }
    }

    //天气变化只切换环境声道。
    fn finish_ambient(&mut self, result: Result<Playlist, String>) {
        self.pending_ambient = None;
        let playlist = result.unwrap_or_else(|err| {
            log::warn!("{}", lang::trf("client.audio.environment_sound_could_play_because", &[format_args!("{:?}", self.current_ambient), format_args!("{err}")]));
            Playlist::silence(self.sound_constants["default_fade_in"].as_u64().unwrap_or(0))
        });
        if let Some(tx) = &self.tx { let _ = tx.send(MixerCmd::SetAmbient(playlist)); }
    }

    //在进入相应的游戏小时后只提示一次，读档、战斗及跨日跳转不补播。
    fn update_clock(&mut self, world: &GameWorld, calendar: &sh_assets::vanilla::VanillaConstants, in_combat: bool) {
        let hour = u64::from(world.calendar.elapsed_days) * 24 + world.calendar.hour as u64;
        let Some(last) = self.last_hour.replace(hour) else { return };
        if in_combat || hour != last + 1 { return; }
        let clock = (hour % 24) as f32;
        if clock == calendar.sunrise_start {
            let roosters = &self.stingers.rooster;
            if !roosters.is_empty() { self.play_stinger(roosters.get(choose_index(roosters.len()))); }
            self.play_stinger(self.stingers.daybreak.as_ref());
        } else if clock == calendar.sunset_hour {
            self.play_stinger(self.stingers.owl.as_ref());
            self.play_stinger(self.stingers.nightfall.as_ref());
        }
    }

    //场景声源随相机和动作更新，配乐只在昼夜、威胁、王国或剧情状态变化时切换。
    pub fn sync_world_audio(&mut self, world: &GameWorld, motion: &crate::motion::RenderMotion, assets: &AssetDatabase, local_player: u8) {
        let now = Instant::now();
        //暂停和继续立即同步，避免短音在等待下一次场景更新时继续播放。
        if self.tx.is_none() || (self.scene.paused == world.paused && self.current_bgm.is_some_and(|t| t != BgmTrack::Title)
            && now.duration_since(self.last_sync) < Duration::from_millis(60)) {
            return;
        }
        self.last_sync = now;
        let _timing = sh_assets::profile::subsystem("client.audio.scene_audio", concat!(module_path!(), "::sync_world_audio"));
        self.last_played.retain(|_, time| now.duration_since(*time) < Duration::from_secs(1));
        self.scene.sync(world, motion, self.tx.as_ref());

        let battle = world.town(local_player).in_combat();
        let titan = world.weather == WeatherKind::Titanstorm;
        let festival = world.town_celebrating(local_player);
        if battle || titan || festival {
            self.combat_ends_at = None;
        } else if self.current_bgm == Some(BgmTrack::Combat) {
            let ms = self.sound_constants["music"]["combat"]["kill_combat_music"]["fade_in"]
                .as_u64().unwrap_or(0);
            self.combat_ends_at = Some(now + Duration::from_millis(ms));
        }
        if self.combat_ends_at.is_some_and(|end| now >= end) {
            self.combat_ends_at = None;
            self.play_stinger(self.stingers.victory.as_ref());
        }
        let fighting = battle || self.combat_ends_at.is_some();
        let calendar = &assets.vanilla.constants;
        self.update_clock(world, calendar, fighting);
        let night = !(calendar.sunrise_end..calendar.sunset_hour).contains(&world.calendar.hour);
        let slot = world.players.iter().find(|p| p.player_id == local_player).and_then(|p| p.kingdom_profile);
        let seasonal = world.festival_music(local_player, night).map(|(n, cue)| BgmTrack::Seasonal(n, cue));
        use sh_assets::encounters::festival::Music;
        let track = if titan {
            BgmTrack::Titan
        } else if let Some(index) = world.concert_track(local_player) {
            BgmTrack::Instrument(index)
        } else if let Some(track @ BgmTrack::Seasonal(_, Music::Invasion | Music::Boss | Music::Celebration)) = seasonal {
            track
        } else if festival {
            BgmTrack::Festival(slot)
        } else if battle {
            BgmTrack::Combat
        } else if fighting {
            BgmTrack::CombatEnding
        } else if let Some(index) = world.active_instrument(local_player) {
            BgmTrack::Instrument(index)
        } else if let Some(track) = seasonal {
            track
        } else {
            let kingdom = world.player_kingdom(local_player);
            let tier = self.pending_tier.map_or_else(|| world.city_tier(local_player), |n| n.saturating_sub(1));
            use crate::settings::Soundtrack;
            match self.soundtrack {
                Soundtrack::Candledark if world.ace_enabled() => BgmTrack::Theme("candledark", night),
                Soundtrack::Frostfeast if world.ace_enabled() => BgmTrack::Theme("frostfeast", night),
                _ => BgmTrack::InGame(kingdom, slot, tier.clamp(1, 3), night),
            }
        };
        self.set_bgm_track(track, assets);
        let ambient = if fighting { None } else {
            world.weather_definition(world.weather).ambient_sound_key.as_deref().map(|key| (key, night))
        };
        self.set_ambient(ambient, assets);
    }
}

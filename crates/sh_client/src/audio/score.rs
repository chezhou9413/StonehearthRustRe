use std::time::{Duration, Instant};

use serde_json::Value;
use sh_assets::{AssetDatabase, palette::BiomeKind};
use sh_sim::{GameWorld, KingdomKind, WeatherKind};

use super::{AudioEngine, MixerCmd, Scope, SfxKind, music::{PendingPlaylist, Playlist}};

//当前背景曲表。城镇使用本地王国、等级和昼夜选择，不用季节拼文件名。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BgmTrack {
    Title,
    InGame(KingdomKind, u8, bool),
    Combat,
    CombatEnding,
    Titan,
    Festival,
}

impl BgmTrack {
    //取出已合并王国模组覆盖的曲表，仅在缺少整个王国定义时使用原版默认王国。
    fn info(self, music: &Value) -> &Value {
        match self {
            Self::Title => &music["title"],
            Self::Combat => &music["combat"]["combat_playlist"],
            Self::CombatEnding => &music["combat"]["kill_combat_music"],
            Self::Titan => &music["titanstorm"],
            Self::Festival => &music["celebration"],
            Self::InGame(kingdom, tier, night) => {
                let kingdom_uri = match kingdom {
                    KingdomKind::Ascendancy => "stonehearth:kingdoms:ascendancy",
                    KingdomKind::RayyasChildren => "rayyas_children:kingdoms:rayyas_children",
                    KingdomKind::NorthernAlliance => "northern_alliance:kingdoms:northern_alliance",
                };
                let kingdoms = &music["kingdoms"];
                let data = kingdoms.get(kingdom_uri).unwrap_or_else(|| {
                    log::warn!("曲表缺少王国 {kingdom_uri}，按原版规则使用优势王国曲表");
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
            Self::Title => "主标题原声".into(),
            Self::Combat => "战斗配乐".into(),
            Self::CombatEnding => "战斗结束".into(),
            Self::Titan => "泰坦风暴".into(),
            Self::Festival => "城镇庆典".into(),
            Self::InGame(kingdom, tier, night) => format!(
                "{} · T{tier} {}主题曲", kingdom.short_label(), if night { "夜晚" } else { "白昼" }
            ),
        }
    }
}

//对应原版各天气定义的 ambient_sound_key。
fn weather_key(weather: WeatherKind, biome: BiomeKind) -> &'static str {
    match weather {
        WeatherKind::Sunny if biome == BiomeKind::Desert => "sunny_desert",
        WeatherKind::Cloudy if biome == BiomeKind::Desert => "cloudy_desert",
        WeatherKind::Lucky if biome == BiomeKind::Desert => "lucky_desert",
        WeatherKind::Sunny => "sunny",
        WeatherKind::Cloudy => "cloudy",
        WeatherKind::Lucky => "lucky",
        WeatherKind::Blizzard => "blizzard",
        WeatherKind::Snow | WeatherKind::SnowSunny => "snow",
        WeatherKind::Thunderstorm => "thunderstorm",
        WeatherKind::Titanstorm => "titanstorm",
        WeatherKind::Rain | WeatherKind::RainSunny => "rain",
        WeatherKind::Sandstorm | WeatherKind::Sandy => "sandstorm",
        WeatherKind::Foggy => "foggy",
        WeatherKind::Windy => "windy",
    }
}

impl AudioEngine {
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
        self.festival_until = None;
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
        let info = track.info(&self.sound_constants["music"]);
        let fade_ms = self.sound_constants["default_fade_in"].as_u64().unwrap_or(0);
        self.current_bgm = Some(track);
        match PendingPlaylist::prepare(assets, &self.media, info, fade_ms) {
            Ok(pending) => self.pending_bgm = Some(pending),
            Err(err) => self.finish_bgm(Err(err)),
        }
        self.poll_music();
    }

    //环境声与音乐各自淡入淡出，战斗中遵循空曲目的渐弱配置。
    fn set_ambient(&mut self, key: Option<(&'static str, bool)>, assets: &AssetDatabase) {
        if self.current_ambient == key { return; }
        let info = match key {
            Some((name, night)) => &self.sound_constants["ambient"][name][if night { "night" } else { "day" }],
            None => &self.sound_constants["music"]["combat"]["ambient"],
        };
        let fade_ms = self.sound_constants["default_fade_in"].as_u64().unwrap_or(0);
        self.current_ambient = key;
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
            let message = format!("{}无法播放，原因是 {err}", self.current_bgm.unwrap().label());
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
            log::warn!("环境声 {:?} 无法播放，原因是 {err}", self.current_ambient);
            Playlist::silence(self.sound_constants["default_fade_in"].as_u64().unwrap_or(0))
        });
        if let Some(tx) = &self.tx { let _ = tx.send(MixerCmd::SetAmbient(playlist)); }
    }

    //在进入相应的游戏小时后只提示一次，读档、战斗及跨日跳转不补播。
    fn update_clock(&mut self, world: &GameWorld, in_combat: bool) {
        let hour = u64::from(world.calendar.elapsed_days) * 24 + world.calendar.hour as u64;
        let Some(last) = self.last_hour.replace(hour) else { return };
        if in_combat || hour != last + 1 { return; }
        let pair = match hour % 24 {
            5 => [SfxKind::Rooster, SfxKind::Daybreak],
            22 => [SfxKind::Owl, SfxKind::Nightfall],
            _ => return,
        };
        for kind in pair {
            self.play_internal(kind, [0.5; 2], 0.0, None, Scope::World);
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
        let _timing = sh_assets::profile::subsystem("场景音频", concat!(module_path!(), "::sync_world_audio"));
        self.last_played.retain(|_, time| now.duration_since(*time) < Duration::from_secs(1));
        self.scene.sync(world, motion, self.tx.as_ref());

        let battle = world.town(local_player).in_combat();
        let titan = world.weather == WeatherKind::Titanstorm;
        let festival = world.campaigns.titan.celebrating() || self.festival_until.is_some_and(|end| now < end);
        if battle || titan || festival {
            self.combat_ends_at = None;
        } else if self.current_bgm == Some(BgmTrack::Combat) {
            let ms = self.sound_constants["music"]["combat"]["kill_combat_music"]["fade_in"]
                .as_u64().unwrap_or(0);
            self.combat_ends_at = Some(now + Duration::from_millis(ms));
        }
        if self.combat_ends_at.is_some_and(|end| now >= end) {
            self.combat_ends_at = None;
            self.play_internal(SfxKind::CombatFinished, [1.0; 2], 0.0, None, Scope::World);
        }
        let fighting = battle || self.combat_ends_at.is_some();
        self.update_clock(world, fighting);
        let night = !(7.0..22.0).contains(&world.calendar.hour);
        let track = if titan {
            BgmTrack::Titan
        } else if festival {
            BgmTrack::Festival
        } else if battle {
            BgmTrack::Combat
        } else if fighting {
            BgmTrack::CombatEnding
        } else {
            let kingdom = world.player_kingdom(local_player);
            let tier = self.pending_tier.map_or_else(|| world.city_tier(local_player), |n| n.saturating_sub(1));
            BgmTrack::InGame(kingdom, tier.clamp(1, 3), night)
        };
        self.set_bgm_track(track, assets);
        self.set_ambient((!fighting).then(|| (weather_key(world.weather, world.biome), night)), assets);
    }
}

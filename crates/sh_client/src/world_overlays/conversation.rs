use sh_assets::i18n::ExpectText as _;
use std::borrow::Cow;

use sh_assets::{AssetDatabase, defs::ResourceCatalog};
use sh_sim::{Citizen, survival::{ConversationCue, Preference, TalkSubject}};

const BASE: &str = "stonehearth/data/horde/materials/thoughts/conversation";

//话题按物品、动物、天气和专用模型分别取材，不将气泡图案写进联机协议。
fn artwork(subject: TalkSubject, resources: &ResourceCatalog) -> Cow<'_, str> {
    let name = match subject {
        TalkSubject::Item(id) => {
            let item = resources.get(id);
            return Cow::Borrowed(item.icon_path.as_deref().unwrap_or(&item.qb_path));
        }
        TalkSubject::Animal(kind) => return Cow::Borrowed(kind.qb_path(resources)),
        TalkSubject::Weather(weather) => {
            let key = weather.i18n_key().trim_start_matches("weather.");
            let dir = match key {
                "rain_sunny" => "rain",
                "snow_sunny" => "snow",
                "sandy" => "sandstorm",
                _ => key,
            };
            return format!("stonehearth/data/weather/{dir}/{key}_subject.png").into();
        }
        TalkSubject::Building => "building",
        TalkSubject::Mining => "mining",
        TalkSubject::Darkness => "darkness",
        TalkSubject::Death => "death",
        TalkSubject::Town => "town_status",
        TalkSubject::Cult => "cult",
        TalkSubject::RabbitStatue => return "stonehearth/entities/rabbit/rabbit_statue/rabbit_statue_01.qb".into(),
        TalkSubject::Hestia(index) => {
            let topic = &resources.vanilla.as_ref().expect_text("client.world_overlays.subject_needs_visit_definition").hestia.subjects[index as usize];
            return Cow::Borrowed(&topic.art);
        }
    };
    format!("stonehearth/entities/subjects/{name}/{name}.qb").into()
}

//居民之间用中性框提问，对宠物说话时直接表达态度，回应时优先用物品偏好框。
pub(super) fn layers<'a>(c: &Citizen, assets: &'a AssetDatabase, cue: ConversationCue) -> (String, Cow<'a, str>) {
    let resources = &assets.resources;
    let (frame, image) = match cue {
        ConversationCue::Subject(subject, attitude) => {
            let frame = match attitude { 1 => "positive", -1 => "negative", _ => "neutral" };
            (frame, artwork(subject, resources))
        }
        ConversationCue::Reaction(subject, attitude) => {
            let pref = match subject {
                TalkSubject::Item(id) => c.preferences.item_preference(id),
                _ => None,
            };
            let frame = match pref {
                Some(Preference::Love) => "positive_love",
                Some(Preference::Like) => "positive_like",
                Some(Preference::Dislike) => "negative_dislike",
                None if attitude > 0 => "positive",
                None if attitude < 0 => "negative",
                None => "neutral",
            };
            (frame, artwork(subject, resources))
        }
        cue => {
            let glyph = match cue {
                ConversationCue::Question => "question",
                ConversationCue::Exclamation => "exclamation",
                _ => "ellipses",
            };
            ("neutral", format!("{BASE}/foreground/bridge_{glyph}.tga").into())
        }
    };
    (format!("{BASE}/{frame}_empty_512.png"), image)
}

use sh_assets::i18n as lang;
use super::{GOLD, skin};
use crate::ui_assets::UiTextures;
use egui::{Align2, Color32, Label, RichText, Sense, TextWrapMode, Ui, Vec2};
use sh_assets::AssetDatabase;
use sh_assets::i18n::t;
use sh_sim::buffs::BuffKind;
use sh_sim::{GameWorld, TitanGaryStage, TownBannerBuff, TownProgression};

const MUTED: Color32 = Color32::from_rgb(214, 198, 170);

//按加成说明中的段落和项目符号排版。
fn bonus(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, icon: &str, title: &str, desc: &str) {
    ui.horizontal(|ui| {
        let (slot, _) = ui.allocate_exact_size(Vec2::splat(54.0), Sense::hover());
        if let Some(img) = tex.get_or_load_icon(ui.ctx(), assets, icon) {
            skin::icon(ui, &img, slot, Color32::WHITE);
        }
        let (text, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 50.0), Sense::hover());
        skin::caption(ui, text, Align2::LEFT_CENTER, title, 22.0, GOLD);
    });
    let body = desc.replace("<i>", "").replace("</i>", "").replace("<ul>", "")
        .replace("</ul>", "").replace("<li>", "\n  •  ").replace("</li>", "");
    ui.label(RichText::new(body).size(17.0));
    ui.add_space(9.0);
}

//展示当前生效祝福的小图标、实际说明，以及周期效果的下一次触发倒计时。
fn draw_blessing(
    ui: &mut Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    world: &GameWorld,
    kind: BuffKind,
    prefix: Option<&str>,
    next_minutes: Option<u32>,
) {
    let title = match prefix {
        Some(tag) => format!("{tag} · {}", kind.label()),
        None => kind.label().to_owned(),
    };
    let icon = kind.town_bonus_icon(&world.resources);
    let desc = kind.town_bonus_description(&world.resources);
    ui.horizontal_top(|ui| {
        let (slot, _) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
        if let Some(img) = tex.get_or_load_icon(ui.ctx(), assets, icon) {
            skin::icon(ui, &img, slot, Color32::WHITE);
        }
        ui.vertical(|ui| {
            ui.add(Label::new(RichText::new(title).size(17.0).strong().color(GOLD)).wrap());
            if !desc.is_empty() {
                ui.add(Label::new(RichText::new(desc).size(15.0)).wrap());
            }
            if let Some(minutes) = next_minutes {
                let wait = if minutes == 0 {
                    lang::tr("ui.hud.next_cycle_effects_coming_force").to_owned()
                } else {
                    lang::trf("ui.hud.next_periodic_effects_minute", &[format_args!("{minutes}")])
                };
                ui.add(Label::new(RichText::new(wait).size(14.0).color(MUTED)).wrap());
            }
        });
    });
    ui.add_space(6.0);
}

//选择的旗帜、炉火、神龛和泰坦胜利分别留在加成页，显示当前城镇的实时收益。
pub(super) fn draw(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, owner: u8) {
    ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
    let town = world.town(owner);
    let city = &town.town_progression;
    let mut has_banner = false;
    for (blessing, kind) in [(TownBannerBuff::Vitality, "nature"), (TownBannerBuff::Cunning, "guardian"),
        (TownBannerBuff::Strength, "might")] {
        if !town.has_banner(blessing) { continue; }
        has_banner = true;
        let base = format!("stonehearth.entities.gizmos.town_banner_{kind}.town_banner_{kind}_ghost");
        let path = format!("stonehearth/entities/gizmos/town_banner_{kind}/town_banner_{kind}.png");
        bonus(ui, tex, assets, &path, &t(&format!("{base}.display_name")), &t(&format!("{base}.town_bonus_description")));
    }
    let kingdom = world.player_kingdom(owner);
    if let Some(path) = city.tier2_hearth {
        let key = ["cheer", "makers", "glory"][path as usize];
        let spec = TownProgression::upgrade_choices(kingdom, 2)[path as usize];
        let desc = t(&format!("stonehearth.data.gm.campaigns.town_progression.hearth_choice.{key}.description"));
        bonus(ui, tex, assets, spec.icon_path, spec.name, &desc);
        let worth = world.immigration_bonus(owner);
        if path == 0 && let Some(day) = town.cheer_day {
            draw_blessing(ui, tex, assets, world, day, Some(lang::tr("ui.hud.today_s_blessing")), world.cheer_next_minutes(owner));
            ui.colored_label(GOLD, lang::trf("ui.hud.net_value_immigration_audits_2", &[format_args!("{worth}")]));
        } else {
            let effect = match path {
                0 => lang::tr("ui.hud.blessed_m").to_owned(),
                1 => lang::trf("ui.hud.daily_interest_current_gold_coins", &[format_args!("{}", (world.shop_gold(owner) / 20).min(300))]),
                _ => lang::trf("ui.hud.honour_level", &[format_args!("{}", city.glory_level)]),
            };
            ui.colored_label(GOLD, lang::trf("ui.hud.net_value_immigration_audits", &[format_args!("{effect}"), format_args!("{worth}")]));
        }
        ui.add_space(10.0);
    }
    if let Some(path) = city.tier3_shrine && let Some(p) = world.town_campaign(owner) {
        if let Some(card) = p.trials.choices[2].iter().find(|c| c.path == path) {
            bonus(ui, tex, assets, &card.icon, &card.name, &card.description);
        }
    } else if let Some(path) = city.tier3_shrine {
        let key = ["deity", "guildmaster", "valor"][path as usize];
        let spec = TownProgression::upgrade_choices(kingdom, 3)[path as usize];
        let desc = if kingdom == sh_sim::KingdomKind::Ascendancy {
            t(&format!("stonehearth.data.gm.campaigns.town_progression.shrine_choice.{key}.description"))
        } else { spec.buff_summary.to_owned() };
        bonus(ui, tex, assets, spec.icon_path, spec.name, &desc);
        if let Some(buff) = world.shrine_blessing(owner) {
            draw_blessing(ui, tex, assets, world, buff, None, None);
            ui.add_space(4.0);
        }
    }
    if world.titan_stage(owner) == TitanGaryStage::Defeated {
        let key = "stonehearth.data.gm.campaigns.titan.titan_defeated_town_bonus";
        bonus(ui, tex, assets, "stonehearth/data/buffs/mood/jubilant/jubilant.png",
            &t(&format!("{key}.name")), &t(&format!("{key}.description")));
    } else if !has_banner && city.tier2_hearth.is_none() {
        ui.label(lang::tr("ui.hud.when_town_set_up_increase"));
    }
}

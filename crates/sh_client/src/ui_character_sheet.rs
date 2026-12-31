use sh_assets::i18n as lang;
use egui::{Align2, Color32, Context, FontId, Painter, Pos2, Rect, RichText, Sense, Vec2};
use sh_assets::AssetDatabase;
use sh_assets::i18n::t;
use sh_sim::{GameWorld, JobId, TraitId};

use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{VanillaBarStyle, control_font, vanilla_progress_bar};
use crate::ui_shell_kit::{
    paint_gui_title, paint_gui_well, paint_gui_window, paint_outlined_text,
    sh_clipped_child, sh_close_button, sh_flat_button,
    ui_icon_contain,
};

mod appeal;
mod equipment;
mod header;
pub(crate) use header::name_field;
mod morale;
mod titles;
pub(crate) mod pet;

const IMAGES: &str = "stonehearth/ui/game/character_sheets/citizen_character_sheet/images";

//按实际字宽截断档案单行文本，给省略号预留位置。
fn fit_text(painter: &Painter, text: &str, font: &FontId, max_width: f32) -> String {
    if max_width <= 8.0 { return String::new(); }
    if painter.layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE).size().x <= max_width {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let mut candidate: String = chars[..mid].iter().collect();
        candidate.push('…');
        if painter.layout_no_wrap(candidate, font.clone(), Color32::WHITE).size().x <= max_width { lo = mid; }
        else { hi = mid - 1; }
    }
    let mut out: String = chars[..lo].iter().collect();
    out.push('…');
    out
}

//读取人物档案的语言条目。
fn text(key: &str) -> String {
    t(&format!("stonehearth.ui.game.citizen_character_sheet.{key}"))
}

//开局名册、居民列表和档案按同一顺序显示基础与扩展特质，同一标识只展示一次。
pub(crate) fn trait_rows<'a>(traits: &'a [TraitId], extra: &'a [String], assets: &'a AssetDatabase)
    -> impl Iterator<Item = (&'a str, &'a str, Option<&'a str>)> {
    let base = traits.iter().map(|t| (t.label(), t.description(), Some(t.icon_path())));
    let extended = extra.iter().filter_map(move |uri| {
        if traits.iter().any(|t| t.uri() == uri) { return None; }
        let t = assets.vanilla.traits_thoughts.get_trait(uri)?;
        Some((t.display_name.as_str(), t.description.as_str(), t.icon_path.as_deref()))
    });
    base.chain(extended)
}

//特质定义由所有居民共用，显示时才代入名册或档案中的当前姓名。
pub(crate) fn trait_description(template: &str, resident: &str) -> String {
    template.replace("[name(i18n_data.entity)]", resident)
}

//名册、居民列表和档案只在悬停时生成特质提示。
pub(crate) fn trait_tooltip(response: egui::Response, resident: &str, label: &str, description: &str) {
    response.on_hover_ui(|ui| {
        ui.strong(label);
        ui.label(trait_description(description, resident));
    });
}

//按控件尺寸绘制档案素材。
fn image(ui: &egui::Ui, tex: &mut UiTextures, assets: &AssetDatabase, name: &str, rect: Rect) {
    if let Some(img) = tex.get_or_load_icon(ui.ctx(), assets, &format!("{IMAGES}/{name}.png")) {
        let height = if name == "thoughts_parchment" { rect.height() * 1.02 } else { rect.height() };
        let area = Rect::from_min_size(rect.min, Vec2::new(rect.width(), height));
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).image(img.id(), area, uv, Color32::WHITE);
    }
}

//由世界和伴宠编号固定救助关系，打开档案或读档不会重新抽取。
fn companion_row(ui: &mut egui::Ui, world: &GameWorld, owner: &str, pet: &sh_sim::WildCritter) -> bool {
    let species = sh_sim::survival::TalkSubject::Animal(pet.kind).label(&world.resources);
    let owner_saved_pet = (world.world_seed ^ pet.id).wrapping_mul(0x9e37_79b1) >> 31 == 0;
    let story = if owner_saved_pet {
        lang::trf("ui.character_sheet.i_saved_one_once_they", &[format_args!("{owner}"), format_args!("{species}")])
    } else {
        lang::trf("ui.character_sheet.one_i_saved_they_ve", &[format_args!("{species}"), format_args!("{owner}")])
    };
    ui.horizontal_wrapped(|ui| {
        let name = pet.pet_name().unwrap_or(species);
        ui.label(RichText::new(format!("★ {} · {name}", TraitId::AnimalCompanion.label())).color(Color32::GOLD))
            .on_hover_text(story);
        ui.button(lang::tr("ui.character_sheet.locate_pet")).clicked()
    }).inner
}

//居民档案按六个页签展示，标题拖动与内容滚动分别处理。
pub fn draw_citizen_character_sheet(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    world: &GameWorld,
    ui_state: &mut UiState,
    tool: &mut crate::ui::ToolMode,
    actions: &mut UiActions,
) {
    let Some(cid) = ui_state.character_sheet_citizen_id else {
        return;
    };
    let Some(c) = world.citizens.by_id(cid) else {
        ui_state.character_sheet_citizen_id = None;
        return;
    };

    use crate::ui_mods::panels;
    let panel = &assets.ui.panels["stonehearth:ui:citizen"];
    let subject = c.job.alias(&world.resources);
    if let Some(open) = panels::takeover(ctx, tex, assets, world, &panel.id, cid, subject, actions) {
        if !open { ui_state.character_sheet_citizen_id = None; }
        return;
    }
    let header_extra = if c.owner == world.viewer && assets.ui.slots.contains_key("slot:citizen_header") { 48.0 } else { 0.0 };
    crate::ui_game_skin::fitted_area(
        ctx, "sh_citizen_character_sheet", Vec2::new(724.0, 850.0 + header_extra),
        crate::ui_game_skin::WindowPosition::TitleDrag(panel.style.position.unwrap_or([10.0, 10.0]).into()),
        |ui, win_r| {
            paint_gui_window(ui.painter(), ctx, tex, assets, win_r, 1.0);
            paint_gui_title(
                ui.painter(),
                ctx,
                tex,
                assets,
                Rect::from_min_size(win_r.min + Vec2::new(14.0, 8.0), Vec2::new(win_r.width() - 28.0, 38.0)),
                &titles::heading(world, c),
                16.5,
                1.0,
            );
            let close_r = Rect::from_min_size(Pos2::new(win_r.right() - 42.0, win_r.top() + 12.0), Vec2::splat(26.0));
            if sh_close_button(ui, tex, close_r) {
                ui_state.character_sheet_citizen_id = None;
                actions.closed_menu = true;
            }

            header::draw(ui, tex, assets, world, c, ui_state, tool, actions, win_r);
            if header_extra > 0.0 {
                let r = Rect::from_min_size(win_r.min + Vec2::new(24.0, 343.0), Vec2::new(676.0, header_extra));
                sh_clipped_child(ui, r, |ui| {
                    use crate::ui_mods::slots::{self, Detail};
                    egui::ScrollArea::vertical().id_salt("extra_header").show(ui, |ui| {
                        slots::draw(ui, tex, assets, world, cid, subject, Detail {
                            slot: "slot:citizen_header", kind: "citizen", ..Default::default()
                        }, actions);
                    });
                });
            }
            let tab_y = win_r.top() + 348.0 + header_extra;
            let mut tabs = ["morale_title", "attributes", "equipment", "backpack_tab_name", "abilities", "appeal"].map(text).to_vec();
            if !world.resources.titles.population.is_empty() { tabs.push(lang::tr("ui.character_sheet.titles").into()); }
            let visible = panels::tabs(panel, subject, tabs.len());
            let Some((first, _)) = visible.clone().next() else { return };
            if !visible.clone().any(|(id, _)| ui_state.character_sheet_tab == id) { ui_state.character_sheet_tab = first; }
            let width = 690.0 / visible.clone().count() as f32;
            for (column, (id, w)) in visible.clone().enumerate() {
                let tr = Rect::from_min_size(Pos2::new(win_r.left() + 18.0 + column as f32 * width, tab_y), Vec2::new(width - 4.0, 38.0));
                let label = if w.title.is_empty() { tabs[id as usize].as_str() } else { lang::label(&w.title) };
                let title = if w.icon.is_empty() { label } else { "" };
                let button = sh_flat_button(ui, ctx, tex, assets, tr, title, 16.0, 0.95, true);
                panels::tab_icon(ui, tex, assets, tr, w);
                if button.on_hover_text(label).clicked() {
                    panels::click(assets, world, panel, w, cid, actions);
                    ui_state.character_sheet_tab = id;
                    actions.small_click = true;
                }
                if ui_state.character_sheet_tab == id {
                    ui.painter().line_segment([tr.left_top(), tr.right_top()], egui::Stroke::new(3.0_f32, Color32::GOLD));
                }
            }
            let body_r = Rect::from_min_size(win_r.min + Vec2::new(10.0, 400.0 + header_extra), Vec2::new(704.0, 430.0));
            if ui_state.character_sheet_tab == 0 {
                morale::draw(ui, tex, assets, world, c, body_r, actions);
                return;
            }
            paint_gui_well(ui.painter(), ctx, tex, assets, body_r);
            sh_clipped_child(ui, body_r.shrink(14.0), |ui| {
                if let Some((_, tab)) = visible.into_iter().find(|(id, w)| *id == ui_state.character_sheet_tab && w.native.is_none()) {
                    panels::content(ui, tex, assets, world, panel, Some(tab), cid, subject, actions);
                    return;
                }
                egui::ScrollArea::vertical().id_salt(("sheet", cid, ui_state.character_sheet_tab))
                    .auto_shrink([false, false]).show(ui, |ui| match ui_state.character_sheet_tab {
                1 => {
                    let atk = world.attack_power(c);
                    let def = world.defense(c);
                    //三围图标、描边数字与数值条。
                    ui.horizontal(|ui| {
                        for (icon_p, lbl, val, col, bar_style) in [
                            (
                                "stonehearth/ui/game/images/mind_stat.png",
                                t("ui.sheet.mind"),
                                c.condition_mind(&world.resources),
                                Color32::from_rgb(0x4b, 0xf6, 0x00),
                                VanillaBarStyle::Exp,
                            ),
                            (
                                "stonehearth/ui/game/images/body_stat.png",
                                t("ui.sheet.body"),
                                c.condition_body(&world.resources),
                                Color32::from_rgb(0xff, 0x40, 0x5b),
                                VanillaBarStyle::Danger,
                            ),
                            (
                                "stonehearth/ui/game/images/spirit_stat.png",
                                t("ui.sheet.spirit"),
                                c.condition_spirit(&world.resources),
                                Color32::from_rgb(0x00, 0xb9, 0xf6),
                                VanillaBarStyle::Meter,
                            ),
                        ] {
                            ui.group(|ui| {
                                ui.horizontal(|ui| {
                                    if let Some(ic) = tex.get_or_load_icon(ctx, assets, icon_p) {
                                        ui_icon_contain(ui, &ic, Vec2::new(34.0, 36.0));
                                    }
                                    ui.vertical(|ui| {
                                        let (num_r, _) = ui.allocate_exact_size(Vec2::new(124.0, 22.0), Sense::hover());
                                        paint_outlined_text(
                                            ui.painter(),
                                            num_r.left_center(),
                                            Align2::LEFT_CENTER,
                                            &format!("{lbl}  {val} / 6"),
                                            control_font(17.0),
                                            col,
                                            1.6,
                                        );
                                        vanilla_progress_bar(
                                            ui,
                                            tex,
                                            assets,
                                            Vec2::new(124.0, 12.0),
                                            (val as f32 / 6.0).clamp(0.0, 1.0),
                                            bar_style,
                                            None,
                                        );
                                    });
                                });
                            });
                        }
                    });
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(lang::trf("ui.character_sheet.courage_curiosity_genius_fiber_physical", &[format_args!("{:.0}", c.diligence(world)),
                                format_args!("{:.0}", c.curiosity(world)),
                                format_args!("{:.0}", c.inventiveness(&world.resources)),
                                format_args!("{:.0}", c.muscle(world)),
                                format_args!("{:.0}", c.stamina(world)),
                                format_args!("{:.0}", c.movement_stat(world))]))
                        .size(12.5)
                        .color(Color32::from_rgb(208, 202, 186)),
                    );
                    ui.label(
                        RichText::new(lang::trf("ui.character_sheet.courage_will_mercy_inspired_social", &[format_args!("{:.0}", c.courage(world)),
                                format_args!("{:.0}", c.willpower(world)),
                                format_args!("{:.0}", c.compassion(world)),
                                format_args!("{:+.0}", c.inspiration(world)),
                                format_args!("{:.0}", c.social_satisfaction),
                                format_args!("{}", world.resources.social_rules().human.maximum)]))
                        .size(12.5)
                        .color(Color32::from_rgb(208, 202, 186)),
                    );
                    ui.add_space(8.0);
                    let stats_row = ui.label(
                        RichText::new(lang::trf("ui.character_sheet.speed_work", &[format_args!("{}", t("ui.sheet.attack")),
                                format_args!("{:.1}", atk),
                                format_args!("{}", t("ui.sheet.defense")),
                                format_args!("{:.1}", def),
                                format_args!("{:.2}", c.effective_move_speed(world)),
                                format_args!("{:.0}", c.effective_work_speed(world) * 100.0)]))
                        .size(14.0)
                        .color(Color32::WHITE),
                    );
                    //锻造单独显示等级加成，远程职业显示主手实际距离。
                    if c.job == JobId::Blacksmith {
                        let per_level = world.resources.careers.blacksmith_speed_per_level * 100.0;
                        ui.label(lang::trf("ui.character_sheet.forging_speed", &[format_args!("{:.0}", per_level * f32::from(c.job_level)),
                            format_args!("{per_level:.0}")]));
                    } else if c.job == JobId::Archer {
                        stats_row.on_hover_text(lang::trf("ui.character_sheet.range_blocks_ignore_target_armor", &[format_args!("{:.1}", world.attack_range(c)),
                                format_args!("{:.0}", world.armor_pierce(c) * 100.0)]));
                    } else if c.job == JobId::Cleric {
                        if let Some(heal) = c.cleric_treatment(world) {
                            stats_row.on_hover_text(lang::trf("ui.character_sheet.distance_blocks_unrecovered_little_life", &[format_args!("{:.1}", heal.range), format_args!("{:.0}", heal.amount)]));
                        } else {
                            stats_row.on_hover_text(lang::tr("ui.character_sheet.master_t_treat_him_now"));
                        }
                    }
                    ui.add_space(8.0);
                    let companion = TraitId::AnimalCompanion;
                    if c.owner == world.viewer && world.resources.activities.training.values()
                        .any(|t| t.jobs.contains_key(c.job.alias(&world.resources))) {
                        let mut enabled = !c.avoid_training;
                        if ui.checkbox(&mut enabled, lang::tr("ui.character_sheet.use_training_facilities_when_available")).changed() {
                            actions.player_commands.push(sh_sim::PlayerCommand::AllowTraining { citizen_id: c.id, enabled });
                        }
                    }
                    if c.job == JobId::Trapper && c.owner == world.viewer && world.trapping_rules().allowed_pets.is_some()
                        && world.job_definition(c.owner, c.job).is_some_and(|d| d.benefits.get(c.job_level as usize)
                            .is_some_and(|p| p.tame_chance > 0.0)) {
                        let mut enabled = !c.avoid_taming;
                        if ui.checkbox(&mut enabled, lang::tr("ui.character_sheet.allow_tame_small_animals")).on_hover_text(lang::tr("ui.character_sheet.only_prey_collected_after_closing")).changed() {
                            actions.player_commands.push(sh_sim::PlayerCommand::AllowTaming { citizen_id: c.id, enabled });
                        }
                    }
                    if c.has_companion_trait() {
                        if let Some(pet) = world.wild_critters.iter().find(|w| {
                            w.pet_of == Some(c.id) && w.pet.as_ref().is_some_and(sh_sim::PetState::is_companion)
                        }) {
                            if companion_row(ui, world, &c.name, pet) {
                                ui_state.character_sheet_citizen_id = None;
                                ui_state.activate_tool(tool, crate::ui::ToolMode::Select);
                                actions.focus_pos = Some(glam::Vec3::from_array(pet.pos));
                                actions.select_target = Some(crate::ui::SelectedTarget::WildCritter(pet.id));
                                actions.clicked_ui = true;
                                actions.small_click = true;
                            }
                        } else if c.has_trait_uri(companion.uri()) {
                            ui.label(companion.label()).on_hover_text(companion.description());
                        }
                    }
                    for animal in world.wild_critters.iter().filter(|w| w.pet_of == Some(c.id)
                        && w.pet.is_some_and(|p| !p.is_companion())) {
                        let species = sh_sim::survival::TalkSubject::Animal(animal.kind).label(&world.resources);
                        let name = animal.pet_name().unwrap_or(species);
                        if ui.link(lang::trf("ui.character_sheet.pets", &[format_args!("{name}"), format_args!("{species}")])).on_hover_text(lang::tr("ui.character_sheet.click_locate_pet")).clicked() {
                            ui_state.character_sheet_citizen_id = None;
                            ui_state.activate_tool(tool, crate::ui::ToolMode::Select);
                            actions.focus_pos = Some(glam::Vec3::from_array(animal.pos));
                            actions.select_target = Some(crate::ui::SelectedTarget::WildCritter(animal.id));
                            actions.small_click = true;
                        }
                    }
                    if let Some(data) = world.resources.vanilla.as_ref() {
                        for uri in &c.extra_traits {
                            if uri == companion.uri() { continue; }
                            if let Some(tr) = data.traits_thoughts.get_trait(uri) {
                                ui.label(RichText::new(&tr.display_name).strong().color(Color32::GOLD))
                                    .on_hover_ui(|ui| { ui.label(trait_description(&tr.description, &c.name)); });
                            }
                        }
                    }
                    let derived = crate::ui_hud::care::derived_states(world, c);
                    let mut statuses = c.buffs.visible().peekable();
                    if !derived.is_empty() || statuses.peek().is_some() {
                        ui.add_space(8.0);
                        ui.label(RichText::new(lang::tr("ui.character_sheet.status")).size(13.5).strong().color(Color32::from_rgb(162, 236, 255)));
                        for (_, mut label, minutes) in derived {
                            if minutes > 0.0 { label.push_str(&lang::trf("ui.character_sheet.remaining_minutes", &[format_args!("{:.0}", minutes.ceil())])); }
                            ui.label(RichText::new(format!("• {label}")).size(12.5).color(Color32::from_rgb(232, 205, 172)));
                        }
                        for b in statuses {
                            use sh_sim::buffs::BuffKind;
                            let mut label = format!("• {}", b.status_label(&world.resources));
                            if matches!(b.kind, BuffKind::DeityBlessing(_) | BuffKind::WolfBlessing(_) | BuffKind::Cheer(_)) {
                                label.push_str(" · ");
                                label.push_str(&b.kind.town_bonus_description(&world.resources));
                            }
                            if let Some(minutes) = b.remaining_minutes() {
                                label.push_str(&lang::trf("ui.character_sheet.remaining_minutes", &[format_args!("{:.0}", minutes.ceil())]));
                            }
                            ui.label(RichText::new(label).size(12.5).color(Color32::from_rgb(186, 240, 206)));
                        }
                    }
                    ui.add_space(10.0);
                    for tr in &c.traits {
                        if *tr == companion { continue; }
                        ui.label(RichText::new(format!("★ {}", tr.label())).size(13.0).color(Color32::from_rgb(245, 214, 146)))
                            .on_hover_text(tr.description());
                    }
                }
                2 => equipment::draw(ui, tex, assets, world, c, ui_state, actions),
                4 => crate::ui_jobs::perks::abilities(ui, tex, assets, world, c),
                5 => appeal::draw(ui, tex, assets, c),
                6 => titles::draw(ui, world, c, actions),
                _ => {
                    ui.label(RichText::new(lang::tr("ui.character_sheet.distribution_work")).size(14.5).strong().color(Color32::from_rgb(255, 224, 128)));
                    crate::ui_jobs::personal_orders(ui, tex, assets, world, c, actions);
                    if let Some(id) = c.working_for && let Some(p) = world.players.iter().find(|p| p.player_id == id) {
                        ui.label(lang::trf("ui.character_sheet.i_m_towns_work", &[format_args!("{}", p.display_name), format_args!("{}", p.town_name)]));
                    }
                    ui.add_space(10.0);
                    if c.carrying_voxels > 0 && let Some(id) = c.carrying {
                        ui.label(lang::trf("ui.character_sheet.handheld_rest_blocks", &[format_args!("{}", world.resources.get(id).display_name),
                            format_args!("{}", c.carrying_voxels)]));
                    }
                    ui.label(lang::trf("ui.character_sheet.pack_weight", &[format_args!("{}", c.carry_weight(world)), format_args!("{}", c.carry_capacity(world))]));
                    for (label, items) in [(lang::tr("ui.character_sheet.workshops_delivered"), &c.craft_pack), (lang::tr("ui.character_sheet.personal_backpack"), &c.backpack)] {
                        if items.is_empty() { continue; }
                        ui.label(RichText::new(lang::trf("ui.character_sheet.item", &[format_args!("{label}"), format_args!("{}", items.len())])).size(14.5).strong().color(Color32::from_rgb(255, 224, 128)));
                        for it in items {
                            let def = world.resources.get(it.resource_id());
                            if it.build_voxels > 0 {
                                ui.label(lang::trf("ui.character_sheet.rest_blocks", &[format_args!("{}", def.display_name), format_args!("{}", it.build_voxels)]));
                            } else {
                                let text = crate::ui_hud::item::description(it.quality, world.maker_name(it.maker));
                                ui.label(format!("• {} ×{} · {text}", def.display_name, it.stacks_left));
                            }
                        }
                    }
                    if c.backpack.is_empty() && c.craft_pack.is_empty() {
                        ui.weak(lang::tr("ui.character_sheet.backpack_empty"));
                    }
                }
                });
            });
        });
}

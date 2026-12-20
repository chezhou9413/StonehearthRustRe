use egui::{Align2, Color32, Context, Pos2, Rect, RichText, Sense, Vec2};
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
mod morale;
mod titles;
pub(crate) mod pet;

const IMAGES: &str = "stonehearth/ui/game/character_sheets/citizen_character_sheet/images";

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
        format!("{owner}曾救下这只{species}，从此他们形影不离。")
    } else {
        format!("这只{species}曾救过{owner}，从此他们形影不离。")
    };
    ui.horizontal_wrapped(|ui| {
        let name = pet.pet_name().unwrap_or(species);
        ui.label(RichText::new(format!("★ {} · {name}", TraitId::AnimalCompanion.label())).color(Color32::GOLD))
            .on_hover_text(story);
        ui.button("定位伴宠").clicked()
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
    let Some(c) = world.citizens.iter().find(|c| c.id == cid) else {
        ui_state.character_sheet_citizen_id = None;
        return;
    };

    crate::ui_game_skin::fitted_area(
        ctx, "sh_citizen_character_sheet", Vec2::new(724.0, 850.0),
        crate::ui_game_skin::WindowPosition::TitleDrag(egui::pos2(10.0, 10.0)),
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
            if sh_close_button(ui, ctx, tex, assets, close_r) {
                ui_state.character_sheet_citizen_id = None;
                actions.closed_menu = true;
            }

            header::draw(ui, tex, assets, world, c, ui_state, tool, actions, win_r);
            let tab_y = win_r.top() + 348.0;
            let mut tabs = ["morale_title", "attributes", "equipment", "backpack_tab_name", "abilities", "appeal"].map(text).to_vec();
            if !world.resources.titles.population.is_empty() { tabs.push("称号".into()); }
            if ui_state.character_sheet_tab as usize >= tabs.len() { ui_state.character_sheet_tab = 0; }
            let width = 690.0 / tabs.len() as f32;
            for (idx, lbl) in tabs.into_iter().enumerate() {
                let tr = Rect::from_min_size(Pos2::new(win_r.left() + 18.0 + idx as f32 * width, tab_y), Vec2::new(width - 4.0, 38.0));
                if sh_flat_button(ui, ctx, tex, assets, tr, &lbl, 16.0, 0.95, true).clicked() {
                    ui_state.character_sheet_tab = idx as u8;
                    actions.small_click = true;
                }
                if ui_state.character_sheet_tab == idx as u8 {
                    ui.painter().line_segment([tr.left_top(), tr.right_top()], egui::Stroke::new(3.0_f32, Color32::GOLD));
                }
            }
            let body_r = Rect::from_min_size(win_r.min + Vec2::new(10.0, 400.0), Vec2::new(704.0, 430.0));
            if ui_state.character_sheet_tab == 0 {
                morale::draw(ui, tex, assets, world, c, body_r);
                return;
            }
            paint_gui_well(ui.painter(), ctx, tex, assets, body_r);
            sh_clipped_child(ui, body_r.shrink(14.0), |ui| {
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
                        RichText::new(format!(
                            "勤勉 {:.0} · 好奇 {:.0} · 巧思 {:.0}  |  肌力 {:.0} · 体能 {:.0} · 速度 {:.0}",
                            c.diligence(world),
                            c.curiosity(world),
                            c.inventiveness(&world.resources),
                            c.muscle(world),
                            c.stamina(world),
                            c.movement_stat(world),
                        ))
                        .size(12.5)
                        .color(Color32::from_rgb(208, 202, 186)),
                    );
                    ui.label(
                        RichText::new(format!(
                            "勇气 {:.0} · 意志 {:.0} · 慈悲 {:.0} · 灵感 {:+.0}  |  社交 {:.0}/{}",
                            c.courage(world),
                            c.willpower(world),
                            c.compassion(world),
                            c.inspiration(world),
                            c.social_satisfaction,
                            world.resources.social_rules().human.maximum,
                        ))
                        .size(12.5)
                        .color(Color32::from_rgb(208, 202, 186)),
                    );
                    ui.add_space(8.0);
                    let stats_row = ui.label(
                        RichText::new(format!(
                            "{}: {:.1}   |   {}: {:.1}   |   移速: {:.2}   |   工效: {:.0}%",
                            t("ui.sheet.attack"),
                            atk,
                            t("ui.sheet.defense"),
                            def,
                            c.effective_move_speed(world),
                            c.effective_work_speed(world) * 100.0
                        ))
                        .size(14.0)
                        .color(Color32::WHITE),
                    );
                    //远程职业显示当前主手的实际距离和职业加成。
                    if c.job == JobId::Archer {
                        stats_row.on_hover_text(format!(
                            "射程: {:.1} 格 · 忽略目标护甲: {:.0}%",
                            world.attack_range(c),
                            world.armor_pierce(c) * 100.0,
                        ));
                    } else if c.job == JobId::Cleric {
                        if let Some(heal) = c.cleric_treatment(world) {
                            stats_row.on_hover_text(format!("施法距离 {:.1} 格 · 单次恢复 {:.0} 点生命", heal.range, heal.amount));
                        } else {
                            stats_row.on_hover_text("当前主手无法施放治疗");
                        }
                    }
                    ui.add_space(8.0);
                    let companion = TraitId::AnimalCompanion;
                    if c.owner == world.viewer && world.resources.activities.training.values()
                        .any(|t| t.jobs.contains_key(c.job.alias(&world.resources))) {
                        let mut enabled = !c.avoid_training;
                        if ui.checkbox(&mut enabled, "空闲时使用训练设施").changed() {
                            actions.player_commands.push(sh_sim::PlayerCommand::AllowTraining { citizen_id: c.id, enabled });
                        }
                    }
                    if c.job == JobId::Trapper && c.owner == world.viewer && world.trapping_rules().allowed_pets.is_some()
                        && world.job_definition(c.owner, c.job).is_some_and(|d| d.benefits.get(c.job_level as usize)
                            .is_some_and(|p| p.tame_chance > 0.0)) {
                        let mut enabled = !c.avoid_taming;
                        if ui.checkbox(&mut enabled, "允许驯服小动物").on_hover_text("关闭后只收取猎物，已驯服的宠物不受影响").changed() {
                            actions.player_commands.push(sh_sim::PlayerCommand::AllowTaming { citizen_id: c.id, enabled });
                        }
                    }
                    if c.has_trait_uri(companion.uri()) {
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
                        } else {
                            ui.label(companion.label()).on_hover_text(companion.description());
                        }
                    }
                    for animal in world.wild_critters.iter().filter(|w| w.pet_of == Some(c.id)
                        && w.pet.is_some_and(|p| !p.is_companion())) {
                        let species = sh_sim::survival::TalkSubject::Animal(animal.kind).label(&world.resources);
                        let name = animal.pet_name().unwrap_or(species);
                        if ui.link(format!("宠物 · {name}（{species}）")).on_hover_text("点击定位宠物").clicked() {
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
                        ui.label(RichText::new("当前状态").size(13.5).strong().color(Color32::from_rgb(162, 236, 255)));
                        for (_, mut label, minutes) in derived {
                            if minutes > 0.0 { label.push_str(&format!(" · 剩余 {:.0} 分钟", minutes.ceil())); }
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
                                label.push_str(&format!(" · 剩余 {:.0} 分钟", minutes.ceil()));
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
                    ui.label(RichText::new("工作分配").size(14.5).strong().color(Color32::from_rgb(255, 224, 128)));
                    crate::ui_jobs::personal_orders(ui, tex, assets, world, c, actions);
                    if let Some(id) = c.working_for && let Some(p) = world.players.iter().find(|p| p.player_id == id) {
                        ui.label(format!("正在为 {} 的城镇 {} 工作", p.display_name, p.town_name));
                    }
                    ui.add_space(10.0);
                    if c.carrying_voxels > 0 && let Some(id) = c.carrying {
                        ui.label(format!("手持{}余料 · {} 格", world.resources.get(id).display_name, c.carrying_voxels));
                    }
                    for (label, items) in [("待交付的工坊成品", &c.craft_pack), ("个人背包", &c.backpack)] {
                        if items.is_empty() { continue; }
                        ui.label(RichText::new(format!("{label}（{} 项）", items.len())).size(14.5).strong().color(Color32::from_rgb(255, 224, 128)));
                        for it in items {
                            let def = world.resources.get(it.resource_id());
                            if it.build_voxels > 0 {
                                ui.label(format!("• {}余料 · {} 格", def.display_name, it.build_voxels));
                            } else {
                                let text = crate::ui_hud::item::description(it.quality, world.maker_name(it.maker));
                                ui.label(format!("• {} ×{} · {text}", def.display_name, it.stacks_left));
                            }
                        }
                    }
                    if c.backpack.is_empty() && c.craft_pack.is_empty() {
                        ui.weak("背包空空如也");
                    }
                }
                });
            });
        });
}

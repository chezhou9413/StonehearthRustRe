use sh_assets::i18n as lang;
use egui::{
    Align2, Color32, ColorImage, Context, Frame, Pos2, Rect, RichText, Sense, Stroke,
    TextureHandle, TextureOptions, Vec2,
};
use sh_assets::AssetDatabase;
use sh_assets::{map_options::MapSettings, i18n::t};
use sh_assets::palette::{BiomeKind, Climate, Season};
use sh_sim::{EmbarkConfig, WorldMapPreview};

use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_shell_kit::{
    Stage1080, paint_gui_window, paint_nine_slice, paint_outlined_text, sh_clipped_child,
    sh_flat_button, sh_green_button,
};

const LOADING_BACKGROUNDS: [&str; 6] = [
    "stonehearth/ui/shell/loading_screen/images/bg0.jpg",
    "stonehearth/ui/shell/loading_screen/images/bg1.jpg",
    "stonehearth/ui/shell/loading_screen/images/bg2.jpg",
    "stonehearth/ui/shell/loading_screen/images/bg3.jpg",
    "stonehearth/ui/shell/loading_screen/images/bg4.jpg",
    "stonehearth/ui/shell/loading_screen/images/bg5.jpg",
];

//从发布版提示中保留当前客户端已支持的操作。
const LOADING_TIPS: [&str; 4] = [
    "ui.settlement.choose_which_kinds_items_stockpile",
    "ui.settlement.rotate_objects_buildings_before_placing",
    "ui.settlement.grow_silkweed_reliable_source_fiber",
    "ui.settlement.keep_hearthlings_happy_steady_supply",
];

mod options;

//种子、群系、季节或地图选项改变时才重新生成预览。
pub struct SettlementMapCache {
    cached_seed: u32,
    cached_biome: Option<BiomeKind>,
    cached_season: Option<Season>,
    cached_options: MapSettings,
    draft: Option<MapSettings>,
    error: Option<String>,
    preview: Option<WorldMapPreview>,
    texture: Option<TextureHandle>,
    pub seed_input: String,
    hover_norm: Option<[f32; 2]>,
}

impl Default for SettlementMapCache {
    fn default() -> Self {
        Self {
            cached_seed: 0,
            hover_norm: None,
            cached_biome: None,
            cached_season: None,
            cached_options: MapSettings::new(),
            draft: None,
            error: None,
            preview: None,
            texture: None,
            seed_input: "20261210".to_string(),
        }
    }
}

impl SettlementMapCache {
    //失败信息随预览一起缓存，修改输入后才再次调用生成器。
    fn ensure(&mut self, ctx: &Context, assets: &AssetDatabase, cfg: &EmbarkConfig) {
        let (seed, biome, season) = (cfg.world_seed, cfg.biome, cfg.starting_season);
        if self.cached_seed == seed
            && self.cached_biome == Some(biome)
            && self.cached_season == Some(season)
            && self.cached_options == cfg.map_options
            && (self.texture.is_some() || self.error.is_some())
        {
            return;
        }
        let palette = assets.palette(biome, season);
        if self.cached_seed != seed || self.cached_biome != Some(biome) || self.cached_options != cfg.map_options {
            self.hover_norm = None;
        }
        self.cached_seed = seed;
        self.cached_biome = Some(biome);
        self.cached_season = Some(season);
        self.cached_options.clone_from(&cfg.map_options);
        self.seed_input = seed.to_string();
        match WorldMapPreview::generate(cfg, palette, &assets.resources) {
            Ok(prev) => {
                let img = ColorImage::from_rgba_unmultiplied([prev.width, prev.height], &prev.rgba);
                self.texture = Some(ctx.load_texture("embark_world_map_2d", img, TextureOptions::NEAREST));
                self.preview = Some(prev);
                self.error = None;
            }
            Err(e) => {
                self.texture = None;
                self.preview = None;
                self.error = Some(e);
            }
        }
    }
}

//绘制选址地图、季节和地形卷轴。
#[allow(clippy::too_many_arguments)]
pub fn draw_settlement_screen(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    ui_state: &mut UiState,
    embark: &mut EmbarkConfig,
    map_cache: &mut SettlementMapCache,
    _shell_time: f32,
    actions: &mut UiActions,
) {
    map_cache.ensure(ctx, assets, embark);
    if map_cache.error.is_some() { ui_state.settlement_pinned = false; }

    let full_uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));

    Stage1080::show_page(ctx, "embark_settlement", |ui, stage| {
            let s = stage.scale;
            //绘制选址桌面背景。
            stage.paint_backdrop(ui.painter());
            if let Some(bg) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/shell/select_settlement/images/bg.png") {
                stage.paint_canvas(ui.painter(), &bg);
            }

            paint_outlined_text(
                ui.painter(),
                stage.pos(30.0, 22.0),
                Align2::LEFT_TOP,
                lang::tr("ui.settlement.click_map_choose_settlement_site"),
                stage.font(32.0),
                Color32::from_rgb(0xff, 0xc0, 0x00),
                (2.0 * s).max(1.0),
            );
            if sh_green_button(ui, ctx, tex, assets, stage.rect(1686.0, 14.0, 206.0, 48.0), lang::tr("ui.settlement.return_title"), 19.0 * s, s).clicked() {
                ui_state.quit_request = Some(crate::ui_settings::QuitTarget::Menu);
                actions.small_click = true;
            }

            if !assets.resources.map_options.is_empty() {
                if sh_green_button(ui, ctx, tex, assets, stage.rect(1360.0, 14.0, 288.0, 48.0),
                    &t("ui.map_options.title"), 19.0 * s, s).clicked() {
                    map_cache.draft = Some(embark.map_options.clone());
                    ui_state.settlement_pinned = false;
                    actions.small_click = true;
                }
                if let Some(preview) = &map_cache.preview {
                    paint_outlined_text(ui.painter(), stage.pos(1320.0, 38.0), Align2::RIGHT_CENTER,
                        &format!("{} × {}", preview.side, preview.side), stage.font(24.0),
                        Color32::from_rgb(255, 221, 130), (1.4 * s).max(1.0));
                }
            }

            //地图从制图桌的图框左上角起算。
            let map_rect = stage.rect(65.0, 129.0, 1140.0, 756.0);
            if let Some(err) = &map_cache.error {
                sh_clipped_child(ui, map_rect.shrink(36.0 * s), |ui| {
                    ui.label(RichText::new(err).color(Color32::LIGHT_RED).size(stage.px(24.0)));
                });
            }
            let map_resp = ui.allocate_rect(map_rect, if ui_state.settlement_pinned { Sense::hover() } else { Sense::click() });
            if map_resp.hovered() && !ui_state.settlement_pinned {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            }
            if let Some(mtex) = &map_cache.texture {
                let roll_a = (ui_state.settlement_roll_anim.clamp(0.0, 1.0) * 255.0) as u8;
                ui.painter().image(
                    mtex.id(),
                    map_rect,
                    full_uv,
                    Color32::from_rgba_unmultiplied(255, 255, 255, roll_a),
                );
            }

            //地图按 12 像素格取样，点下后冻结选址，直至确认或取消。
            let cell_size = 12.0 * s;
            if !ui_state.settlement_pinned && map_cache.preview.is_some() && let Some(pointer) = map_resp.hover_pos() {
                let last = (map_rect.size() / cell_size).ceil() - Vec2::splat(1.0);
                let cell = ((pointer - map_rect.min) / cell_size).floor().clamp(Vec2::ZERO, last);
                let center = (cell + Vec2::splat(0.5)) * cell_size;
                let norm = center / map_rect.size();
                map_cache.hover_norm = Some([norm.x, norm.y]);
                if map_resp.clicked() {
                    embark.landing_norm = [norm.x, norm.y];
                    ui_state.settlement_pinned = true;
                    actions.small_click = true;
                }
            }
            let inspect_norm = map_cache.hover_norm.unwrap_or(embark.landing_norm);
            let center = map_rect.min + map_rect.size() * Vec2::new(inspect_norm[0], inspect_norm[1]);
            let pin = Rect::from_center_size(center, Vec2::splat(cell_size));
            if map_cache.hover_norm.is_some() && let Some(preview) = &map_cache.preview {
                let painter = ui.painter().with_clip_rect(map_rect);
                let [lo, hi] = preview.bounds(inspect_norm);
                let point = |p: [f32; 2]| map_rect.min + Vec2::from(p) * map_rect.size();
                let clear = Rect::from_min_max(point(lo), point(hi)).intersect(map_rect);
                for shadow in [
                    Rect::from_min_max(map_rect.min, Pos2::new(map_rect.right(), clear.top())),
                    Rect::from_min_max(Pos2::new(map_rect.left(), clear.bottom()), map_rect.max),
                    Rect::from_min_max(Pos2::new(map_rect.left(),clear.top()), clear.left_bottom()),
                    Rect::from_min_max(clear.right_top(),Pos2::new(map_rect.right(), clear.bottom())),
                ] {
                    painter.rect_filled(shadow, 0.0, Color32::from_black_alpha(102));
                }
                painter.rect_filled(pin, 0.0, Color32::from_rgba_unmultiplied(255,192,0,204));
                for span in [
                    [Pos2::new(map_rect.left(),center.y),pin.left_center()],
                    [pin.right_center(),Pos2::new(map_rect.right(),center.y)],
                    [Pos2::new(center.x,map_rect.top()),pin.center_top()],
                    [pin.center_bottom(),Pos2::new(center.x,map_rect.bottom())],
                ] {
                    painter.extend(egui::Shape::dashed_line(&span, Stroke::new(s, Color32::from_black_alpha(204)), 2.0*s, 2.0*s));
                }
            }

            //左下角的骰子用于重新生成地图。
            let regen_r = stage.rect(56.0, 900.0, 410.0, 114.0);
            let regen_resp = ui.allocate_rect(regen_r, Sense::click());
            let regen_h = ui.ctx().animate_bool(regen_resp.id.with("regen_map_h"), regen_resp.hovered());
            if regen_resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            paint_outlined_text(
                ui.painter(),
                Pos2::new(regen_r.left() + 186.0 * s, regen_r.center().y),
                Align2::LEFT_CENTER,
                lang::tr("ui.settlement.regenerate_map"),
                crate::ui_game_skin::control_font(35.0*s),
                if regen_h > 0.3 { Color32::from_rgb(0xff, 0xe5, 0x35) } else { Color32::from_rgb(0xf5, 0xee, 0xd6) },
                (1.6 * s).max(1.0),
            );
            if regen_resp.clicked() {
                embark.world_seed = embark.world_seed.wrapping_mul(1664525).wrapping_add(1013904223) % 99_999_999;
                ui_state.settlement_pinned = false;
                ui_state.settlement_roll_anim = 0.0;
                actions.play_reroll = true;
                actions.play_paper = true;
            }

            //沿桌面下缘放置种子与城镇名称输入。
            paint_outlined_text(
                ui.painter(),
                stage.pos(700.0, 972.0),
                Align2::LEFT_CENTER,
                lang::tr("ui.settlement.world_seed"),
                crate::ui_game_skin::control_font(35.0*s),
                Color32::from_rgb(0xf5, 0xee, 0xd6),
                (1.4 * s).max(1.0),
            );
            let seed_box = stage.rect(886.0, 950.0, 244.0, 46.0);
            sh_clipped_child(ui, seed_box.shrink(4.0 * s), |ui| {
                let s_resp = ui.add(
                    egui::TextEdit::singleline(&mut map_cache.seed_input)
                        .frame(false)
                        .font(stage.font(28.0))
                        .text_color(Color32::from_rgb(0xf5, 0xee, 0xd6)),
                );
                if s_resp.lost_focus() {
                    match map_cache.seed_input.trim().parse::<u32>() {
                        Ok(parsed) if parsed != embark.world_seed => {
                            embark.world_seed = parsed;
                            ui_state.settlement_pinned = false;
                            map_cache.hover_norm = None;
                            ui_state.settlement_roll_anim = 0.0;
                            actions.play_paper = true;
                        }
                        _ => map_cache.seed_input = embark.world_seed.to_string(),
                    }
                }
            });

            paint_outlined_text(
                ui.painter(),
                stage.pos(1264.0, 1005.0),
                Align2::LEFT_CENTER,
                lang::tr("ui.settlement.town_name"),
                stage.font(24.0),
                Color32::from_rgb(0xf5, 0xee, 0xd6),
                (1.4 * s).max(1.0),
            );
            let town_box = stage.rect(1394.0, 985.0, 240.0, 40.0);
            ui.painter().rect_filled(town_box, 3.0, Color32::from_rgba_unmultiplied(18, 16, 14, 155));
            sh_clipped_child(ui, town_box.shrink(4.0 * s), |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut embark.town_name)
                        .frame(false)
                        .font(stage.font(21.0))
                        .text_color(Color32::from_rgb(0xff, 0xe1, 0x56)),
                );
            });

            if sh_green_button(ui, ctx, tex, assets, stage.rect(485.0, 944.0, 134.0, 52.0), lang::tr("ui.settlement.back"), 19.0 * s, s).clicked() {
                actions.goto_loadout = true;
                actions.closed_menu = true;
            }

            //按群系显示开局季节、持续时间和气候说明。
            let biome_cfg = assets.resources.vanilla.as_ref().map(|v| v.ecology.biome(embark.biome));
            let def_season = biome_cfg
                .map(|b| b.default_starting_season)
                .unwrap_or_else(|| embark.biome.default_season());
            paint_outlined_text(
                ui.painter(),
                stage.pos(1482.5, 138.0),
                Align2::CENTER_CENTER,
                &lang::trf("ui.settlement.starting_season", &[format_args!("{}", assets.resources.biome_label(embark.biome))]),
                crate::ui_game_skin::control_font(31.0 * s),
                Color32::from_rgb(0xf5, 0xee, 0xd6),
                (1.6 * s).max(1.0),
            );
            let season_grid = stage.rect(1272.0, 166.0, 442.0, 164.0);
            sh_clipped_child(ui, season_grid, |ui| {
                ui.vertical(|ui| {
                    for row in [[Season::Spring, Season::Summer], [Season::Autumn, Season::Winter]] {
                        ui.horizontal(|ui| {
                            for seas in row {
                                let months = biome_cfg
                                    .map(|b| (b.season_config(seas).duration_days / 7).max(1) as u8)
                                    .unwrap_or_else(|| embark.biome.season_months(seas));
                                let rec = if seas == def_season { "★" } else { "" };
                                let label = lang::trf("ui.settlement.month", &[format_args!("{}", seas.label()), format_args!("{months}"), format_args!("{rec}")]);
                                let active = embark.starting_season == seas;
                                let tip = biome_cfg
                                    .map(|b| b.season_config(seas).description.as_str())
                                    .filter(|d| !d.is_empty())
                                    .map(|d| format!("{}\n{}", embark.biome.season_hint(seas), d))
                                    .unwrap_or_else(|| embark.biome.season_hint(seas).to_string());
                                let resp = ui
                                    .radio(
                                        active,
                                        RichText::new(label)
                                            .size(stage.px(20.0))
                                            .strong()
                                            .color(if active { Color32::from_rgb(0xff, 0xe1, 0x56) } else { Color32::from_rgb(0xf5, 0xee, 0xd6) }),
                                    )
                                    .on_hover_text(tip);
                                if resp.clicked() {
                                    embark.starting_season = seas;
                                    actions.small_click = true;
                                }
                                ui.add_space(stage.px(16.0));
                            }
                        });
                        ui.add_space(stage.px(4.0));
                    }
                    ui.add_space(stage.px(4.0));
                    ui.label(
                        RichText::new(embark.biome.season_hint(embark.starting_season))
                            .size(stage.px(15.0))
                            .color(Color32::from_rgb(236, 224, 186)),
                    );
                });
            });

            //卷轴显示当前格的地貌及资源评价。
            if let Some(prev) = &map_cache.preview && map_cache.hover_norm.is_some() {
                let r = prev.evaluate_site(inspect_norm);
                let scroll_rect = stage.rect(1264.0, 368.0, 428.0, 594.0);
                let sp = ui.painter().with_clip_rect(scroll_rect);
                let ink = Color32::from_rgb(18, 14, 10);
                let sub_ink = Color32::from_rgb(56, 44, 28);
                let rating_ink = Color32::from_rgb(104, 56, 18);

                sp.text(
                    Pos2::new(scroll_rect.center().x, scroll_rect.top() + 26.0 * s),
                    Align2::CENTER_CENTER,
                    r.terrain_label,
                    crate::ui_game_skin::control_font(53.0*s),
                    ink,
                );

                let desc_r = Rect::from_min_size(
                    Pos2::new(scroll_rect.left() + 8.0 * s, scroll_rect.top() + 56.0 * s),
                    Vec2::new(scroll_rect.width() - 16.0 * s, 96.0 * s),
                );
                sh_clipped_child(ui, desc_r, |ui| {
                    ui.label(RichText::new(r.terrain_desc).size(stage.px(17.5)).color(sub_ink));
                });

                //3 行 4 格评级（按当前生态展示对应的林木、野生动物与矿脉特色说明）
                let (veg_desc, wild_desc, min_desc) = match embark.biome.climate {
                    Climate::Desert => (
                        lang::tr("ui.settlement.acacia_cactus_fruit_desert_silkweed"),
                        lang::tr("ui.settlement.desert_foxes_sandgrouse_sheep_available"),
                        lang::tr("ui.settlement.red_dunes_rich_clay_copper"),
                    ),
                    Climate::Arctic => (
                        lang::tr("ui.settlement.stockpile_wood_firs_pines_hardy"),
                        lang::tr("ui.settlement.snow_deer_hares_arctic_foxes"),
                        lang::tr("ui.settlement.snowy_basalt_peaks_offer_plenty"),
                    ),
                    Climate::Temperate => (
                        lang::tr("ui.settlement.harvest_trees_logs_gather_berries"),
                        lang::tr("ui.settlement.lush_meadows_waterways_attract_wildlife"),
                        lang::tr("ui.settlement.terraced_hills_layered_mountains_hold"),
                    ),
                };
                let rows = [
                    (
                        lang::tr("ui.settlement.trees_plants"),
                        r.veg_word(),
                        veg_desc,
                        r.vegetation,
                        "stonehearth/ui/shell/select_settlement/images/veg.png",
                        "stonehearth/ui/shell/select_settlement/images/veg_empty.png",
                    ),
                    (
                        lang::tr("ui.settlement.wildlife"),
                        r.wildlife_word(),
                        wild_desc,
                        r.wildlife,
                        "stonehearth/ui/shell/select_settlement/images/wildlife.png",
                        "stonehearth/ui/shell/select_settlement/images/wildlife_empty.png",
                    ),
                    (
                        lang::tr("ui.settlement.minerals_stone"),
                        r.mineral_word(),
                        min_desc,
                        r.minerals,
                        "stonehearth/ui/shell/select_settlement/images/minerals.png",
                        "stonehearth/ui/shell/select_settlement/images/minerals_empty.png",
                    ),
                ];

                let mut ry = scroll_rect.top() + 164.0 * s;
                for (title, word, desc, rating, full_p, empty_p) in rows {
                    sp.text(
                        Pos2::new(scroll_rect.left() + 10.0 * s, ry + 14.0 * s),
                        Align2::LEFT_CENTER,
                        title,
                        crate::ui_game_skin::control_font(26.0*s),
                        ink,
                    );
                    sp.text(
                        Pos2::new(scroll_rect.left() + 10.0 * s, ry + 40.0 * s),
                        Align2::LEFT_CENTER,
                        word,
                        stage.font(17.5),
                        rating_ink,
                    );
                    let full_t = tex.get_or_load_icon(ctx, assets, full_p);
                    let empty_t = tex.get_or_load_icon(ctx, assets, empty_p);
                    let icons_x = scroll_rect.right() - 166.0 * s;
                    for bi in 0..4u8 {
                        let ic_r = Rect::from_min_size(
                            Pos2::new(icons_x + bi as f32 * 40.0 * s, ry + 4.0 * s),
                            Vec2::splat(34.0 * s),
                        );
                        if let Some(t) = if bi < rating { full_t.as_ref() } else { empty_t.as_ref() } {
                            crate::ui_shell_kit::paint_icon_contain(&sp, ic_r, t, Color32::WHITE);
                        }
                    }
                    let row_desc_r = Rect::from_min_size(
                        Pos2::new(scroll_rect.left() + 10.0 * s, ry + 56.0 * s),
                        Vec2::new(scroll_rect.width() - 20.0 * s, 44.0 * s),
                    );
                    sh_clipped_child(ui, row_desc_r, |ui| {
                        ui.label(RichText::new(desc).size(stage.px(15.5)).color(sub_ink));
                    });
                    ry += 116.0 * s;
                }

                //在评级下显示城镇摘要。
                let sum_r = Rect::from_min_max(
                    Pos2::new(scroll_rect.left() + 10.0 * s, ry + 6.0 * s),
                    Pos2::new(scroll_rect.right() - 10.0 * s, scroll_rect.bottom() - 4.0 * s),
                );
                sh_clipped_child(ui, sum_r, |ui| {
                    ui.label(
                        RichText::new(lang::trf("ui.settlement.hearthlings_flatness", &[format_args!("{}", embark.kingdom_name(&assets.vanilla)),
                                format_args!("{}", assets.resources.biome_label(embark.biome)),
                                format_args!("{}", embark.colony_scale),
                                format_args!("{}", r.flat_score)]))
                        .size(stage.px(16.5))
                        .color(Color32::from_rgb(64, 48, 22)),
                    );
                });
            }

            //确认或取消当前地图格。
            if ui_state.settlement_pinned {
                let tip_w = 332.0 * s;
                let tip_h = 144.0 * s;
                let tip_x = (pin.right() + 12.0 * s).min(map_rect.right() - tip_w - 8.0 * s);
                let tip_y = (pin.center().y - tip_h * 0.5).clamp(map_rect.top() + 8.0 * s, map_rect.bottom() - tip_h - 8.0 * s);
                let tip_rect = Rect::from_min_size(Pos2::new(tip_x, tip_y), Vec2::new(tip_w, tip_h));
                let _tip_block = ui.allocate_rect(tip_rect, Sense::click());
                paint_gui_window(ui.painter(), ctx, tex, assets, tip_rect, s);

                if sh_flat_button(
                    ui,
                    ctx,
                    tex,
                    assets,
                    Rect::from_min_size(tip_rect.min + Vec2::new(16.0 * s, 16.0 * s), Vec2::new(tip_w - 32.0 * s, 54.0 * s)),
                    &lang::trf("ui.settlement.settle_here", &[format_args!("{}", embark.game_mode.label())]),
                    24.0 * s,
                    s,
                    true,
                )
                .clicked()
                {
                    actions.begin_embark_loading = true;
                }
                if sh_flat_button(
                    ui,
                    ctx,
                    tex,
                    assets,
                    Rect::from_min_size(tip_rect.min + Vec2::new(16.0 * s, 80.0 * s), Vec2::new(tip_w - 32.0 * s, 46.0 * s)),
                    lang::tr("ui.settlement.cancel"),
                    21.0 * s,
                    s,
                    true,
                )
                .clicked() || (ui_state.quit_request.is_none() && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)))
                {
                    ui_state.settlement_pinned = false;
                    map_cache.hover_norm = None;
                    actions.closed_menu = true;
                }
            }
        });
    options::show(ctx, tex, assets, embark, &mut map_cache.draft);
}

//绘制一次选定的加载插图、真实进度及本次提示。
#[allow(clippy::too_many_arguments)]
pub fn draw_loading_screen(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, progress: f32,
    stage_text: &str, _town_name: &str, _loading_time: f32, bg_seed: usize) {
    loading_page(ctx, progress, stage_text, None, bg_seed, |path| tex.get_or_load_icon(ctx, assets, path));
}

//世界生成与模组加载共用原版画卷、字体、进度框和九宫格填充。
pub(crate) fn loading_page(ctx: &Context, progress: f32, stage_text: &str, details: Option<(&str, &mut f32)>,
    bg_seed: usize, mut texture: impl FnMut(&'static str) -> Option<TextureHandle>) {
    let screen = ctx.screen_rect();
    let stage = Stage1080::from_screen(screen);
    let s = stage.scale;
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
        let p = ui.painter();
        p.rect_filled(screen, 0.0, Color32::BLACK);
        for (path, alpha) in [("stonehearth/ui/shell/loading_screen/images/bg.jpg", 255),
            (LOADING_BACKGROUNDS[bg_seed % LOADING_BACKGROUNDS.len()], 128)] {
            if let Some(art) = texture(path) {
                let fit = screen.size() / art.size_vec2();
                let dest = Rect::from_center_size(screen.center(), art.size_vec2()*fit.x.min(fit.y));
                p.image(art.id(), dest, uv, Color32::from_white_alpha(alpha));
            }
        }
        let frame = Rect::from_center_size(screen.center(), Vec2::new(409.0,93.0)*s);
        if let Some(texture) = texture("stonehearth/ui/shell/loading_screen/images/progress_frame.png") {
            p.image(texture.id(), frame, uv, Color32::WHITE);
        }
        let bar = Rect::from_min_size(frame.min + egui::vec2(15.0,11.0)*s, egui::vec2(380.0,50.0)*s);
        let width = bar.width()*progress.clamp(0.0,1.0);
        if width > 0.0 && let Some(meter) = texture("stonehearth/ui/root/css/images/progressbar/meter.png") {
            let fill = Rect::from_min_size(bar.min, Vec2::new(width,bar.height()));
            paint_nine_slice(p, fill, &meter, [5.0,5.0,5.0,10.0], s, Color32::WHITE);
        }
        paint_outlined_text(p, frame.center_top()+egui::vec2(0.0,24.0*s), Align2::CENTER_TOP, stage_text,
            crate::ui_game_skin::control_font(18.0*s), Color32::WHITE, s);
        if let Some((detail, scroll)) = details {
            let half = (565.0*s).min(screen.width()*0.47);
            let area = Rect::from_min_max(egui::pos2(screen.center().x-half, frame.bottom()+20.0*s),
                egui::pos2(screen.center().x+half, screen.bottom()-115.0*s));
            let mut job = egui::text::LayoutJob::simple(detail.to_owned(), stage.font(23.0), Color32::WHITE, area.width()-18.0*s);
            job.wrap.break_anywhere = true;
            let galley = p.layout_job(job);
            let overflow = (galley.size().y - area.height()).max(0.0);
            *scroll = scroll.clamp(0.0, overflow);
            if overflow > 0.0 {
                let ratio = area.height() / galley.size().y;
                let thumb = Rect::from_min_size(egui::pos2(area.right()-5.0*s, area.top()+*scroll*ratio),
                    egui::vec2(5.0*s, area.height()*ratio));
                p.rect_filled(thumb, 0.0, Color32::from_rgb(239, 204, 132));
            }
            let pos = egui::pos2(area.center().x - galley.size().x/2.0, area.top()-*scroll);
            let text = p.with_clip_rect(area);
            for delta in [egui::vec2(-s, 0.0), egui::vec2(s, 0.0), egui::vec2(0.0, s), egui::vec2(0.0, -s)] {
                text.galley_with_override_text_color(pos + delta, galley.clone(), Color32::BLACK);
            }
            text.galley(pos, galley, Color32::WHITE);
        }
        paint_outlined_text(p, screen.center_bottom()-egui::vec2(0.0,70.0*s), Align2::CENTER_BOTTOM,
            lang::tr(LOADING_TIPS[bg_seed % LOADING_TIPS.len()]), stage.font(22.0), Color32::WHITE, 1.5*s);
    });
}

use sh_assets::i18n as lang;
use super::*;

//存档来源筛选条件，直接复用存档头部的自动存档标识。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum SaveFilterKind {
    #[default]
    All,
    Manual,
    Autosave,
}

//存档窗口的检索词和筛选类别，缓存在 egui 临时状态中。
#[derive(Clone, Default)]
pub(super) struct SaveFilterState {
    pub(super) query: String,
    pub(super) kind: SaveFilterKind,
}

impl SaveFilterState {
    const DATA_KEY: &'static str = "sh_save_view_filter";

    //读取当前存档窗口的检索与筛选状态。
    pub(super) fn load(ctx: &Context) -> Self {
        ctx.data(|d| d.get_temp::<Self>(Id::new(Self::DATA_KEY)))
            .unwrap_or_default()
    }

    //保存更新后的检索与筛选状态。
    pub(super) fn store(self, ctx: &Context) {
        ctx.data_mut(|d| d.insert_temp(Id::new(Self::DATA_KEY), self));
    }

    //关闭窗口或读档后重置检索与筛选，下次打开显示完整列表。
    pub(super) fn reset(ctx: &Context) {
        ctx.data_mut(|d| d.insert_temp(Id::new(Self::DATA_KEY), Self::default()));
    }

    //判断是否启用了检索词或来源筛选。
    pub(super) fn is_active(&self) -> bool {
        !self.query.trim().is_empty() || self.kind != SaveFilterKind::All
    }
}

//按来源筛选与多关键词检索匹配单个存档的已有元数据。
fn matches_save_filter(meta: &SaveSlotMeta, kind: SaveFilterKind, query: &str) -> bool {
    match kind {
        SaveFilterKind::All => {}
        SaveFilterKind::Manual => {
            if meta.is_autosave {
                return false;
            }
        }
        SaveFilterKind::Autosave => {
            if !meta.is_autosave {
                return false;
            }
        }
    }
    if query.is_empty() {
        return true;
    }
    let k = KingdomKind::ALL
        .get(meta.kingdom_idx as usize)
        .copied()
        .unwrap_or(KingdomKind::Ascendancy);
    let s = Season::ALL
        .get(meta.season_idx as usize)
        .copied()
        .unwrap_or(Season::Spring);
    let slot_id = meta.slot_id.to_lowercase();
    let town_name = meta.town_name.to_lowercase();
    let saved = crate::local_time::stamp(meta.saved_unix_secs);
    let details = lang::trf("ui.save.day_day_tier_tier_v", &[format_args!("{}", meta.kingdom_name.as_deref().unwrap_or(k.short_label())),
            format_args!("{}", meta.biome_label),
            format_args!("{}", s.label()),
            format_args!("{}", meta.clock_text),
            format_args!("{}", meta.date_text),
            format_args!("{}", meta.day),
            format_args!("{}", meta.day),
            format_args!("{}", meta.town_tier),
            format_args!("{}", meta.town_tier),
            format_args!("{}", meta.version),
            format_args!("{}", if meta.is_autosave { lang::tr("ui.save.autoarchy_2") } else { lang::tr("ui.save.manual_save") })])
    .to_lowercase();
    query.split_whitespace().all(|token| {
        slot_id.contains(token)
            || town_name.contains(token)
            || details.contains(token)
            || saved.contains(token)
            || meta.world_seed.is_some_and(|seed| seed.to_string().contains(token))
            || meta
                .mods
                .iter()
                .any(|m| m.namespace.to_lowercase().contains(token))
    })
}

//绘制存档检索框、清空按钮及全部/手动/自动档快速筛选栏，并返回当前可见槽位。
pub(super) fn draw_filter_bar<'a>(
    ui: &mut Ui,
    tex: &UiTextures,
    rect: Rect,
    slots: &'a [SaveSlotMeta],
    filter: &mut SaveFilterState,
    actions: &mut UiActions,
) -> Vec<&'a SaveSlotMeta> {
    let total = slots.len();
    let manual = slots.iter().filter(|m| !m.is_autosave).count();
    let auto = total - manual;
    let mut visible = Vec::new();

    sh_clipped_child(ui, rect, |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (search, _) = ui.allocate_exact_size(Vec2::new(244.0, 30.0), Sense::hover());
            let id = ui.id().with("save_search");
            tools::search_field(ui, tex, search, id, TextEdit::singleline(&mut filter.query).char_limit(60),
                lang::tr("ui.save.search_save_town_biome_slot"));
            if ToolIcon::Clear.button(ui, tex, Vec2::splat(30.0), false, !filter.query.is_empty(), lang::tr("ui.save.clear")).clicked() {
                filter.query.clear();
                TextEdit::store_state(ui.ctx(), id, Default::default());
                actions.small_click = true;
            }
            ui.add_space(4.0);
            for (kind, label) in [
                (SaveFilterKind::All, lang::trf("ui.save.all", &[format_args!("{total}")])),
                (SaveFilterKind::Manual, lang::trf("ui.save.manual", &[format_args!("{manual}")])),
                (SaveFilterKind::Autosave, lang::trf("ui.save.auto", &[format_args!("{auto}")])),
            ] {
                let active = filter.kind == kind;
                if tools::text_button(ui, &label, active, Vec2::new(94.0, 30.0)).clicked() && !active {
                    filter.kind = kind;
                    actions.small_click = true;
                }
            }
            let query = filter.query.trim().to_lowercase();
            visible = slots
                .iter()
                .filter(|m| matches_save_filter(m, filter.kind, &query))
                .collect();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{}/{total}", visible.len()))
                        .size(12.0)
                        .color(Color32::from_rgb(196, 190, 174)),
                );
            });
        });
    });
    visible
}

//绘制单个存档槽位行，保留原始槽位编号、版本兼容和模组差异提示。
pub(super) fn draw_save_row(
    ui: &mut Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    meta: &SaveSlotMeta,
    row_width: f32,
    ui_state: &mut UiState,
    actions: &mut UiActions,
) {
    let is_sel = ui_state.selected_save_slot.as_deref() == Some(meta.slot_id.as_str());
    let row_r = ui
        .allocate_exact_size(Vec2::new(row_width, 78.0), Sense::hover())
        .0;
    //写入成功后只定位一次，随后允许玩家自由滚动。
    if is_sel && ui_state.focus_saved_slot {
        ui.scroll_to_rect(row_r, Some(Align::Center));
        ui_state.focus_saved_slot = false;
    }
    if !ui.is_rect_visible(row_r) {
        ui.add_space(5.0);
        return;
    }
    let resp = ui.interact(row_r, ui.id().with(("save_row", &meta.slot_id)), Sense::click());
    ui.painter().rect_filled(
        row_r,
        4.0,
        if is_sel {
            Color32::from_rgba_unmultiplied(112, 92, 54, 215)
        } else {
            Color32::from_rgba_unmultiplied(44, 38, 32, 185)
        },
    );
    let left = if let Some(texture) = tex.save_thumbnail(ui.ctx(), meta) {
        let frame = Rect::from_min_size(row_r.left_center() + Vec2::new(4.0, -27.0), Vec2::new(96.0, 54.0));
        crate::ui_shell_kit::paint_icon_contain(ui.painter(), frame, &texture, Color32::WHITE);
        110.0
    } else { 14.0 };
    let k = KingdomKind::ALL
        .get(meta.kingdom_idx as usize)
        .copied()
        .unwrap_or(KingdomKind::Ascendancy);
    let s = Season::ALL
        .get(meta.season_idx as usize)
        .copied()
        .unwrap_or(Season::Spring);
    let tag = if meta.version != sh_sim::SAVE_FORMAT_VERSION {
        lang::trf("ui.save.incompatible_format_v", &[format_args!("{}", meta.version)])
    } else if !meta.mods.is_empty() && meta.mods != assets.resources.active_mods {
        if meta.is_autosave {
            lang::tr("ui.save.autosave_different_mods").into()
        } else {
            lang::tr("ui.save.different_mods").into()
        }
    } else if meta.is_autosave {
        lang::tr("ui.save.autoarchy").into()
    } else {
        String::new()
    };
    ui.painter().with_clip_rect(row_r.intersect(ui.clip_rect())).text(
        row_r.min + Vec2::new(left, 7.0),
        Align2::LEFT_TOP,
        lang::trf("ui.save.day_town_tier", &[format_args!("{tag}"),
                format_args!("{}", meta.town_name),
                format_args!("{}", meta.day),
                format_args!("{}", meta.clock_text),
                format_args!("{}", meta.town_tier)]),
        FontId::proportional(15.0),
        Color32::from_rgb(255, 234, 158),
    );
    ui.painter().with_clip_rect(row_r.intersect(ui.clip_rect())).text(
        row_r.min + Vec2::new(left, 31.0),
        Align2::LEFT_TOP,
        lang::trf("ui.save.hearthlings_net_worth_slot", &[format_args!("{}", meta.kingdom_name.as_deref().unwrap_or(k.short_label())),
                format_args!("{}", meta.biome_label),
                format_args!("{}", s.label()),
                format_args!("{}", meta.citizen_count),
                format_args!("{}", meta.net_worth),
                format_args!("{}", meta.slot_id)]),
        FontId::proportional(12.0),
        Color32::from_rgb(206, 214, 198),
    );
    ui.painter().with_clip_rect(row_r.intersect(ui.clip_rect())).text(
        row_r.right_top() + Vec2::new(-12.0, 52.0), Align2::RIGHT_TOP,
        lang::trf("ui.save.local_time", &[format_args!("{}", crate::local_time::stamp(meta.saved_unix_secs))]),
        FontId::proportional(13.0), Color32::from_rgb(206, 214, 198),
    );
    if let Some(seed) = meta.world_seed {
        let area = ui.painter().with_clip_rect(row_r.intersect(ui.clip_rect())).text(
            row_r.min + Vec2::new(left, 52.0), Align2::LEFT_TOP,
            lang::trf("ui.save.seed", &[format_args!("{seed}")]),
            FontId::proportional(13.0), Color32::from_rgb(223, 210, 169),
        );
        if ui.interact(area.expand(2.0).intersect(row_r), ui.id().with(("copy_seed", &meta.slot_id)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(lang::tr("ui.save.copy_seed")).clicked() {
            ui.ctx().copy_text(seed.to_string());
            actions.small_click = true;
            return;
        }
    }
    if resp.clicked() {
        ui_state.selected_save_slot = Some(meta.slot_id.clone());
        ui_state.save_confirmation = None;
        ui_state.save_feedback = None;
        actions.small_click = true;
    }
    ui.add_space(5.0);
}

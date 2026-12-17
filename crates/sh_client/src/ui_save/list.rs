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
    let b = BiomeKind::ALL
        .get(meta.biome_idx as usize)
        .copied()
        .unwrap_or(BiomeKind::Temperate);
    let s = Season::ALL
        .get(meta.season_idx as usize)
        .copied()
        .unwrap_or(Season::Spring);
    let slot_id = meta.slot_id.to_lowercase();
    let town_name = meta.town_name.to_lowercase();
    let details = format!(
        "{} {} {}季 {} {} 第{}天 第 {} 天 tier{} tier {} v{} {}",
        k.short_label(),
        b.label(),
        s.label(),
        meta.clock_text,
        meta.date_text,
        meta.day,
        meta.day,
        meta.town_tier,
        meta.town_tier,
        meta.version,
        if meta.is_autosave { "自动存档" } else { "手动存档" },
    )
    .to_lowercase();
    query.split_whitespace().all(|token| {
        slot_id.contains(token)
            || town_name.contains(token)
            || details.contains(token)
            || meta
                .mods
                .iter()
                .any(|m| m.namespace.to_lowercase().contains(token))
    })
}

//绘制存档检索框、清空按钮及全部/手动/自动档快速筛选栏，并返回当前可见槽位。
pub(super) fn draw_filter_bar<'a>(
    ui: &mut Ui,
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
            ui.add(
                TextEdit::singleline(&mut filter.query)
                    .char_limit(60)
                    .hint_text("按存档名 / 城镇名 / 生态 / 槽位检索")
                    .desired_width(224.0),
            );
            let clear_enabled = !filter.query.is_empty();
            if ui.add_enabled(clear_enabled, Button::new("清空")).clicked() {
                filter.query.clear();
                actions.small_click = true;
            }
            ui.add_space(4.0);
            for (kind, label) in [
                (SaveFilterKind::All, format!("全部({total})")),
                (SaveFilterKind::Manual, format!("手动({manual})")),
                (SaveFilterKind::Autosave, format!("自动({auto})")),
            ] {
                let active = filter.kind == kind;
                let fill = if active {
                    Color32::from_rgba_unmultiplied(112, 92, 54, 225)
                } else {
                    Color32::from_rgba_unmultiplied(44, 38, 32, 195)
                };
                let text = if active {
                    Color32::from_rgb(255, 234, 158)
                } else {
                    Color32::from_rgb(206, 214, 198)
                };
                let stroke = if active {
                    Stroke::new(1.0_f32, Color32::from_rgb(212, 180, 96))
                } else {
                    Stroke::new(1.0_f32, Color32::from_rgb(88, 76, 62))
                };
                if ui
                    .add(
                        Button::new(RichText::new(label).size(12.5).color(text))
                            .fill(fill)
                            .stroke(stroke),
                    )
                    .clicked()
                    && !active
                {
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
    assets: &AssetDatabase,
    meta: &SaveSlotMeta,
    row_width: f32,
    ui_state: &mut UiState,
    actions: &mut UiActions,
) {
    let is_sel = ui_state.selected_save_slot.as_deref() == Some(meta.slot_id.as_str());
    let row_r = ui
        .allocate_exact_size(Vec2::new(row_width, 62.0), Sense::hover())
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
    let k = KingdomKind::ALL
        .get(meta.kingdom_idx as usize)
        .copied()
        .unwrap_or(KingdomKind::Ascendancy);
    let b = BiomeKind::ALL
        .get(meta.biome_idx as usize)
        .copied()
        .unwrap_or(BiomeKind::Temperate);
    let s = Season::ALL
        .get(meta.season_idx as usize)
        .copied()
        .unwrap_or(Season::Spring);
    let tag = if meta.version != sh_sim::SAVE_FORMAT_VERSION {
        format!("[格式 v{} 不兼容] ", meta.version)
    } else if !meta.mods.is_empty() && meta.mods != assets.resources.active_mods {
        if meta.is_autosave {
            "[自动存档 · 模组有差异] ".into()
        } else {
            "[模组有差异] ".into()
        }
    } else if meta.is_autosave {
        "[自动存档] ".into()
    } else {
        String::new()
    };
    ui.painter().with_clip_rect(row_r.intersect(ui.clip_rect())).text(
        row_r.min + Vec2::new(14.0, 10.0),
        Align2::LEFT_TOP,
        format!(
            "{tag}{} · 第 {} 天 ({}) · 城镇等级 {}",
            meta.town_name, meta.day, meta.clock_text, meta.town_tier
        ),
        FontId::proportional(15.0),
        Color32::from_rgb(255, 234, 158),
    );
    ui.painter().with_clip_rect(row_r.intersect(ui.clip_rect())).text(
        row_r.min + Vec2::new(14.0, 36.0),
        Align2::LEFT_TOP,
        format!(
            "{} · {} · {}季 · 居民 {} 人 · 城镇净值 {} · 槽位 {}",
            k.short_label(),
            b.label(),
            s.label(),
            meta.citizen_count,
            meta.net_worth,
            meta.slot_id
        ),
        FontId::proportional(12.0),
        Color32::from_rgb(206, 214, 198),
    );
    if resp.clicked() {
        ui_state.selected_save_slot = Some(meta.slot_id.clone());
        ui_state.save_confirmation = None;
        ui_state.save_feedback = None;
        actions.small_click = true;
    }
    ui.add_space(5.0);
}

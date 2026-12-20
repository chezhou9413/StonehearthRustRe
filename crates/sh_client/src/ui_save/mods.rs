use sh_assets::i18n as lang;
use std::collections::{HashMap, HashSet};

use egui::{Align2, Color32, Context, FontId, Label, Rect, RichText, Ui, Vec2, pos2};
use sh_assets::AssetDatabase;
use sh_assets::mod_manager::{DiscoveredMod, ModConfig, reconcile_config};
use sh_sim::SaveSlotMeta;

use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_shell_kit::{sh_clipped_child, sh_flat_button, sh_green_button};

const OK: Color32 = Color32::from_rgb(166, 218, 161);
const NOTICE: Color32 = Color32::from_rgb(255, 212, 132);
const ERROR: Color32 = Color32::from_rgb(255, 146, 126);

//按存档顺序显示，本机额外启用的条目排在末尾。
struct Row {
    name: String,
    namespace: String,
    saved: String,
    installed: String,
    status: String,
    color: Color32,
    error: Option<String>,
}

//打开清单或刷新磁盘内容时比较一次，滚动列表只处理可见行。
pub(crate) struct ModReview {
    rows: Vec<Row>,
    hint: String,
    draft: Option<ModConfig>,
}

impl ModReview {
    //存档提供名称和顺序。本地实际安装的清单决定版本和原生 DLL入口。
    pub(crate) fn new(slot: &SaveSlotMeta, discovered: &[DiscoveredMod], assets: &AssetDatabase) -> Self {
        let installed: HashMap<_, _> = discovered.iter().map(|m| (m.namespace.as_str(), m)).collect();
        let current = &assets.resources.active_mods;
        let active: HashMap<_, _> = current.iter().enumerate().map(|(i, m)| (m.namespace.as_str(), i)).collect();
        let mut seen = HashSet::new();
        let mut rows = Vec::with_capacity(slot.mods.len());
        let mut available = !slot.mods.is_empty();
        let mut versions_changed = false;
        let mut scripts = 0;
        for (i, entry) in slot.mods.iter().enumerate() {
            let ns = entry.namespace.as_str();
            let local = installed.get(ns).copied();
            let problem = match local {
                _ if !seen.insert(ns) => Some(lang::tr("ui.save.duplicate")),
                None => Some(lang::tr("ui.save.missing")),
                Some(m) if m.is_core && sh_assets::mod_manager::CORE_ORDER.get(i).copied() != Some(ns) => Some(lang::tr("ui.save.incorrect_core_load_order")),
                Some(m) if m.parse_error.is_some() => Some(lang::tr("ui.save.invalid_manifest")),
                _ => None,
            };
            let mut notes = Vec::new();
            if let Some(reason) = problem {
                available = false;
                notes.push(reason.to_owned());
            } else if let Some(m) = local {
                if m.native.is_some() { scripts += 1; }
                if m.version != entry.version {
                    versions_changed = true;
                    notes.push(lang::tr("ui.save.version_mismatch").to_owned());
                }
                match active.get(ns).copied() {
                    None => notes.push(lang::tr("ui.save.disabled").to_owned()),
                    Some(n) => {
                        if n != i { notes.push(lang::trf("ui.save.currently", &[format_args!("{}", n + 1)])); }
                        if current[n].version != m.version { notes.push(lang::tr("ui.save.reload_required").to_owned()); }
                    }
                }
            }
            rows.push(Row {
                name: local.map_or(ns, |m| lang::label(&m.display_name)).to_owned(),
                namespace: ns.to_owned(),
                saved: entry.version.to_string(),
                installed: local.map_or_else(|| "—".into(), |m| m.version.to_string()),
                color: if problem.is_some() { ERROR } else if notes.is_empty() { OK } else { NOTICE },
                status: if notes.is_empty() { lang::tr("ui.save.match").into() } else { notes.join(" · ") },
                error: local.and_then(|m| m.parse_error.clone()),
            });
        }
        for m in current.iter().filter(|m| !seen.contains(m.namespace.as_str())) {
            let local = installed.get(m.namespace.as_str()).copied();
            rows.push(Row {
                name: local.map_or_else(|| m.namespace.clone(), |info| lang::resolve_text(&info.display_name)),
                namespace: m.namespace.clone(),
                saved: "—".into(),
                installed: local.map_or_else(|| "—".into(), |info| info.version.to_string()),
                status: lang::tr("ui.save.extra_mod_enabled").into(),
                color: NOTICE,
                error: None,
            });
        }
        let hint = if !available {
            lang::tr("ui.save.cannot_restore_mod_list_check").into()
        } else if versions_changed {
            lang::trf("ui.save.draft_will_use_installed_versions", &[format_args!("{scripts}")])
        } else {
            lang::trf("ui.save.mods_include_native_dlls_check", &[format_args!("{scripts}")])
        };
        let draft = available.then(|| {
            let cfg = ModConfig {
                active_order: slot.mods.iter().map(|m| m.namespace.clone()).collect(),
                disabled: Vec::new(),
                trusted_native: Vec::new(),
            };
            reconcile_config(discovered, &cfg)
        });
        Self { rows, hint, draft }
    }

    //保持表头固定，长名称和状态可通过悬停查看完整内容。
    fn table(&self, ui: &mut Ui, slot: &SaveSlotMeta) {
        let title = lang::trf("ui.save.day_active_mods_when_saved", &[format_args!("{}", slot.town_name),
            format_args!("{}", slot.day),
            format_args!("{}", slot.mods.len())]);
        ui.add(Label::new(RichText::new(&title).size(16.0).color(NOTICE)).truncate()).on_hover_text(title);
        let width = ui.available_width() - 18.0;
        let (head, _) = ui.allocate_exact_size(Vec2::new(width, 30.0), egui::Sense::hover());
        for (x, text) in [(6.0, lang::tr("ui.save.order")), (54.0, lang::tr("ui.save.mods")), (302.0, lang::tr("ui.save.save")), (382.0, lang::tr("ui.save.machine_version")), (464.0, lang::tr("ui.save.status"))] {
            ui.painter().text(head.left_center() + Vec2::new(x, 0.0), Align2::LEFT_CENTER, text,
                FontId::proportional(13.0), Color32::WHITE);
        }
        egui::ScrollArea::vertical().id_salt(("save_mods", &slot.slot_id))
            .show_rows(ui, 44.0, self.rows.len(), |ui, range| {
                for i in range {
                    let row = &self.rows[i];
                    let (rect, hit) = ui.allocate_exact_size(Vec2::new(width, 44.0), egui::Sense::hover());
                    if i % 2 == 0 { ui.painter().rect_filled(rect, 3.0, Color32::from_white_alpha(13)); }
                    let cell = |x, y, w, text: &str, size, color| {
                        let left = rect.left() + x;
                        let clip = Rect::from_min_max(pos2(left, rect.top()), pos2(left + w, rect.bottom()));
                        ui.painter().with_clip_rect(clip.intersect(ui.clip_rect())).text(
                            pos2(left, rect.top() + y), Align2::LEFT_CENTER, text, FontId::proportional(size), color);
                    };
                    if i < slot.mods.len() { cell(6.0, 22.0, 45.0, &(i + 1).to_string(), 13.0, Color32::LIGHT_GRAY); }
                    cell(54.0, 13.0, 238.0, &row.name, 14.0, Color32::WHITE);
                    cell(54.0, 32.0, 238.0, &row.namespace, 12.0, Color32::LIGHT_GRAY);
                    cell(302.0, 22.0, 75.0, &row.saved, 13.0, Color32::WHITE);
                    cell(382.0, 22.0, 75.0, &row.installed, 13.0, Color32::WHITE);
                    cell(464.0, 22.0, width - 464.0, &row.status, 13.0, row.color);
                    hit.on_hover_ui(|ui| {
                        ui.strong(&row.name);
                        ui.label(&row.namespace);
                        ui.colored_label(row.color, &row.status);
                        if let Some(err) = &row.error { ui.label(err); }
                    });
                }
            });
    }
}

//草稿交给模组管理器确认，查看和扫描清单时不启动原生 DLL。
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    ui: &mut Ui, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase,
    slot: &SaveSlotMeta, list: Rect, main_menu: bool, state: &mut UiState, actions: &mut UiActions,
) {
    let Some(review) = state.save_mod_review.as_ref() else { return; };
    sh_clipped_child(ui, list.shrink(12.0), |ui| review.table(ui, slot));
    let hint = if main_menu {
        state.save_feedback.as_deref().unwrap_or(&review.hint)
    } else {
        lang::tr("ui.save.return_main_menu_configure_mods")
    };
    let notice = Rect::from_min_size(list.left_bottom() + Vec2::new(4.0, 6.0), Vec2::new(list.width() - 8.0, 36.0));
    sh_clipped_child(ui, notice, |ui| {
        ui.add(Label::new(RichText::new(hint).size(13.0)).wrap()).on_hover_text(hint);
    });
    let button = |x, w| Rect::from_min_size(pos2(x, list.bottom() + 44.0), Vec2::new(w, 36.0));
    if sh_flat_button(ui, ctx, tex, assets, button(list.left(), 120.0), lang::tr("ui.save.back_saves"), 14.0, 0.85, true).clicked() {
        state.save_mod_review = None;
        state.save_feedback = None;
        actions.small_click = true;
        return;
    }
    if !main_menu { return; }
    if sh_flat_button(ui, ctx, tex, assets, button(list.right() - 312.0, 126.0), lang::tr("ui.save.rescan"), 14.0, 0.85, true).clicked() {
        actions.rescan_mods = true;
    }
    if let Some(draft) = &review.draft
        && sh_green_button(ui, ctx, tex, assets, button(list.right() - 176.0, 176.0),
            lang::tr("ui.save.load_mod_draft"), 14.0, 0.85).clicked()
    {
        state.mod_draft_config = Some(draft.clone());
        state.mod_reload_error = None;
        state.mod_selected_ns = draft.active_order.first().cloned();
        state.mod_search.clear();
        state.mod_detail_tab = 1;
        state.show_mods_panel = true;
        actions.opened_menu = true;
    }
}

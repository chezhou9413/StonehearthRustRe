use sh_assets::i18n as lang;
use egui::{Align2, Color32, Context, Pos2, Rect, Sense, Ui, Vec2};
use sh_assets::AssetDatabase;
use sh_assets::building_template::CompiledBlueprint;
use sh_sim::GameWorld;
use std::cell::OnceCell;

mod filters;
mod grid;
mod library;
mod readiness;
mod requirements;
use requirements::Requirements;
pub(crate) use library::{choose_template, draw_template_list_panel};

//标题、搜索和筛选三行下方各留四点间距。
pub(crate) const LIST_HEADER: f32 = 3.0 * (28.0 + 5.0);
pub(crate) const MIN_CARD: f32 = 56.0;

use crate::ui::{ToolMode, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_build::TemplateSortMode;
use crate::ui_hud::skin;
use crate::ui_game_skin::tools::{self, ToolIcon};
pub(crate) use tools::text_button as paper_btn;

//建筑列表和按钮共用原包蓝图纸色板。
pub const PAPER_BLUE: Color32 = Color32::from_rgb(40, 76, 95);
pub const PAPER_DARK: Color32 = Color32::from_rgb(23, 39, 47);
pub const PAPER_BORDER: Color32 = Color32::from_rgb(114, 149, 165);
pub const PAPER_DARK_BORDER: Color32 = Color32::from_rgb(63, 101, 118);
pub const PAPER_ACTIVE: Color32 = Color32::from_rgb(76, 134, 162);
pub const PAPER_GOLD: Color32 = Color32::from_rgb(245, 206, 94);

//预设随资源库加载，自建文件可单独刷新。只缓存固定需求，不缓存库存。
#[derive(Default)]
pub(crate) struct TemplateIndex {
    presets: OnceCell<Vec<Requirements>>,
    saved: OnceCell<Vec<Requirements>>,
}

impl TemplateIndex {
    //保存、覆盖和删除都可能改变内容，即使模板数量没有变化也要重算。
    pub(crate) fn invalidate_saved(&mut self) { self.saved.take(); }

    //只在首次打开对应来源的列表时解析配件标识与品质。
    fn entries<'a>(&'a self, assets: &AssetDatabase, saved: Option<&[CompiledBlueprint]>) -> &'a [Requirements] {
        let (index, templates) = match saved {
            Some(local) => (&self.saved, local),
            None => (&self.presets, assets.building_templates.as_slice()),
        };
        index.get_or_init(|| templates.iter().map(|bp| Requirements::compile(assets, bp)).collect())
    }
}

//造价栏与模板共用本帧清点的库存，余料按可砌筑的格数抵扣。
pub(crate) struct MaterialStock<'a> {
    pub units: Vec<u32>,
    pub salvage: Vec<u32>,
    world: &'a GameWorld,
    owner: u8,
    fixtures: OnceCell<sh_sim::FixtureSupply>,
}

impl<'a> MaterialStock<'a> {
    //一次读取所属城镇可领的整件建材与余料。
    pub(crate) fn for_town(world: &'a GameWorld, owner: u8) -> Self {
        let (units, salvage) = world.building_material_stock(owner);
        Self { units, salvage, world, owner, fixtures: OnceCell::new() }
    }

    //只有打开配件相关面板时才统计仓库、散落物和在建工地的需求。
    pub(crate) fn fixtures(&self) -> &sh_sim::FixtureSupply {
        self.fixtures.get_or_init(|| self.world.fixture_supply(self.owner, None))
    }

    //先用余料抵扣，再按各建材能铺设的格数向上取整。
    fn required(&self, assets: &AssetDatabase, bp: &CompiledBlueprint) -> Vec<u32> {
        assets.resources.building_costs_after(&bp.material_voxels, &self.salvage)
    }

    //不同建材不能相互抵扣，按每种建材缺少的件数求和。
    fn missing(&self, assets: &AssetDatabase, bp: &CompiledBlueprint) -> u32 {
        self.required(assets, bp).into_iter().zip(self.units.iter().copied()).map(|(need, have)| need.saturating_sub(have)).sum()
    }
}

//触发搜索快捷键后选中搜索词，按字符计数以支持中文输入。
pub(crate) fn focus_search(ctx: &Context, id: egui::Id, query: &str) {
    ctx.memory_mut(|m| m.request_focus(id));
    let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
        egui::text::CCursor::new(0), egui::text::CCursor::new(query.chars().count()))));
    state.store(ctx, id);
}

//搜索图标、输入框和清空键固定在列表上方，长文本只沿输入框内部滚动。
pub(crate) fn paper_search(ui: &mut Ui, tex: &UiTextures, rect: Rect, query: &mut String, hint: &'static str,
                           drawer: crate::ui_build::BuildDrawer) -> (egui::Id, Option<crate::ui_build_designer::search::results::Step>) {
    let id = crate::ui_build_designer::search::id(drawer);
    let step = crate::ui_build_designer::search::capture(ui, id, query);
    let (_, lens) = tools::search_with_clear(ui, tex, rect, id, query, hint);
    lens.on_hover_ui(|ui| {
        ui.label(crate::ui_build_designer::search::hint(drawer));
        ui.weak(lang::tr("ui.build_templates.browse_item_item_pageup_pagedown"));
    });
    (id, step)
}

//建筑工具和配件保留各自的素材，底框、按下与选中反馈跟随工具栏。
#[allow(clippy::too_many_arguments)]
pub fn paper_icon_btn(
    ui: &mut Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    icon_path: &str,
    size: Vec2,
    active: bool,
    enabled: bool,
    tooltip: &str,
) -> egui::Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (_, response) = ui.allocate_exact_size(size, sense);
    let inner = tools::face(ui, &response, active, enabled);
    if let Some(handle) = tex.load_icon_variant(ui.ctx(), assets, icon_path, if enabled { 0 } else { 100 }) {
        skin::icon(ui, &handle, inner, Color32::from_white_alpha(if enabled { 255 } else { 115 }));
    }
    let response = if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response };
    response.on_hover_text(tooltip)
}

//目录内不同王国可共用文件短名，最近使用和缩略图都要带上来源。
pub(crate) fn template_key(bp: &CompiledBlueprint) -> String {
    if bp.meta.is_custom { return custom_key(&bp.id); }
    format!("blueprint:preset:{}|{}|{}", bp.meta.required_kingdom.as_deref().unwrap_or_default(),
        bp.meta.mod_name, bp.id)
}

//删除自建模板只清理本地文件对应的缓存。
pub(crate) fn custom_key(id: &str) -> String {
    format!("blueprint:custom:{id}")
}

impl UiState {
    //地图预览和造价清单使用同一个选中模板。
    pub(crate) fn selected_blueprint<'a>(&'a self, assets: &'a AssetDatabase) -> Option<(bool, usize, &'a CompiledBlueprint)> {
        self.selected_template_idx.and_then(|i| assets.building_templates.get(i).map(|bp| (false, i, bp)))
            .or_else(|| {
                let id = self.selected_custom_template.as_deref()?;
                self.saved_templates.iter().enumerate().find(|(_, bp)| bp.id == id)
                    .map(|(i, bp)| (true, i, bp))
            })
    }
}

//列表行保留原目录索引和本次核算的结果，排序与卡片共用同一份数据。
struct TemplateRow<'a> {
    preset: Option<usize>,
    bp: &'a CompiledBlueprint,
    req: &'a Requirements,
    locked: Option<String>,
    material_missing: u32,
    fixture_missing: u32,
}

//模板缩略图和单行名称按原面板定位。右下删除按钮与整行选择使用独立命中区。
#[allow(clippy::too_many_arguments)]
fn draw_template_card(
    ctx: &Context, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase,
    row: &TemplateRow, selected: bool, rect: Rect,
    scrolled: bool, stock: &MaterialStock, sort: TemplateSortMode,
) -> (bool, bool) {
    use crate::ui_build_designer::list_text;
    if !ui.is_rect_visible(rect) { return (false, false); }
    let bp = row.bp;
    let locked = row.locked.as_deref();
    let deletable = row.preset.is_none();
    //卡片之间留一条纸边，缩略图、选中条和点击区都避开相邻行。
    let card = rect.shrink2(egui::vec2(0.0, 1.0));
    let height = card.height();
    let key = ui.id().with(("template", template_key(bp)));
    let sense = if locked.is_none() { Sense::click() } else { Sense::hover() };
    let del_hit = deletable.then(|| {
        let size = Vec2::splat(30.0_f32.min(card.width()).min(height));
        Rect::from_min_max(card.max - size, card.max)
    });
    let select_hit = del_hit.map_or(card, |hit| card.with_max_x(hit.left()));
    let mut resp = ui.interact(select_hit, key, sense);
    //删除只占右下角，右上方纸面和卡片主体一起响应选择。
    if let Some(hit) = del_hit {
        let corner = card.with_min_x(hit.left()).with_max_y(hit.top());
        resp = resp.union(ui.interact(corner, key.with("upper_corner"), sense));
    }
    //滚动时只露出一部分的删除图标不接受操作。
    let can_delete = del_hit.is_some_and(|hit| ui.clip_rect().expand(0.5).contains_rect(hit));
    let del_resp = del_hit.map(|hit| ui.interact(hit, key.with("delete"),
        if can_delete { Sense::click() } else { Sense::hover() }));
    let over_delete = del_resp.as_ref().is_some_and(|r| r.hovered() || r.is_pointer_button_down_on());
    let fill = if selected { PAPER_ACTIVE } else if !over_delete && resp.hovered() { PAPER_DARK_BORDER } else { PAPER_DARK };
    ui.painter().rect_filled(card, 0.0, fill);
    if selected { ui.painter().rect_filled(card.with_max_x((card.left() + 3.0).min(card.right())), 0.0, PAPER_GOLD); }
    let right_pad = if deletable { 34.0 } else { 8.0 };
    //名称和备料提示保留一整行，窄卡优先缩小预览图。
    let max_thumb = (card.width() - right_pad - 160.0).clamp(0.0, 108.0);
    let thumb_side = rect.height().min(max_thumb);
    let text_left = if thumb_side >= 20.0 {
        let side = (thumb_side - 8.0).min(height - 4.0).max(0.0);
        let img = Rect::from_min_size(Pos2::new(card.left() + 4.0, card.center().y - side * 0.5), Vec2::splat(side));
        let tint = if locked.is_some() { Color32::from_white_alpha(162) } else { Color32::WHITE };
        if let Some(icon) = tex.template_icon(ctx, assets, bp) {
            skin::icon(ui, &icon, img, tint);
            if locked.is_some() {
                let lock = Rect::from_min_size(img.left_bottom() - egui::vec2(0.0, 20.0), Vec2::splat(20.0));
                ToolIcon::Lock.paint(ui, tex, lock, Color32::WHITE);
            }
        } else {
            ui.painter().with_clip_rect(ui.clip_rect().intersect(img)).text(
                img.center(), Align2::CENTER_CENTER, lang::tr("ui.build_templates.preview"),
                crate::ui_game_skin::drawing_font(13.0), PAPER_BORDER,
            );
        }
        img.right() + 11.0
    } else {
        card.left() + 8.0
    };
    let compact = rect.height() < 88.0;
    let right = (card.right() - right_pad).max(text_left);
    let band = |y: f32, h: f32| {
        let top = (card.top() + y).clamp(card.top(), card.bottom());
        let bottom = (top + h).min(card.bottom());
        Rect::from_min_max(Pos2::new(text_left, top), Pos2::new(right, bottom))
    };
    let top = ((height - if compact { 46.0 } else { 72.0 }) * 0.5).max(0.0);
    let title = band(top, 24.0);
    let name = readiness::badge(ui, title, row.material_missing, row.fixture_missing);
    list_text(ui, name, &bp.display_name, 17.0, if locked.is_some() { Color32::from_rgb(172, 200, 213) } else { Color32::WHITE });
    let second = band(top + 26.0, 20.0);
    if compact && let Some(reason) = locked {
        list_text(ui, second, reason, 13.0, PAPER_GOLD);
    } else {
        let footprint = if sort == TemplateSortMode::ShortageFirst {
            lang::trf("ui.build_templates.lack_construction_materials_items_lack", &[format_args!("{}", row.material_missing), format_args!("{}", row.fixture_missing)])
        } else if sort == TemplateSortMode::MaterialsFirst {
            let total = assets.resources.building_costs(&bp.material_voxels).into_iter().sum::<u32>();
            lang::trf("ui.build_templates.building_materials_items_spare_parts", &[format_args!("{total}"), format_args!("{}", bp.fixtures.len())])
        } else {
            lang::trf("ui.build_templates.blocks_spare_parts_items", &[format_args!("{}", bp.size.x),
                        format_args!("{}", bp.size.z),
                        format_args!("{}", bp.fixtures.len())])
        };
        let secondary = if compact { &footprint } else { &bp.meta.mod_name };
        list_text(ui, second, secondary, 13.0, Color32::from_rgb(185, 212, 223));
        if !compact {
            list_text(ui, band(top + 50.0, 22.0), locked.unwrap_or(&footprint), 13.0, PAPER_GOLD);
        }
    }
    if let Some(del_resp) = del_resp {
        ToolIcon::Delete.paint_button(ui, tex, &del_resp, false, can_delete);
        if !can_delete && over_delete {
            del_resp.on_hover_text(lang::tr("ui.build_templates.scroll_full_display_after_deleting"));
            return (false, false);
        }
        let delete = del_resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(lang::tr("ui.build_templates.remove_custom_template"));
        let deleted = can_delete && crate::ui_build_designer::card_clicked(&delete, scrolled);
        if over_delete || deleted { return (false, deleted); }
    }
    let resp = if locked.is_none() { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
    let response = resp.on_hover_ui(|ui| {
        ui.strong(&bp.display_name);
        ui.label(&bp.meta.mod_name);
        if bp.meta.is_custom { ui.label(format!("{}.json", bp.id)); }
        ui.label(lang::trf("ui.build_templates.dimensions_spare_parts_items", &[format_args!("{}", bp.size.x),
                            format_args!("{}", bp.size.z),
                            format_args!("{}", bp.size.y),
                            format_args!("{}", bp.fixtures.len())]));
        if row.material_missing > 0 || row.fixture_missing > 0 {
            ui.colored_label(PAPER_GOLD, lang::trf("ui.build_templates.s_still_building_materials_left", &[format_args!("{}", row.material_missing), format_args!("{}", row.fixture_missing)]));
        }
        let required = stock.required(assets, bp);
        for (mat, &cells) in assets.resources.building_materials().zip(&bp.material_voxels) {
            let i = mat.slot();
            if cells == 0 { continue; }
            let offset = cells.min(stock.salvage[i]);
            let name = &assets.resources.building_resource(mat).name;
            let mut text = lang::trf("ui.build_templates.yes_items_accessible_items_2", &[format_args!("{name}"), format_args!("{}", required[i]), format_args!("{}", stock.units[i])]);
            if offset > 0 { text.push_str(&lang::trf("ui.build_templates.residual_balance_blocks", &[format_args!("{offset}")])); }
            let missing = required[i].saturating_sub(stock.units[i]);
            if missing > 0 {
                ui.colored_label(PAPER_GOLD, lang::trf("ui.build_templates.missing_items", &[format_args!("{text}"), format_args!("{missing}")]));
            } else { ui.label(text); }
        }
        if !row.req.lines.is_empty() { readiness::details(ui, row.req, stock.fixtures()); }
        ui.label(locked.unwrap_or(lang::tr("ui.build_templates.click_place_blueprint_rotate_adjust")));
    });
    (locked.is_none() && crate::ui_build_designer::card_clicked(&response, scrolled), false)
}

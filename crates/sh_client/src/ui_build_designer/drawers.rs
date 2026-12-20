use sh_assets::i18n as lang;
use super::*;
use super::search::results;
use egui::{Ui, vec2};

mod card;
mod catalog;
mod header;
mod sections;
mod stock;

const INSET: f32 = 7.0;
const SEARCH_HEIGHT: f32 = 28.0;
const GROUP_HEIGHT: f32 = 24.0;
const ICON_SIZE: f32 = 55.0;
const ROW_GAP: f32 = 3.0;
const ROW_STEP: f32 = ICON_SIZE + ROW_GAP;
//搜索框位置只跟随可用空间变化，不受搜索结果、库存和分类切换影响。
const FIXED: f32 = INSET * 2.0 + SEARCH_HEIGHT + 4.0 + GROUP_HEIGHT * 2.0 - ROW_GAP;
pub(super) const FIXTURES_MIN: f32 = FIXED + 2.0 * ROW_STEP;
pub(super) const FIXTURES_HEIGHT: f32 = FIXED + 5.0 * ROW_STEP;

//配件列表与门窗快捷按钮共享同一批库存和工匠能力。
pub(super) struct FixtureChoices<'a> {
    supply: &'a sh_sim::FixtureSupply,
    craftable: Vec<bool>,
}

impl<'a> FixtureChoices<'a> {
    //只列出本城已解锁且现有工匠等级足够的成品。
    pub fn new(world: &GameWorld, owner: u8, god_mode: bool, supply: &'a sh_sim::FixtureSupply) -> Self {
        let counts = supply.counts();
        let mut craftable = vec![god_mode; counts.len()];
        for job in sh_sim::JobId::crafters(&world.resources) {
            let (workers, level) = world.job_staff_stats(owner, job);
            if workers == 0 { continue; }
            for recipe in world.workshop_recipes(owner, job).filter(|r| r.min_level <= level) {
                if let Some(item) = recipe.building_product(&world.resources) {
                    craftable[item.0 as usize] = true;
                }
            }
        }
        Self { supply, craftable }
    }

    //快捷按钮对应列表第一项，普通成品优先，其次为可下单项和已有的更高品质。
    pub fn portal_choice(&self, entry: &sh_assets::catalog::CatalogEntry) -> Option<Option<u8>> {
        let id = entry.resource_id?.0 as usize;
        let stock = self.supply.counts()[id];
        if stock[0] == 0 && self.craftable[id] { return Some(None); }
        stock.iter().position(|&n| n > 0).map(|i| Some((i + 1) as u8))
    }
}

//列表和快捷按钮一起更新当前门窗、品质与来源页签。
pub(super) fn pick_portal(state: &mut UiState, tab: u8, entry: &sh_assets::catalog::CatalogEntry, quality: Option<u8>) {
    let draft = &mut state.active_draft;
    draft.portal_uri.clone_from(&entry.uri);
    draft.portal_tab = tab;
    draft.fixture_quality = quality;
    draft.feedback = Some(lang::trf("ui.build_designer.selected", &[format_args!("{}", entry.display_name)]));
    if state.custom_build.drawers.iter().any(|d| matches!(d, BuildDrawer::Fixtures(0 | 1))) {
        state.custom_build.open_drawer(BuildDrawer::Fixtures(tab));
    }
}

//先处理所有页签的点击，再确定这一帧要绘制哪份列表。
pub(super) fn tabs(layout: &Layout, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase,
                   state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions) {
    let icons = [
        (3, ICON_DECOR, lang::tr("ui.build_designer.decorations")), (2, ICON_FURNITURE, lang::tr("ui.build_designer.furniture")),
        (0, ICON_DOOR, lang::tr("ui.build_designer.doors")), (1, ICON_WINDOW, lang::tr("ui.build_designer.windows")),
    ];
    layout.area(ctx, "building3_drawer_tabs", layout.tabs(), 4.0, |ui| {
        let start = ui.min_rect().min;
        for (i, (tab, image, label)) in icons.into_iter().enumerate() {
            let selected = state.custom_build.drawers.contains(&BuildDrawer::Fixtures(tab));
            let rect = Rect::from_min_size(start + vec2(i as f32 * 66.0, 0.0), Vec2::splat(66.0));
            let response = ui.interact(rect, ui.id().with(("fixture_tab", tab)), Sense::click());
            let hover;
            let path = if response.hovered() {
                hover = format!("{}_hover.png", image.trim_end_matches(".png"));
                &hover
            } else { image };
            skin::picture(ui, tex, assets, path, Rect::from_center_size(rect.center(), Vec2::splat(55.0)));
            if selected {
                skin::picture(ui, tex, assets, "stonehearth/ui/root/css/images/input/paper/select.png", rect);
            }
            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(label);
            if layout.triggered(response, BuildKey::Fixtures(tab)) {
                let drawer = BuildDrawer::Fixtures(tab);
                state.custom_build.toggle_drawer(drawer, tool);
                actions.sfx.push(drawer.sound());
            }
        }
    });
}

//造价随状态卡展开，其他清单按可用空间独立绘制。
pub(super) fn draw(layout: &Layout, panels: &Panels, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase,
                   world: &GameWorld, owner: u8, state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions,
                   portals: Option<&FixtureChoices>, stock: &crate::ui_build_templates::MaterialStock) {
    if state.build_confirmation.is_none()
        && let Some(drawer) = layout.search_target(ctx, panels, &state.custom_build.drawers)
    {
        let query = match drawer {
            BuildDrawer::Templates => &state.template_search,
            BuildDrawer::Fixtures(tab) => &state.custom_build.fixture_search[tab as usize],
            BuildDrawer::Materials => {
                state.custom_build.expanded_drawer = Some(drawer);
                actions.sfx.push(crate::audio::SfxKind::BuildButton);
                actions.clicked_ui = true;
                //由放大窗口在本帧消费快捷键，直接让色板搜索框获得焦点。
                super::expanded::draw(ctx, tex, assets, world, owner, state, tool, actions, drawer);
                return;
            }
            BuildDrawer::Costs => unreachable!("{}", lang::tr("ui.build_designer.s_search_box_bill")),
        };
        crate::ui_build_templates::focus_search(ctx, super::search::id(drawer), query);
    }
    if let Some(rect) = panels.templates {
        layout.area(ctx, "building3_template_list", rect, 10.0, |ui| {
            crate::ui_build_templates::draw_template_list_panel(ui, ctx, tex, assets, world, owner, state, tool, actions, stock);
        });
    }
    if let Some((tab, rect)) = panels.fixtures {
        layout.area(ctx, "building3_fixture_drawer", rect, 0.0, |ui| {
            let frame = ui.available_rect_before_wrap();
            super::layout::paper_frame(ui, frame, PAPER_DARK);
            let local;
            let choices = if let Some(choices) = portals { choices } else {
                local = FixtureChoices::new(world, owner, state.dev_god_mode, stock.fixtures());
                &local
            };
            skin::region(ui, frame.shrink(INSET), |ui| {
                fixtures(ui, ctx, tex, assets, choices, state, tool, actions, tab);
            });
        });
    }
    //刚点选的模板或配件会关闭材质栏，不能再用新工具绘制上一份色板。
    if let Some(rect) = panels.materials && state.custom_build.drawers.contains(&BuildDrawer::Materials) {
        layout.area(ctx, "building3_material_drawer", rect, 0.0, |ui| {
            super::materials::draw(ui, tex, assets, state, tool, actions, stock);
        });
    }
}

//工坊、家具、储物和装饰按分类分行，数量和品质徽章分开绘制。
pub(super) fn fixtures(ui: &mut Ui, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase,
            choices: &FixtureChoices, state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions, tab_idx: u8) {
    let tabs = &assets.building.fixtures;
    let tab = match tab_idx {
        0 => &tabs.doors,
        1 => &tabs.windows,
        2 => &tabs.furniture,
        _ => &tabs.decoration,
    };
    let draft = stock::DraftStock::new(assets, &state.active_draft.fixtures);
    let active = match *tool {
        ToolMode::BuildPortal => Some(state.active_draft.portal_uri.as_str()),
        ToolMode::BuildFixture => state.selected_furniture_uri.as_deref(),
        _ => None,
    }.and_then(|uri| assets.resources.find(uri));
    let quality = state.active_draft.fixture_quality.filter(|&q| q > 1);
    let expanded = state.custom_build.expanded_drawer == Some(BuildDrawer::Fixtures(tab_idx));
    let (search_id, step, locate_item) = header::draw(ui, tex, assets, state, actions, tab_idx, tab,
        choices, &draft, active, quality);
    let q = state.custom_build.fixture_search[tab_idx as usize].trim().to_lowercase();
    let stock_only = state.custom_build.fixture_stock_only[tab_idx as usize];

    let width = ui.available_width() - ui.spacing().scroll.allocated_width();
    let columns = ((width + 4.0) / if expanded { 164.0 } else { 59.0 }).floor().max(1.0) as usize;
    let (col_step, cell_w, inset) = if expanded {
        let w = (width - (columns - 1) as f32 * 4.0) / columns as f32;
        (w + 4.0, w, 0.0)
    } else { (59.0, ICON_SIZE, ((width - (columns as f32 * 59.0 - 4.0)) * 0.5).max(0.0)) };
    let header_height = if tab.groups.len() > 1 { GROUP_HEIGHT } else { 0.0 };
    //折叠状态按页签与原始分组序号暂存，搜索时自动展开且不覆盖旧状态。
    let collapse_id = |idx| egui::Id::new(("fixture_group_collapsed", tab_idx, idx));
    let mut height = 0.0;
    let mut center = None;
    //目录分类直接取原实体标注，栅栏门、墙饰等物件不根据文件名猜测。
    let mut groups = Vec::new();
    for (group_idx, group) in tab.groups.iter().enumerate() {
        let label = lang::label(&group.label);
        let items = choices.group(assets, group, &draft, &q, stock_only, state.dev_god_mode);
        if items.is_empty() { continue; }
        let top = height;
        height += header_height;
        let marked = active.and_then(|id| items.iter().position(|item| item.matches(id, quality)));
        if locate_item && let Some(i) = marked {
            ui.data_mut(|d| d.remove::<bool>(collapse_id(group_idx)));
            let row = height + (i / columns) as f32 * ROW_STEP;
            center = Some(row - (ui.available_height() + header_height - ICON_SIZE) * 0.5);
        }
        let collapsed = header_height > 0.0 && q.is_empty()
            && ui.data(|d| d.get_temp::<bool>(collapse_id(group_idx)).unwrap_or(false));
        if !collapsed { height += items.len().div_ceil(columns) as f32 * ROW_STEP; }
        groups.push((group_idx, label, items, top, marked, collapsed));
    }
    let height = (height - ROW_GAP).max(0.0);
    //折叠组不参与键盘浏览，同一件家具跨品质、跨分类时各有独立光标。
    let filter = egui::Id::new((&q, stock_only));
    let keys = groups.iter().filter(|g| !g.5).flat_map(|g| {
        g.2.iter().enumerate().map(move |(i, choice)| {
            let key = egui::Id::new((g.0, choice.item.resource_id, choice.quality.filter(|&v| v > 1)));
            (g.0, i, key)
        })
    });
    let page = columns * (((ui.available_height() - header_height + ROW_GAP) / ROW_STEP) as usize).max(1);
    let cursor = results::navigate(ctx, search_id, filter, keys.clone().map(|e| e.2), step, page);
    let focus = cursor.index.and_then(|i| keys.clone().nth(i)).map(|(group, i, _)| (group, i));
    //按分组编号在本帧重找标题，避免折叠、补货或调整窗口后沿用旧行高。
    let jump = egui::Id::new(("fixture_group_jump", tab_idx));
    let locate = ui.data_mut(|d| d.remove_temp::<(usize, f32)>(jump)).and_then(|(id, offset)| {
        groups.iter().find(|g| g.0 == id).map(|g| g.3 - offset)
    }).or(center);
    //普通库存和同一配件的制作入口占同一格，补货时保持浏览位置。
    let positions = groups.iter().flat_map(|(group, _, items, top, marked, collapsed)| {
        items.iter().enumerate().map(move |(i, choice)| {
            let (min_y, max_y) = if *collapsed {
                (*top, *top + header_height - ROW_GAP)
            } else {
                let row = *top + header_height + (i / columns) as f32 * ROW_STEP;
                (row - header_height, row + ICON_SIZE)
            };
            let key = (group, choice.item.resource_id, choice.quality.filter(|&q| q > 1));
            ListItem::new(key, min_y, max_y, *marked == Some(i))
                .browsing(focus.map(|at| at == (*group, i)), cursor.moved)
                .under_header(if *collapsed { 0.0 } else { header_height })
        })
    });
    super::list_scroll(ui, ("building3_fixtures", tab_idx), filter, height, ROW_STEP, positions, locate)
        .show_viewport(ui, |ui, view| {
            let scrolled = super::scrolled_since_press(ui, view.top());
            if groups.is_empty() {
                ui.label(match (q.is_empty(), stock_only) {
                    (true, true) => lang::tr("ui.build_designer.spare_parts_stock_stock_only"),
                    (true, false) => lang::tr("ui.build_designer.must_appoint_tradesman_acquire_finished"),
                    (false, true) => lang::tr("ui.build_designer.matching_spare_parts_stock_please"),
                    (false, false) => lang::tr("ui.build_designer.matching_parts_please_change_search"),
                });
                //只清空当前页筛选条件，保留正在放置的家具或门窗。
                if !q.is_empty() || stock_only {
                    ui.add_space(6.0);
                    let label = match (q.is_empty(), stock_only) {
                        (true, true) => lang::tr("ui.build_designer.close_inventory_only"),
                        (false, false) => lang::tr("ui.build_designer.empty_search"),
                        _ => lang::tr("ui.build_designer.reset_search_inventory_only"),
                    };
                    let btn_w = if !q.is_empty() && stock_only { 148.0 } else { 96.0 };
                    if paper_btn(ui, label, false, vec2(width.min(btn_w), SEARCH_HEIGHT))
                        .on_hover_text(lang::tr("ui.build_designer.reset_current_page_search_inventory"))
                        .clicked()
                    {
                        state.custom_build.fixture_search[tab_idx as usize].clear();
                        state.custom_build.fixture_stock_only[tab_idx as usize] = false;
                        egui::TextEdit::store_state(ui.ctx(), search_id, Default::default());
                        actions.sfx.push(crate::audio::SfxKind::BuildButton);
                    }
                }
                return;
            }
            //分组标题、格子和滚动定位共用同一组坐标，只提交当前视口内的行。
            let origin = ui.max_rect().min;
            ui.set_height(height);
            let clip = ui.clip_rect();
            for (n, group) in groups.iter().enumerate() {
                let (group_idx, label, ref items, mut top, marked, collapsed) = *group;
                let rows = if collapsed { 0 } else { items.len().div_ceil(columns) };
                let group_end = top + header_height + rows as f32 * ROW_STEP;
                if group_end <= view.top() || top >= view.bottom() { continue; }
                //分类名随当前组停在列表上沿。下一组到达时把它顶走，标题下的图标不可点击。
                if header_height > 0.0 {
                    let y = view.top().clamp(top, group_end - header_height);
                    let header = Rect::from_min_size(origin + vec2(0.0, y), vec2(width, header_height - ROW_GAP));
                    if let Some(change) = sections::header(ui, header, tab_idx, group_idx, label, items.len(),
                        n, groups.len(), collapsed, q.is_empty(), scrolled)
                    {
                        //折叠时标题留在当前高度，前后翻组时把目标标题移到列表顶部。
                        let target = match change {
                            sections::Change::Previous => (groups[n - 1].0, 0.0),
                            sections::Change::Next => (groups[n + 1].0, 0.0),
                            sections::Change::Toggle => {
                                ui.data_mut(|d| d.insert_temp(collapse_id(group_idx), !collapsed));
                                (group_idx, (y - view.top()).max(0.0))
                            }
                        };
                        ui.data_mut(|d| d.insert_temp(jump, target));
                        ui.ctx().request_repaint();
                        actions.sfx.push(crate::audio::SfxKind::BuildButton);
                    }
                    if collapsed { continue; }
                    ui.set_clip_rect(clip.with_min_y(clip.top().max(header.bottom() + ROW_GAP)));
                    top += header_height;
                }
                let first = ((ui.clip_rect().top() - origin.y - top) / ROW_STEP).floor().max(0.0) as usize;
                let end = ((view.bottom() - top) / ROW_STEP).ceil().max(0.0) as usize;
                for row in first..end.min(rows) {
                    for index in row * columns..((row + 1) * columns).min(items.len()) {
                        let pos = origin + vec2(inset + (index % columns) as f32 * col_step, top + row as f32 * ROW_STEP);
                        let rect = Rect::from_min_size(pos, vec2(cell_w, ICON_SIZE));
                        let focused = focus == Some((group_idx, index));
                        card::draw(ui, ctx, tex, assets, state, tool, actions, tab_idx, items[index],
                            rect, marked == Some(index), scrolled, focused && cursor.accept);
                        if focused { results::outline(ui, rect); }
                    }
                }
                ui.set_clip_rect(clip);
            }
        });
}

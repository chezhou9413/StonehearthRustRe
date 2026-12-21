use sh_assets::i18n as lang;
use crate::ui_build::BuildDrawer;
use egui::{Context, Id, Rect};

pub(crate) mod results;
use results::Step;

const TEMPLATES_SEARCH_ID: &str = "build_designer_search_templates";
const FIXTURES_SEARCH_ID: &str = "build_designer_search_fixtures";

//返回侧栏搜索输入框的稳定控件标识。
pub(crate) fn id(drawer: BuildDrawer) -> Id {
    match drawer {
        BuildDrawer::Templates => Id::new(TEMPLATES_SEARCH_ID),
        BuildDrawer::Fixtures(tab) => Id::new((FIXTURES_SEARCH_ID, tab)),
        BuildDrawer::Materials => Id::new("build_designer_search_materials"),
        _ => unreachable!("{}", lang::tr("ui.build_designer.s_search_box_building_panel")),
    }
}

//侧栏和放大窗口都按当前抽屉定位搜索框。
pub(super) fn focus(ctx: &Context, state: &crate::ui::UiState, drawer: BuildDrawer) {
    let query = match drawer {
        BuildDrawer::Templates => &state.template_search,
        BuildDrawer::Fixtures(tab) => &state.custom_build.fixture_search[tab as usize],
        BuildDrawer::Materials => &state.custom_build.material_search,
        BuildDrawer::Costs => return,
    };
    crate::ui_build_templates::focus_search(ctx, id(drawer), query);
}

//返回侧栏搜索图标的检索方式提示文本。
pub(crate) fn hint(drawer: BuildDrawer) -> &'static str {
    match drawer {
        BuildDrawer::Templates => lang::tr("ui.build_designer.ctrl_f_search_template_combine"),
        BuildDrawer::Fixtures(_) => lang::tr("ui.build_designer.ctrl_f_search_accessories_grouped"),
        BuildDrawer::Materials => lang::tr("ui.build_designer.ctrl_f_search_painting_current"),
        _ => "",
    }
}

//先让输入法完成选字。上下键和翻页键交给结果列表，左右键仍用于编辑文字。
pub(crate) fn capture(ui: &egui::Ui, id: Id, query: &str) -> Option<Step> {
    use egui::{Event, ImeEvent, Key, Modifiers};
    let ime = id.with("preedit");
    if !ui.memory(|m| m.has_focus(id)) {
        ui.data_mut(|d| d.remove::<bool>(ime));
        return None;
    }
    let mut composing = ui.data(|d| d.get_temp::<bool>(ime).unwrap_or_default());
    let mut editing = false;
    ui.input(|input| {
        for event in &input.events {
            match event {
                Event::Ime(event) => {
                    editing = true;
                    match event {
                        ImeEvent::Preedit(text) => composing = !text.is_empty(),
                        ImeEvent::Commit(_) | ImeEvent::Disabled => composing = false,
                        ImeEvent::Enabled => {}
                    }
                }
                Event::Text(_) | Event::Paste(_) | Event::Cut
                    | Event::Key { key: Key::Backspace | Key::Delete, pressed: true, .. } => editing = true,
                _ => {}
            }
        }
    });
    ui.data_mut(|d| d.insert_temp(ime, composing));
    let layer = ui.layer_id();
    if editing || composing || !ui.is_enabled() || ui.ctx().is_context_menu_open()
        || ui.memory(|m| m.any_popup_open() || !m.allows_interaction(layer)) { return None; }

    let can_accept = !query.trim().is_empty() || results::has_cursor(ui.ctx(), id);
    ui.input_mut(|input| {
        if !input.modifiers.is_none() { return None; }
        for (key, step) in [(Key::ArrowUp, Step::Previous), (Key::ArrowDown, Step::Next),
                           (Key::PageUp, Step::PageUp), (Key::PageDown, Step::PageDown)] {
            if input.consume_key(Modifiers::NONE, key) { return Some(step); }
        }
        if can_accept {
            let pressed = input.events.iter().any(|e| matches!(e,
                Event::Key { key: Key::Enter, pressed: true, repeat: false, .. }));
            if input.consume_key(Modifiers::NONE, Key::Enter) && pressed { return Some(Step::Accept); }
        }
        None
    })
}

//计算当前帧搜索快捷键应命中的可见侧栏面板。
pub(super) fn target(
    ctx: &Context,
    drawers: &[BuildDrawer],
    templates: Option<Rect>,
    fixtures: Option<(u8, Rect)>,
    materials: Option<Rect>,
) -> Option<BuildDrawer> {
    let (blocked, focused) = ctx.memory(|m| {
        (m.top_modal_layer().is_some() || m.any_popup_open(), m.focused())
    });
    if blocked || ctx.is_context_menu_open() {
        return None;
    }

    let visible = |drawer: BuildDrawer| match drawer {
        BuildDrawer::Templates => templates,
        BuildDrawer::Fixtures(tab) => fixtures.filter(|(active, _)| *active == tab).map(|(_, r)| r),
        _ => None,
    };
    let mut options = drawers.iter().rev().copied().filter(|&drawer| visible(drawer).is_some());
    //其他输入框持有焦点时保留其快捷键，搜索框之间允许按鼠标位置切换。
    let current = if let Some(focus) = focused {
        Some(options.clone().find(|&drawer| focus == id(drawer))?)
    } else { None };
    let hovered = ctx.pointer_hover_pos().and_then(|p| {
        //紧凑色板没有输入框，明确指向色板时才优先打开放大检索。
        if materials.is_some_and(|r| r.contains(p)) { return Some(BuildDrawer::Materials); }
        options.clone().find(|&drawer| visible(drawer).is_some_and(|r| r.contains(p)))
    });
    hovered.or(current).or_else(|| options.next()).or_else(|| materials.map(|_| BuildDrawer::Materials))
}

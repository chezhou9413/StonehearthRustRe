use egui::{Context, Id};

//建筑清单搜索结果的键盘导航动作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Previous,
    Next,
    PageUp,
    PageDown,
    Accept,
}

//建筑清单搜索结果的光标位置与本帧导航状态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Cursor {
    pub index: Option<usize>,
    pub moved: bool,
    pub accept: bool,
}

//筛选词或焦点变化时清除光标，不能用旧的行号选中其他物品。
pub(crate) fn clear(ctx: &Context, id: Id) {
    ctx.data_mut(|d| d.remove::<(Id, Id)>(id.with("results")));
}

//空搜索只有在已经用键盘选中一项时才接受回车。
pub(super) fn has_cursor(ctx: &Context, id: Id) -> bool {
    ctx.data(|d| d.get_temp::<(Id, Id)>(id.with("results")).is_some())
}

//输入框失焦时保留鼠标选择，列表仅在有光标或按下导航键时查找结果。
pub(crate) fn navigate(
    ctx: &Context,
    id: Id,
    filter: Id,
    keys: impl Iterator<Item = Id> + Clone,
    action: Option<Step>,
    page: usize,
) -> Cursor {
    let state = id.with("results");
    let saved = ctx.data(|d| d.get_temp::<(Id, Id)>(state));
    if !ctx.memory(|m| m.has_focus(id)) {
        if saved.is_some() { clear(ctx, id); }
        return Cursor::default();
    }
    let current = match saved {
        Some((old, key)) if old == filter => {
            let Some(index) = keys.clone().position(|k| k == key) else {
                //库存、分类或解锁条件发生变化时取消本次确认。
                clear(ctx, id);
                return Cursor::default();
            };
            Some(index)
        }
        Some(_) => {
            clear(ctx, id);
            return Cursor::default();
        }
        None => None,
    };
    let Some(step) = action else { return Cursor { index: current, ..Cursor::default() }; };
    let target = match (current, step) {
        (None, Step::Previous | Step::PageUp) => usize::MAX,
        (None, _) => 0,
        (Some(i), Step::Previous) => i.saturating_sub(1),
        (Some(i), Step::Next) => i + 1,
        (Some(i), Step::PageUp) => i.saturating_sub(page.max(1)),
        (Some(i), Step::PageDown) => i.saturating_add(page.max(1)),
        (Some(i), Step::Accept) => i,
    };
    //向下翻过末行时停在最后一项，迭代器直接读取原清单，无需另建结果数组。
    let Some((index, key)) = keys.enumerate().take(target.saturating_add(1)).last() else {
        return Cursor::default();
    };
    let accept = step == Step::Accept;
    if accept {
        clear(ctx, id);
        ctx.memory_mut(|m| m.surrender_focus(id));
    } else {
        ctx.data_mut(|d| d.insert_temp(state, (filter, key)));
    }
    Cursor { index: Some(index), moved: true, accept }
}

//导航的描边与已选物品的内置标记分开，按回车前不会改变工具。
pub(crate) fn outline(ui: &egui::Ui, rect: egui::Rect) {
    ui.painter().rect_stroke(rect.shrink(1.0), 1.0, (2.0, super::super::PAPER_GOLD), egui::StrokeKind::Inside);
}

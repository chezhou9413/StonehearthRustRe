use egui::{Pos2, Rect, Vec2, vec2};

use super::{COLUMNS, STEP, SWATCH};

const EXPANDED_GAP: f32 = 6.0;
const MIN_CARD: f32 = 84.0;
const LARGE_SWATCH: f32 = 50.0;

//色板画刷网格的布局参数与单元格定位计算。
pub(super) struct Grid {
    columns: usize,
    pub(super) step: f32,
    pub(super) height: f32,
    count: usize,
    col_step: f32,
    cell_size: Vec2,
    swatch_local: Rect,
    label_local: Option<Rect>,
}

impl Grid {
    //根据可用净宽、展开状态和条目数计算网格布局。
    pub(super) fn new(width: f32, expanded: bool, count: usize) -> Self {
        let width = width.max(0.0);
        let (columns, col_step, step, cell_size, swatch_local, label_local) = if expanded {
            let columns = ((width + EXPANDED_GAP) / (MIN_CARD + EXPANDED_GAP)).floor().max(1.0) as usize;
            let card_w = ((width + EXPANDED_GAP) / columns as f32).floor() - EXPANDED_GAP;
            let size = vec2(card_w, 84.0);
            let swatch = Rect::from_min_size(Pos2::new((card_w - LARGE_SWATCH) * 0.5, 6.0), Vec2::splat(LARGE_SWATCH));
            let label = Rect::from_min_size(Pos2::new(4.0, swatch.bottom() + 4.0), vec2(card_w - 8.0, 20.0));
            (columns, card_w + EXPANDED_GAP, size.y + EXPANDED_GAP, size, swatch, Some(label))
        } else {
            let columns = (((width + STEP - SWATCH) / STEP).floor() as usize).clamp(1, COLUMNS);
            let size = Vec2::splat(SWATCH);
            (columns, STEP, STEP, size, Rect::from_min_size(Pos2::ZERO, size), None)
        };
        let rows = count.div_ceil(columns);
        let height = (rows as f32 * step - (step - cell_size.y)).max(0.0);
        Self { columns, step, height, count, col_step, cell_size, swatch_local, label_local }
    }

    //最后一行底部没有间距，翻页时仍计入完整显示的色块。
    pub(super) fn page_len(&self, height: f32) -> usize {
        self.columns * (((height + self.step - self.cell_size.y) / self.step) as usize).max(1)
    }

    //返回指定条目所在行相对于内容顶部的顶底位置。
    pub(super) fn row(&self, index: usize) -> (f32, f32) {
        let top = (index / self.columns) as f32 * self.step;
        (top, top + self.cell_size.y)
    }

    //根据相对视口返回可见条目的索引范围。
    pub(super) fn visible(&self, view: Rect) -> std::ops::Range<usize> {
        let first = (view.top() / self.step).floor() as usize;
        let end = (view.bottom() / self.step).ceil() as usize;
        first * self.columns..(end * self.columns).min(self.count)
    }

    //返回指定条目的可点击卡片、正方色块和文字区域。
    pub(super) fn cell(&self, origin: Pos2, index: usize) -> (Rect, Rect, Option<Rect>) {
        let col = (index % self.columns) as f32;
        let row = (index / self.columns) as f32;
        let pos = origin + vec2(col * self.col_step, row * self.step);
        let card = Rect::from_min_size(pos, self.cell_size);
        let shift = pos.to_vec2();
        let swatch = self.swatch_local.translate(shift);
        let label = self.label_local.map(|rect| rect.translate(shift));
        (card, swatch, label)
    }

    //计算使目标条目所在行在视口内居中的滚动偏移。
    pub(super) fn locate(&self, index: usize, viewport_height: f32) -> f32 {
        let viewport = viewport_height.max(0.0);
        let max_offset = (self.height - viewport).max(0.0);
        let (top, bottom) = self.row(index);
        let target = (top + bottom - viewport) * 0.5;
        target.clamp(0.0, max_offset)
    }
}

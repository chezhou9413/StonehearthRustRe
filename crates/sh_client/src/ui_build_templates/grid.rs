const CARD_GAP: f32 = 4.0;
const MIN_EXPANDED_CARD_WIDTH: f32 = 310.0;
const MAX_EXPANDED_COLS: usize = 3;
const TARGET_ROW_HEIGHT: f32 = 90.0;
const MIN_VISIBLE_ROWS: f32 = 2.0;

//建筑模板卡片网格布局，只计算行列几何与可见范围。
#[derive(Debug, Clone, Copy)]
pub(super) struct Grid {
    pub row_height: f32,
    pub height: f32,
    cols: usize,
    count: usize,
    columns: [(f32, f32); MAX_EXPANDED_COLS],
}

impl Grid {
    //按净宽、视口高度、展开状态与卡片总数构建网格布局。
    pub(super) fn new(width: f32, viewport_height: f32, expanded: bool, count: usize) -> Self {
        let width = width.max(0.0);
        let cols = column_count(width, expanded);

        //按净宽等分各列并取整内部边界，最后一列贴齐右边界以避免累积缝隙。
        let usable = (width - (cols - 1) as f32 * CARD_GAP).max(0.0);
        let mut columns = [(0.0, 0.0); MAX_EXPANDED_COLS];
        for (col, span) in columns[..cols].iter_mut().enumerate() {
            let gap = col as f32 * CARD_GAP;
            let left = (col as f32 * usable / cols as f32).floor() + gap;
            let right = if col + 1 == cols { width }
                else { ((col + 1) as f32 * usable / cols as f32).floor() + gap };
            *span = (left, right);
        }

        //矮面板尽量显示两行，高面板保持行高，避免跨过整行时所有卡片同时跳动。
        let row_height = (viewport_height / MIN_VISIBLE_ROWS).clamp(super::MIN_CARD, TARGET_ROW_HEIGHT);
        let total_rows = count.div_ceil(cols);
        let height = total_rows as f32 * row_height;

        Self {
            row_height,
            height,
            cols,
            count,
            columns,
        }
    }

    //翻页按当前列数和完整可见行数计算。
    pub(super) fn page_len(&self, height: f32) -> usize {
        self.cols * ((height / self.row_height) as usize).max(1)
    }

    //传入卡片下标，同一行的卡片共用滚动锚点和命中边界。
    pub(super) fn row(&self, index: usize) -> (f32, f32) {
        let row = index / self.cols;
        (row as f32 * self.row_height, (row + 1) as f32 * self.row_height)
    }

    //只提交与视口相交的行，末行按实际模板数截断。
    pub(super) fn visible(&self, view: egui::Rect) -> std::ops::Range<usize> {
        let first = (view.top() / self.row_height).floor() as usize;
        let end = (view.bottom() / self.row_height).ceil() as usize;
        (first * self.cols).min(self.count)..(end * self.cols).min(self.count)
    }

    //计算指定卡片的矩形，纵向边界与 row 保持同坐标。
    pub(super) fn card(&self, origin: egui::Pos2, index: usize) -> egui::Rect {
        let (left, right) = self.columns[index % self.cols];
        let (top, bottom) = self.row(index);
        egui::Rect::from_min_max(
            egui::Pos2::new(origin.x + left, origin.y + top),
            egui::Pos2::new(origin.x + right, origin.y + bottom),
        )
    }
}

//根据展开状态与净宽决定列数，侧栏固定一列，放大模式最多三列且单卡不窄于 310。
fn column_count(width: f32, expanded: bool) -> usize {
    if !expanded {
        return 1;
    }
    ((width + CARD_GAP) / (MIN_EXPANDED_CARD_WIDTH + CARD_GAP))
        .floor()
        .clamp(1.0, MAX_EXPANDED_COLS as f32) as usize
}

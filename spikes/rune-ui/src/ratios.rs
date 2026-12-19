//! 布局比例与像素换算：复刻旧版 `ColumnRatios`、`MainWindow.ApplyRatio/GetRatio` 与
//! `WindowSizeRules` 的纯规则，供分隔条拖拽、窗口缩放与弹窗尺寸夹取共用。

/// 旧版左栏默认比例（1296 px 中占 260 px）。
pub const DEFAULT_LEFT: f64 = 260.0 / 1296.0;
/// 旧版右栏默认比例（1296 px 中占 380 px）。
pub const DEFAULT_RIGHT: f64 = 380.0 / 1296.0;
pub const MIN_SIDE: f64 = 0.02;
pub const MAX_SIDE: f64 = 0.85;
pub const MIN_MIDDLE: f64 = 0.10;

/// 旧版左右栏内部上下分割的默认比例（0.6）与范围（0.15..=0.85）。
pub const DEFAULT_TOP: f64 = 0.6;
pub const MIN_TOP: f64 = 0.15;
pub const MAX_TOP: f64 = 0.85;

/// 主窗口内容区左右 padding 与分隔条宽度（逻辑点）。
pub const WINDOW_PAD: f32 = 8.0;
pub const SPLITTER: f32 = 8.0;

/// 最小像素尺寸约束（防止窄窗口把某一栏压没）。
pub const MIN_LEFT_PX: f32 = 160.0;
pub const MIN_RIGHT_PX: f32 = 200.0;
pub const MIN_CENTER_PX: f32 = 280.0;
pub const MIN_TOP_PX: f32 = 100.0;
pub const MIN_BOTTOM_PX: f32 = 80.0;

/// 弹窗默认/最小尺寸（逻辑点）。
pub const MIN_DIALOG_W: f32 = 280.0;
pub const MIN_DIALOG_H: f32 = 200.0;
pub const DEFAULT_DIALOG_W: f32 = 420.0;
pub const DEFAULT_DIALOG_H: f32 = 320.0;

fn normalize_side(value: f64, fallback: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value.clamp(MIN_SIDE, MAX_SIDE)
    } else {
        fallback
    }
}

/// 三栏比例归一化：非法/非正回退默认值；每个侧栏限制在 `MIN_SIDE..=MAX_SIDE`；
/// 若两侧之和把中间栏压到小于 `MIN_MIDDLE`，同时按比例缩小两侧。
pub fn normalize_columns(left: f64, right: f64) -> (f64, f64) {
    let mut left = normalize_side(left, DEFAULT_LEFT);
    let mut right = normalize_side(right, DEFAULT_RIGHT);
    let maximum = 1.0 - MIN_MIDDLE;
    if left + right > maximum {
        let scale = maximum / (left + right);
        left *= scale;
        right *= scale;
    }
    (left, right)
}

/// 上下分割比例：非有限值回退 0.6，其余夹取到 0.15..=0.85（对应 `ApplyRatio`/`SanitizeRatio`）。
pub fn normalize_top(ratio: f64) -> f64 {
    if ratio.is_finite() {
        ratio.clamp(MIN_TOP, MAX_TOP)
    } else {
        DEFAULT_TOP
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColumnLayout {
    pub window_width: f32,
    /// 三栏共同分配的总宽度（不含分隔条与窗口 padding）。
    pub pane_total: f32,
    pub left: f32,
    pub center: f32,
    pub right: f32,
    /// 归一化后的比例（即本次实际用于分配的比例）。
    pub left_ratio: f64,
    pub right_ratio: f64,
}

/// 把三栏比例换算为像素宽度；窗口缩放时按比例还原，同时满足最小宽度约束。
///
/// 当可用宽度小于三个最小宽度之和时，以最小宽度之和作为布局总宽（内容会超出窗口并被裁剪），
/// 保证每栏都不低于其最小宽度。
pub fn column_layout(window_width: f32, left_ratio: f64, right_ratio: f64) -> ColumnLayout {
    let (left_ratio, right_ratio) = normalize_columns(left_ratio, right_ratio);
    let window_width = if window_width.is_finite() {
        window_width.max(0.0)
    } else {
        0.0
    };
    let avail = (window_width - 2.0 * WINDOW_PAD - 2.0 * SPLITTER).max(0.0);
    let mins = [MIN_LEFT_PX, MIN_CENTER_PX, MIN_RIGHT_PX];
    let min_sum: f32 = mins.iter().sum();
    let pane_total = avail.max(min_sum);
    let mut widths = [
        (pane_total as f64 * left_ratio) as f32,
        (pane_total as f64 * (1.0 - left_ratio - right_ratio)) as f32,
        (pane_total as f64 * right_ratio) as f32,
    ];
    // 把低于最小值的缺口从高于最小值的窗格按余量比例扣除（water-filling），保持总和不变。
    for _ in 0..4 {
        let deficit: f32 = (0..3).map(|i| (mins[i] - widths[i]).max(0.0)).sum();
        if deficit <= 1e-4 {
            break;
        }
        for i in 0..3 {
            if widths[i] < mins[i] {
                widths[i] = mins[i];
            }
        }
        let slack: f32 = (0..3).map(|i| (widths[i] - mins[i]).max(0.0)).sum();
        if slack <= 1e-6 {
            break;
        }
        let take = deficit.min(slack);
        for i in 0..3 {
            let s = (widths[i] - mins[i]).max(0.0);
            if s > 0.0 {
                widths[i] -= take * s / slack;
            }
        }
    }
    ColumnLayout {
        window_width,
        pane_total,
        left: widths[0],
        center: widths[1],
        right: widths[2],
        left_ratio,
        right_ratio,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VerticalLayout {
    pub ratio: f64,
    pub top: f32,
    pub bottom: f32,
    /// 可用于上下两块的像素总高（列高减去分隔条）。
    pub avail: f32,
}

/// 把单列上下比例换算为像素高度，含最小高度约束。
pub fn vertical_layout(column_height: f32, ratio: f64) -> VerticalLayout {
    let ratio = normalize_top(ratio);
    let column_height = if column_height.is_finite() {
        column_height.max(0.0)
    } else {
        0.0
    };
    let avail = (column_height - SPLITTER).max(0.0);
    let min_sum = MIN_TOP_PX + MIN_BOTTOM_PX;
    let total = avail.max(min_sum);
    let mut top = (total as f64 * ratio) as f32;
    let mut bottom = total - top;
    if top < MIN_TOP_PX {
        top = MIN_TOP_PX;
        bottom = total - top;
    }
    if bottom < MIN_BOTTOM_PX {
        bottom = MIN_BOTTOM_PX;
        top = total - bottom;
    }
    VerticalLayout {
        ratio,
        top,
        bottom,
        avail: total,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitterKind {
    Left,
    Right,
    LeftHorizontal,
    RightHorizontal,
}

/// 水平分隔条拖拽换算：`dx` 为自按下以来的累计位移（窗口逻辑点）。
///
/// 左侧分隔条右拖增加左栏比例；右侧分隔条右拖减少右栏比例（因为右栏在分隔条右侧）。
/// 返回归一化后的 `(left, right)`。
pub fn drag_columns(
    start_left: f64,
    start_right: f64,
    kind: SplitterKind,
    dx: f32,
    pane_total: f32,
) -> (f64, f64) {
    let delta = if pane_total.is_finite() && pane_total > 0.0 {
        f64::from(dx) / f64::from(pane_total)
    } else {
        0.0
    };
    // 注意：旧版 Normalize 把非正数当作“未保存”回退默认值；拖拽拖过头得到负值时必须先夹到
    // MIN_SIDE，否则会突然跳回默认比例。
    match kind {
        SplitterKind::Left => normalize_columns((start_left + delta).max(MIN_SIDE), start_right),
        SplitterKind::Right => normalize_columns(start_left, (start_right - delta).max(MIN_SIDE)),
        _ => normalize_columns(start_left, start_right),
    }
}

/// 垂直分隔条拖拽换算：`dy` 为向下拖拽的累计位移；`avail` 为列高减去分隔条。
pub fn drag_vertical(start_ratio: f64, dy: f32, avail: f32) -> f64 {
    let delta = if avail.is_finite() && avail > 0.0 {
        f64::from(dy) / f64::from(avail)
    } else {
        0.0
    };
    normalize_top(start_ratio + delta)
}

/// 复刻 `WindowSizeRules.TryClamp`：保存的尺寸非有限/非正时返回 `None`；
/// 工作区小于最小值时最小值优先（`max = max(work_area, min)`）。
pub fn try_clamp_size(
    width: f64,
    height: f64,
    min_width: f64,
    min_height: f64,
    max_width: f64,
    max_height: f64,
) -> Option<(f64, f64)> {
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return None;
    }
    let minimum_width = if min_width.is_finite() && min_width > 0.0 {
        min_width
    } else {
        200.0
    };
    let minimum_height = if min_height.is_finite() && min_height > 0.0 {
        min_height
    } else {
        150.0
    };
    let maximum_width = if max_width.is_finite() && max_width > 0.0 {
        max_width.max(minimum_width)
    } else {
        f64::INFINITY
    };
    let maximum_height = if max_height.is_finite() && max_height > 0.0 {
        max_height.max(minimum_height)
    } else {
        f64::INFINITY
    };
    Some((
        width.clamp(minimum_width, maximum_width),
        height.clamp(minimum_height, maximum_height),
    ))
}

/// 弹窗尺寸夹取：有有效保存值时夹取到 `[min, max]`；无保存值或保存值非法时使用默认尺寸
/// 并同样夹取到 `[min, max]`。
pub fn clamp_dialog_size(
    saved: Option<(f32, f32)>,
    min: (f32, f32),
    max: (f32, f32),
    fallback: (f32, f32),
) -> (f32, f32) {
    let pick = |w: f32, h: f32| {
        try_clamp_size(
            w as f64,
            h as f64,
            min.0 as f64,
            min.1 as f64,
            max.0 as f64,
            max.1 as f64,
        )
    };
    let (w, h) = saved
        .and_then(|(w, h)| pick(w, h))
        .or_else(|| pick(fallback.0, fallback.1))
        .unwrap_or((f64::from(fallback.0), f64::from(fallback.1)));
    (w as f32, h as f32)
}

/// 交互式调整弹窗尺寸时使用：把当前尺寸直接夹取到 `[min, max]`。
///
/// 与 [`clamp_dialog_size`]（恢复保存值）不同：拖拽反向过头得到 `<= 0` 的尺寸不能当作“缺失”
/// 回退默认尺寸，否则弹窗会突然从最小尺寸跳回默认大小；非有限值同样回退到当前有效值。
pub fn clamp_resized_size(
    width: f32,
    height: f32,
    min: (f32, f32),
    max: (f32, f32),
    fallback: (f32, f32),
) -> (f32, f32) {
    let min_w = if min.0.is_finite() && min.0 > 0.0 {
        min.0
    } else {
        200.0
    };
    let min_h = if min.1.is_finite() && min.1 > 0.0 {
        min.1
    } else {
        150.0
    };
    let max_w = if max.0.is_finite() && max.0 > 0.0 {
        max.0.max(min_w)
    } else {
        f32::INFINITY
    };
    let max_h = if max.1.is_finite() && max.1 > 0.0 {
        max.1.max(min_h)
    } else {
        f32::INFINITY
    };
    let fb_w = if fallback.0.is_finite() {
        fallback.0.clamp(min_w, max_w)
    } else {
        min_w
    };
    let fb_h = if fallback.1.is_finite() {
        fallback.1.clamp(min_h, max_h)
    } else {
        min_h
    };
    let w = if width.is_finite() { width } else { fb_w };
    let h = if height.is_finite() { height } else { fb_h };
    (w.clamp(min_w, max_w), h.clamp(min_h, max_h))
}

/// 旧版 `BrowseZoom`：每行 2–10 条，默认 5。
pub const MIN_ITEMS_PER_ROW: usize = 2;
pub const MAX_ITEMS_PER_ROW: usize = 10;
pub const DEFAULT_ITEMS_PER_ROW: usize = 5;

pub fn clamp_items_per_row(cols: usize) -> usize {
    cols.clamp(MIN_ITEMS_PER_ROW, MAX_ITEMS_PER_ROW)
}

pub const GRID_GAP: f32 = 10.0;
pub const CARD_LABEL_H: f32 = 24.0;

/// 每行 `cols` 条时缩略图框的高度（逻辑点），随缩放连续变化。
pub fn thumb_height(cols: usize) -> f32 {
    let cols = clamp_items_per_row(cols) as f32;
    260.0 - cols * 16.0
}

/// 卡片高度（缩略图 + 标签行）。
pub fn card_height(cols: usize) -> f32 {
    thumb_height(cols) + CARD_LABEL_H
}

/// 虚拟列表中每一行的固定节距（卡片高 + 行间距）。行元素本身也设为此高度（底部内边距
/// 留出间距），保证实测行高与估算完全一致、滚动偏移换算无误差。
pub fn row_pitch(cols: usize) -> f32 {
    card_height(cols) + GRID_GAP
}

pub fn grid_rows(items: usize, cols: usize) -> usize {
    if cols == 0 { 0 } else { items.div_ceil(cols) }
}

/// 缩放时保持顶部条目位置：由旧滚动偏移、旧/新列数与旧/新行节距求出顶部条目索引与
/// 新的滚动偏移（`new_offset_y = (top_item / new_cols) * new_pitch`）。
pub fn zoom_anchor(
    offset_y: f64,
    old_cols: usize,
    new_cols: usize,
    old_pitch: f32,
    new_pitch: f32,
    items: usize,
) -> (usize, f64) {
    let old_cols = old_cols.max(1);
    let new_cols = new_cols.max(1);
    let top_row = if old_pitch > 0.0 {
        (offset_y.max(0.0) / f64::from(old_pitch)).floor() as usize
    } else {
        0
    };
    let top_item = top_row
        .saturating_mul(old_cols)
        .min(items.saturating_sub(1));
    let new_row = if items == 0 { 0 } else { top_item / new_cols };
    (top_item, new_row as f64 * f64::from(new_pitch))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_ratio_normalization_matches_legacy_rules() {
        let (l, r) = normalize_columns(DEFAULT_LEFT, DEFAULT_RIGHT);
        assert!((l - DEFAULT_LEFT).abs() < 1e-12 && (r - DEFAULT_RIGHT).abs() < 1e-12);
        // 非法值回退默认
        let (l, r) = normalize_columns(f64::NAN, -1.0);
        assert!((l - DEFAULT_LEFT).abs() < 1e-12 && (r - DEFAULT_RIGHT).abs() < 1e-12);
        // 单侧夹取
        let (l, r) = normalize_columns(0.0, 0.0);
        assert!((l - DEFAULT_LEFT).abs() < 1e-12 && (r - DEFAULT_RIGHT).abs() < 1e-12);
        let (l, r) = normalize_columns(0.005, 0.99);
        assert!((l - MIN_SIDE).abs() < 1e-12 && (r - MAX_SIDE).abs() < 1e-12);
        // 两侧和超过 0.9 时按比例缩小，中间栏保留 0.10
        let (l, r) = normalize_columns(0.8, 0.7);
        assert!((l + r - 0.9).abs() < 1e-12);
        assert!((l / r - 0.8 / 0.7).abs() < 1e-9);
    }

    #[test]
    fn column_layout_preserves_ratios_and_min_widths_across_window_sizes() {
        let base = column_layout(1280.0, DEFAULT_LEFT, DEFAULT_RIGHT);
        let pane_total = 1280.0 - 2.0 * WINDOW_PAD - 2.0 * SPLITTER;
        assert!((base.pane_total - pane_total).abs() < 1e-3);
        assert!((base.left as f64 / base.pane_total as f64 - DEFAULT_LEFT).abs() < 1e-4);
        assert!((base.right as f64 / base.pane_total as f64 - DEFAULT_RIGHT).abs() < 1e-4);
        assert!((base.left as f64 / base.pane_total as f64 - base.left_ratio).abs() < 1e-4);
        // 宽窗口：比例保持不变
        let wide = column_layout(1600.0, 0.3, 0.35);
        assert!((wide.left as f64 / wide.pane_total as f64 - 0.3).abs() < 1e-4);
        assert!((wide.center as f64 / wide.pane_total as f64 - 0.35).abs() < 1e-4);
        assert!((wide.right as f64 / wide.pane_total as f64 - 0.35).abs() < 1e-4);
        // 窄窗口：每栏不小于最小宽度，总宽守恒
        let narrow = column_layout(640.0, 0.85, 0.05);
        assert!(narrow.left >= MIN_LEFT_PX - 1e-3);
        assert!(narrow.center >= MIN_CENTER_PX - 1e-3);
        assert!(narrow.right >= MIN_RIGHT_PX - 1e-3);
        assert!((narrow.left + narrow.center + narrow.right - narrow.pane_total).abs() < 1e-2);
    }

    #[test]
    fn drag_math_converts_pixels_to_ratio_and_clamps() {
        let pane_total = 1248.0;
        let (l, r) = drag_columns(0.2, 0.3, SplitterKind::Left, 124.8, pane_total);
        assert!((l - 0.3).abs() < 1e-6 && (r - 0.3).abs() < 1e-6);
        let (l, r) = drag_columns(0.2, 0.3, SplitterKind::Right, 124.8, pane_total);
        assert!((l - 0.2).abs() < 1e-6 && (r - 0.2).abs() < 1e-6);
        // 拖过头：夹取到最大/最小并保留中间 0.10
        let (l, r) = drag_columns(0.2, 0.3, SplitterKind::Left, 5000.0, pane_total);
        assert!(l <= MAX_SIDE + 1e-9);
        assert!((l + r - 0.9).abs() < 1e-9);
        let (l, r) = drag_columns(0.02, 0.3, SplitterKind::Left, -5000.0, pane_total);
        assert!((l - MIN_SIDE).abs() < 1e-9 && (r - 0.3).abs() < 1e-9);
        // 垂直
        let avail = 700.0;
        assert!((drag_vertical(0.6, 70.0, avail) - 0.7).abs() < 1e-6);
        assert!((drag_vertical(0.6, 10000.0, avail) - MAX_TOP).abs() < 1e-9);
        assert!((drag_vertical(0.6, -10000.0, avail) - MIN_TOP).abs() < 1e-9);
        assert!((drag_vertical(f64::NAN, 10.0, avail) - DEFAULT_TOP).abs() < 1e-9);
    }

    #[test]
    fn vertical_layout_clamps_and_keeps_total() {
        let v = vertical_layout(708.0 + SPLITTER, 0.6);
        assert!((v.avail - 708.0).abs() < 1e-3);
        assert!((v.top + v.bottom - v.avail).abs() < 1e-3);
        assert!((v.top as f64 / v.avail as f64 - 0.6).abs() < 1e-4);
        let tiny = vertical_layout(120.0, 0.9);
        assert!(tiny.top >= MIN_TOP_PX && tiny.bottom >= MIN_BOTTOM_PX);
        assert!((tiny.top + tiny.bottom - (MIN_TOP_PX + MIN_BOTTOM_PX)).abs() < 1e-3);
    }

    #[test]
    fn dialog_size_clamp_matches_window_size_rules() {
        let min = (MIN_DIALOG_W, MIN_DIALOG_H);
        let work = (1280.0, 800.0);
        let fallback = (DEFAULT_DIALOG_W, DEFAULT_DIALOG_H);
        assert_eq!(
            clamp_dialog_size(Some((5000.0, 5000.0)), min, work, fallback),
            work
        );
        assert_eq!(
            clamp_dialog_size(Some((10.0, 10.0)), min, work, fallback),
            min
        );
        assert_eq!(clamp_dialog_size(None, min, work, fallback), fallback);
        assert_eq!(
            clamp_dialog_size(Some((f32::NAN, 300.0)), min, work, fallback),
            fallback
        );
        // 工作区比最小值还小：最小值优先
        assert_eq!(
            clamp_dialog_size(Some((220.0, 120.0)), min, (220.0, 120.0), fallback),
            min
        );
        // 交互式反向拖过头：不能回退默认尺寸，必须夹到最小值
        assert_eq!(clamp_resized_size(-300.0, -200.0, min, work, fallback), min);
        assert_eq!(
            clamp_resized_size(9000.0, 9000.0, min, work, fallback),
            work
        );
    }

    #[test]
    fn zoom_anchor_keeps_top_item_at_top_row() {
        // 10,000 条、每行 5 条，滚到第 100 行（条目 500）
        let old_pitch = row_pitch(5);
        let new_pitch = row_pitch(4);
        let (top_item, new_y) = zoom_anchor(
            100.0 * f64::from(old_pitch),
            5,
            4,
            old_pitch,
            new_pitch,
            10_000,
        );
        assert_eq!(top_item, 500);
        // 新每行 4 条：条目 500 在新第 125 行，按新节距换算
        assert_eq!(new_y, 125.0 * f64::from(new_pitch));
        let new_pitch = row_pitch(7);
        let (top_item, new_y) = zoom_anchor(
            100.0 * f64::from(old_pitch),
            5,
            7,
            old_pitch,
            new_pitch,
            10_000,
        );
        assert_eq!(top_item, 500);
        assert_eq!(new_y, (500 / 7) as f64 * f64::from(new_pitch));
        // 非整行偏移：向下取整到包含顶部条目的行
        let (top_item, _) = zoom_anchor(
            100.4 * f64::from(old_pitch),
            5,
            10,
            old_pitch,
            row_pitch(10),
            10_000,
        );
        assert_eq!(top_item, 500);
    }
}

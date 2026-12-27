//! Pure layout math shared by the main window, splitters, grid and dialogs.

pub use frameshelf_core::rules::column_ratios::{
    DEFAULT_LEFT, DEFAULT_RIGHT, MAX_SIDE, MIN_MIDDLE, MIN_SIDE,
};

pub const DEFAULT_TOP: f64 = 0.6;
pub const MIN_TOP: f64 = 0.15;
pub const MAX_TOP: f64 = 0.85;

pub const WINDOW_PAD: f32 = 8.0;
pub const SPLITTER: f32 = 8.0;
pub const HEADER_H: f32 = 44.0;
pub const STATUS_H: f32 = 26.0;

/// Legacy XAML main-window minimum pane sizes: left 140, center 320, right 300.
pub const MIN_LEFT_PX: f32 = 140.0;
pub const MIN_CENTER_PX: f32 = 320.0;
pub const MIN_RIGHT_PX: f32 = 300.0;
/// Left column top/bottom minimum heights: 90 / 90.
pub const MIN_LEFT_TOP_PX: f32 = 90.0;
pub const MIN_LEFT_BOTTOM_PX: f32 = 90.0;
/// Right column top/bottom minimum heights: 110 / 120.
pub const MIN_RIGHT_TOP_PX: f32 = 110.0;
pub const MIN_RIGHT_BOTTOM_PX: f32 = 120.0;

pub const MIN_DIALOG_W: f32 = 280.0;
pub const MIN_DIALOG_H: f32 = 200.0;
pub const DEFAULT_DIALOG_W: f32 = 420.0;
pub const DEFAULT_DIALOG_H: f32 = 320.0;

pub const MIN_ITEMS_PER_ROW: usize = 1;
pub const MAX_ITEMS_PER_ROW: usize = 10;
pub const DEFAULT_ITEMS_PER_ROW: usize = 5;

pub const GRID_GAP: f32 = 12.0;
pub const CARD_TEXT_H: f32 = 52.0;
/// Card thumbnail width-to-height ratio. Thumbnail height follows the card
/// width at 16:9; the text area below it stays a fixed height.
pub const CARD_THUMB_RATIO: f32 = 9.0 / 16.0;

/// Height of a details row shown when the grid is zoomed to one item per row.
pub const DETAIL_ROW_H: f32 = 72.0;
/// Fixed thumbnail width inside a details row.
pub const DETAIL_THUMB_W: f32 = 96.0;
/// Fixed thumbnail height inside a details row (16:9 with [`DETAIL_THUMB_W`]).
pub const DETAIL_THUMB_H: f32 = DETAIL_THUMB_W * CARD_THUMB_RATIO;

pub fn normalize_columns(left: f64, right: f64) -> (f64, f64) {
    frameshelf_core::rules::column_ratios::normalize(left, right)
}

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
    pub pane_total: f32,
    pub left: f32,
    pub center: f32,
    pub right: f32,
    pub left_ratio: f64,
    pub right_ratio: f64,
}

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
    pub avail: f32,
}

pub fn vertical_layout(column_height: f32, ratio: f64, is_left: bool) -> VerticalLayout {
    let ratio = normalize_top(ratio);
    let column_height = if column_height.is_finite() {
        column_height.max(0.0)
    } else {
        0.0
    };
    let avail = (column_height - SPLITTER).max(0.0);
    let (min_top, min_bottom) = if is_left {
        (MIN_LEFT_TOP_PX, MIN_LEFT_BOTTOM_PX)
    } else {
        (MIN_RIGHT_TOP_PX, MIN_RIGHT_BOTTOM_PX)
    };
    let total = avail.max(min_top + min_bottom);
    let mut top = (total as f64 * ratio) as f32;
    let mut bottom = total - top;
    if top < min_top {
        top = min_top;
        bottom = total - top;
    }
    if bottom < min_bottom {
        bottom = min_bottom;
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
}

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
    match kind {
        SplitterKind::Left => normalize_columns((start_left + delta).max(MIN_SIDE), start_right),
        SplitterKind::Right => normalize_columns(start_left, (start_right - delta).max(MIN_SIDE)),
    }
}

pub fn drag_vertical(start_ratio: f64, dy: f32, avail: f32) -> f64 {
    let delta = if avail.is_finite() && avail > 0.0 {
        f64::from(dy) / f64::from(avail)
    } else {
        0.0
    };
    normalize_top(start_ratio + delta)
}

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

/// 计算让弹出窗口中心与主窗口中心重合时，弹出窗口左上角在逻辑桌面坐标中的位置。
///
/// `main_rect` 为 `(x, y, width, height)`，`popup_size` 为 `(width, height)`。
pub fn centered_popup_position(
    main_rect: (f32, f32, f32, f32),
    popup_size: (f32, f32),
) -> (f64, f64) {
    let (main_x, main_y, main_w, main_h) = main_rect;
    let (popup_w, popup_h) = popup_size;
    let center_x = f64::from(main_x) + f64::from(main_w) / 2.0;
    let center_y = f64::from(main_y) + f64::from(main_h) / 2.0;
    (
        center_x - f64::from(popup_w) / 2.0,
        center_y - f64::from(popup_h) / 2.0,
    )
}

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

pub fn clamp_items_per_row(cols: usize) -> usize {
    cols.clamp(MIN_ITEMS_PER_ROW, MAX_ITEMS_PER_ROW)
}

pub fn clamp_items_per_row_i32(cols: i32) -> i32 {
    cols.clamp(MIN_ITEMS_PER_ROW as i32, MAX_ITEMS_PER_ROW as i32)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardMetrics {
    pub card_width: f32,
    pub thumb_height: f32,
    pub card_height: f32,
    pub row_pitch: f32,
}

/// Card metrics derived from the available grid width and the column count
/// chosen with Ctrl+wheel: the cards and the gaps between them span the full
/// available width, and each thumbnail keeps the fixed 16:9 aspect ratio
/// (`width * 9 / 16`). Card text area is 52 px and row/column gaps are 12 px.
///
/// At one item per row the grid switches to a horizontal details view: each
/// row spans the full width with a fixed-height thumbnail on the left and the
/// file details alongside it, like Windows Explorer's details view.
pub fn card_metrics(available_width: f32, cols: usize) -> CardMetrics {
    let cols = clamp_items_per_row(cols) as f32;
    let available = if available_width.is_finite() {
        available_width.max(0.0)
    } else {
        0.0
    };
    if cols <= 1.0 {
        let card_width = available.max(1.0);
        let card_height = DETAIL_ROW_H;
        return CardMetrics {
            card_width,
            thumb_height: DETAIL_THUMB_H,
            card_height,
            row_pitch: card_height + GRID_GAP,
        };
    }
    // Only the gaps between columns are reserved so the last card reaches the
    // right edge of the grid.
    let gaps_width = GRID_GAP * (cols - 1.0);
    let card_width = ((available - gaps_width) / cols).max(1.0);
    let thumb_height = (card_width * CARD_THUMB_RATIO).round();
    let card_height = thumb_height + CARD_TEXT_H;
    let row_pitch = card_height + GRID_GAP;
    CardMetrics {
        card_width,
        thumb_height,
        card_height,
        row_pitch,
    }
}

/// Number of card columns that fit in the available width for the given card
/// width. Kept for callers that derive layout from explicit widths; the browse
/// grid itself locks its column count to the Ctrl+wheel setting.
pub fn grid_columns(available_width: f32, card_width: f32) -> usize {
    let cell_w = if card_width.is_finite() {
        card_width.max(1.0)
    } else {
        1.0
    };
    let inner = if available_width.is_finite() {
        available_width.max(0.0)
    } else {
        0.0
    };
    if inner <= cell_w {
        return 1;
    }
    // A tiny tolerance keeps widths derived from `card_metrics` from flooring
    // to one column less due to f32 rounding.
    ((((inner + GRID_GAP) / (cell_w + GRID_GAP)) + 1e-4).floor() as usize).max(1)
}

pub fn grid_rows(items: usize, cols: usize) -> usize {
    if cols == 0 { 0 } else { items.div_ceil(cols) }
}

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
    fn columns_preserve_ratios_and_min_widths() {
        let base = column_layout(1280.0, DEFAULT_LEFT, DEFAULT_RIGHT);
        assert!((base.left / base.pane_total - DEFAULT_LEFT as f32).abs() < 0.001);
        assert!((base.right / base.pane_total - DEFAULT_RIGHT as f32).abs() < 0.001);
        let narrow = column_layout(640.0, 0.85, 0.05);
        assert!(narrow.left >= MIN_LEFT_PX - 0.01);
        assert!(narrow.center >= MIN_CENTER_PX - 0.01);
        assert!(narrow.right >= MIN_RIGHT_PX - 0.01);
    }

    #[test]
    fn vertical_minimums_hold() {
        let left = vertical_layout(400.0, 0.9, true);
        assert!(left.top >= MIN_LEFT_TOP_PX && left.bottom >= MIN_LEFT_BOTTOM_PX);
        let right = vertical_layout(400.0, 0.1, false);
        assert!(right.top >= MIN_RIGHT_TOP_PX && right.bottom >= MIN_RIGHT_BOTTOM_PX);
    }

    #[test]
    fn drag_clamps_instead_of_falling_back_to_defaults() {
        let (l, r) = drag_columns(0.2, 0.3, SplitterKind::Left, 5000.0, 1000.0);
        assert!(l <= MAX_SIDE + 1e-9);
        assert!((l + r - 0.9).abs() < 1e-9);
        assert!((drag_vertical(0.6, 100.0, 1000.0) - 0.7).abs() < 1e-9);
    }

    #[test]
    fn centered_popup_aligns_centers_with_main_window() {
        let (x, y) = centered_popup_position((100.0, 50.0, 1000.0, 700.0), (600.0, 400.0));
        assert!((x - 300.0).abs() < 1e-4);
        assert!((y - 200.0).abs() < 1e-4);
        // Main center: (600, 400); popup center: (300 + 300, 200 + 200).
        assert!(((x + 300.0) - 600.0).abs() < 1e-4);
        assert!(((y + 200.0) - 400.0).abs() < 1e-4);
    }

    #[test]
    fn dialog_clamp_handles_invalid_and_oversized_values() {
        let min = (MIN_DIALOG_W, MIN_DIALOG_H);
        let fallback = (DEFAULT_DIALOG_W, DEFAULT_DIALOG_H);
        assert_eq!(
            clamp_dialog_size(Some((5000.0, 5000.0)), min, (1280.0, 800.0), fallback),
            (1280.0, 800.0)
        );
        assert_eq!(
            clamp_dialog_size(Some((f32::NAN, -1.0)), min, (1280.0, 800.0), fallback),
            fallback
        );
        assert_eq!(
            clamp_resized_size(-10.0, 10.0, min, (1280.0, 800.0), fallback),
            min
        );
    }

    #[test]
    fn card_metrics_fill_width_and_keep_thumbnail_aspect_ratio() {
        let cols = 5.0_f32;
        let m = card_metrics(1000.0, 5);
        let expected_w = (1000.0 - GRID_GAP * (cols - 1.0)) / cols;
        assert!((m.card_width - expected_w).abs() < 0.01);
        assert_eq!(m.thumb_height, (m.card_width * CARD_THUMB_RATIO).round());
        assert!((m.card_height - m.thumb_height - CARD_TEXT_H).abs() < 0.01);
        assert!((m.row_pitch - m.card_height - GRID_GAP).abs() < 0.01);
        // Total row width including only inter-column gaps exactly fills the pane.
        let total = cols * m.card_width + GRID_GAP * (cols - 1.0);
        assert!((total - 1000.0).abs() < 0.01);

        let wide = card_metrics(1600.0, 5);
        let narrow = card_metrics(320.0, 5);
        assert!(wide.card_width > narrow.card_width);
        assert!(wide.card_height > narrow.card_height);
        let zoomed = card_metrics(1000.0, 10);
        assert!(zoomed.card_width < m.card_width);
        // Degenerate widths remain finite.
        let empty = card_metrics(f32::NAN, 5);
        assert!(empty.card_width.is_finite() && empty.card_width >= 1.0);
    }

    #[test]
    fn detail_row_metrics_span_full_width_with_fixed_height() {
        let m = card_metrics(1000.0, 1);
        assert!((m.card_width - 1000.0).abs() < 0.01);
        assert_eq!(m.card_height, DETAIL_ROW_H);
        assert_eq!(m.thumb_height, DETAIL_THUMB_H);
        assert!((m.row_pitch - (DETAIL_ROW_H + GRID_GAP)).abs() < 0.01);
        let empty = card_metrics(f32::NAN, 1);
        assert!(empty.card_width.is_finite() && empty.card_width >= 1.0);
        assert_eq!(empty.card_height, DETAIL_ROW_H);
    }

    #[test]
    fn grid_columns_matches_metrics_for_locked_column_count() {
        for cols in MIN_ITEMS_PER_ROW..=MAX_ITEMS_PER_ROW {
            let width = 640.0;
            let metrics = card_metrics(width, cols);
            assert_eq!(grid_columns(width, metrics.card_width), cols);
        }
    }

    #[test]
    fn zoom_anchor_keeps_top_item_visible() {
        let (item, y) = zoom_anchor(500.0, 5, 4, 100.0, 120.0, 1000);
        assert_eq!(item, 25);
        assert!((y - 6.0 * 120.0).abs() < 1e-6);
    }
}

//! Main window composition: toolbar, three columns, splitters, status bar, modals.

pub mod browse;
pub mod duplicates;
pub mod left;
pub mod right;
pub mod status_bar;
pub mod toolbar;

use std::rc::Rc;

use rune::tok::{self, radius};
use rune::{Color, Cursor, Cx, Drag, El, Phase, Tx, col, el, row};

use crate::app_state::{AppState, LayoutProbe};
use crate::dialogs;
use crate::layout;

pub use duplicates::duplicates_window;

pub fn main_window(s: &AppState, cx: &mut Cx<AppState>) -> El {
    // 不显示键盘焦点环；焦点本身保留，快捷键与键盘操作不受影响。
    cx.focus_ring(0.0, 0.0, Color::TRANSPARENT);
    let dark = s.is_dark_theme();
    let t = tok::theme(dark);
    let accent = crate::theme::accent(dark);
    let (win_w, win_h) = cx.window_size();

    let columns = layout::column_layout(win_w, s.layout.left_ratio, s.layout.right_ratio);
    let column_height = (win_h - layout::HEADER_H - layout::STATUS_H).max(0.0);
    let left_split = layout::vertical_layout(column_height, s.layout.left_top_ratio, true);
    let right_split = layout::vertical_layout(column_height, s.layout.right_top_ratio, false);

    s.layout_probe.pane_total.set(columns.pane_total);
    s.layout_probe.column_height.set(column_height);
    s.layout_probe.left_avail.set(left_split.avail);
    s.layout_probe.right_avail.set(right_split.avail);
    s.layout_probe
        .center_width
        .set((columns.center - 16.0).max(0.0));
    s.layout_probe
        .grid_viewport_h
        .set((column_height - 90.0).max(0.0));
    s.layout_probe.window_size.set((win_w, win_h));

    let header = toolbar::build(s, t, accent, dark);

    let left_column = left::build_left_column(
        s,
        columns.left,
        column_height,
        left_split.top,
        left_split.bottom,
        t,
        accent,
        dark,
        horizontal_splitter("split-left-h", true, t, Rc::clone(&s.layout_probe)),
    );

    let center = browse::build_center(s, columns.center, t, accent, dark);

    let right_column = right::build_right_column(
        s,
        columns.right,
        right_split.top,
        right_split.bottom,
        t,
        accent,
        dark,
        horizontal_splitter("split-right-h", false, t, Rc::clone(&s.layout_probe)),
    );

    let middle = row()
        .key("main-columns")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .padding(layout::WINDOW_PAD)
        .children(vec![
            left_column,
            vertical_splitter(
                "split-left",
                layout::SplitterKind::Left,
                t,
                Rc::clone(&s.layout_probe),
            ),
            center,
            vertical_splitter(
                "split-right",
                layout::SplitterKind::Right,
                t,
                Rc::clone(&s.layout_probe),
            ),
            right_column,
        ]);

    let status = status_bar::build(s, t, accent, dark);

    let mut root = col()
        .key("main-window")
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(header)
        .child(middle)
        .child(status);

    if let Some(popup) = browse::build_sort_popup(s, win_w, win_h, t, accent, dark) {
        root = root.child(popup);
    }

    if let Some(popup) = browse::build_tag_filter_popup(s, win_w, win_h, t, accent, dark) {
        root = root.child(popup);
    }

    if let Some(overlay) = dialogs::build_overlay(s, t, accent, dark, win_w, win_h) {
        root = root.child(overlay);
    }
    root
}

fn vertical_splitter(
    key: &'static str,
    kind: layout::SplitterKind,
    t: tok::Theme,
    probe: Rc<LayoutProbe>,
) -> El {
    let label = match kind {
        layout::SplitterKind::Left => "调整左栏宽度",
        layout::SplitterKind::Right => "调整右栏宽度",
    };
    el().key(key)
        .role("separator")
        .label(label)
        .w(layout::SPLITTER)
        .h_full()
        .fill(t.bg)
        .hover(t.hover)
        .cursor(Cursor::ResizeEw)
        .on_drag(
            move |s: &mut AppState, d: &mut Drag, _tx: &mut Tx| match d.phase {
                Phase::Down => {
                    d.set_data_rect([
                        s.layout.left_ratio as f32,
                        s.layout.right_ratio as f32,
                        0.0,
                        0.0,
                    ]);
                }
                Phase::Move => {
                    let start = d.data_rect();
                    let total = probe.pane_total.get();
                    let (left, right) = layout::drag_columns(
                        f64::from(start[0]),
                        f64::from(start[1]),
                        kind,
                        d.dx,
                        total,
                    );
                    s.layout.left_ratio = left;
                    s.layout.right_ratio = right;
                    s.persist_layout();
                }
                Phase::Up => {
                    if d.cancelled() {
                        let start = d.data_rect();
                        s.layout.left_ratio = f64::from(start[0]);
                        s.layout.right_ratio = f64::from(start[1]);
                    }
                    s.persist_layout();
                }
            },
        )
}

fn horizontal_splitter(
    key: &'static str,
    is_left: bool,
    t: tok::Theme,
    probe: Rc<LayoutProbe>,
) -> El {
    el().key(key)
        .role("separator")
        .label(if is_left {
            "调整左栏上下比例"
        } else {
            "调整右栏上下比例"
        })
        .w_full()
        .h(layout::SPLITTER)
        .fill(t.bg)
        .hover(t.hover)
        .cursor(Cursor::ResizeNs)
        .on_drag(
            move |s: &mut AppState, d: &mut Drag, _tx: &mut Tx| match d.phase {
                Phase::Down => {
                    let start = if is_left {
                        s.layout.left_top_ratio
                    } else {
                        s.layout.right_top_ratio
                    };
                    d.set_data_rect([start as f32, 0.0, 0.0, 0.0]);
                }
                Phase::Move => {
                    let start = f64::from(d.data_rect()[0]);
                    let avail = if is_left {
                        probe.left_avail.get()
                    } else {
                        probe.right_avail.get()
                    };
                    let ratio = layout::drag_vertical(start, d.dy, avail);
                    if is_left {
                        s.layout.left_top_ratio = ratio;
                    } else {
                        s.layout.right_top_ratio = ratio;
                    }
                    s.persist_layout();
                }
                Phase::Up => {
                    if d.cancelled() {
                        let start = f64::from(d.data_rect()[0]);
                        if is_left {
                            s.layout.left_top_ratio = start;
                        } else {
                            s.layout.right_top_ratio = start;
                        }
                    }
                    s.persist_layout();
                }
            },
        )
}

#[allow(dead_code)]
fn _keep_radius(_: f32, _: Color) -> f32 {
    radius::SM
}

//! 主窗口视图：工具栏、文件夹树/标签管理、浏览网格、预览/详情与状态栏。

use rune::tok::{self, radius, type_};
use rune::{Cx, El, col, row, text};

use crate::app_state::AppState;

/// 主窗口视图：工具栏 + 三栏占位布局 + 状态栏。
///
/// Phase 0 仅验证 Rune 窗口与基础布局；三栏内容在后续阶段替换为真实组件。
pub fn main_window(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let dark = cx.system_dark();
    let t = tok::theme(dark);

    let header = row()
        .w_full()
        .h(48.0)
        .px(16.0)
        .gap(12.0)
        .items_center()
        .fill(t.card)
        .border(1.0, t.control_off)
        .child(
            text("FrameShelf · Rune 界面原型")
                .font(type_::TITLE)
                .color(t.text),
        );

    let left = pane(
        "pane-left",
        0,
        "文件夹与标签",
        "文件夹树、标签分组与筛选将在这里显示（占位）。",
        s.active_pane == 0,
        t,
        dark,
    )
    .w(240.0);

    let center = pane(
        "pane-center",
        1,
        "浏览区",
        "缩略图虚拟化网格将在这里显示（占位）。",
        s.active_pane == 1,
        t,
        dark,
    )
    .grow(1.0)
    .min_w(0.0);

    let right = pane(
        "pane-right",
        2,
        "预览与详情",
        "预览画面、元数据、评分与标签将在这里显示（占位）。",
        s.active_pane == 2,
        t,
        dark,
    )
    .w(280.0);

    let columns = row()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .padding(8.0)
        .child(left)
        .child(center)
        .child(right);

    let status = row()
        .w_full()
        .h(28.0)
        .px(16.0)
        .items_center()
        .fill(t.card)
        .border(1.0, t.control_off)
        .child(
            text("Phase 0 · Rune 窗口冒烟：三栏占位布局")
                .font(type_::LABEL)
                .color(t.text_secondary),
        );

    col()
        .key("main-window")
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(header)
        .child(columns)
        .child(status)
}

fn pane(
    key: &'static str,
    index: usize,
    heading: &'static str,
    body: &'static str,
    active: bool,
    t: tok::Theme,
    dark: bool,
) -> El {
    let accent = tok::accent(0, dark);
    col()
        .key(key)
        .role("region")
        .label(heading)
        .h_full()
        .min_h(0.0)
        .padding(16.0)
        .gap(8.0)
        .fill(if active { t.card } else { t.bg })
        .border(
            if active { 2.0 } else { 1.0 },
            if active { accent } else { t.control_off },
        )
        .radius(radius::SM)
        .on_press(move |s: &mut AppState| s.active_pane = index)
        .child(
            text(heading)
                .font(type_::LABEL)
                .color(if active { accent } else { t.text }),
        )
        .child(text(body).font(type_::BODY).color(t.text_secondary).wrap())
}

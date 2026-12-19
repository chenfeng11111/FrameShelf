//! Status bar with single progress slot and shortcut hint.

use rune::tok::{Theme, type_};
use rune::{Color, El, col, row, text};

use crate::app_state::AppState;
use crate::components;

pub fn build(s: &AppState, t: Theme, accent: Color, dark: bool) -> El {
    let status = s.status_text();
    let mut bar = row()
        .key("status-bar")
        .role("status")
        .label(status.clone())
        .w_full()
        .h(crate::layout::STATUS_H)
        .px(12.0)
        .gap(12.0)
        .items_center()
        .fill(t.card)
        .border(1.0, t.control_off)
        .child(
            text(status)
                .key("status-text")
                .font(type_::LABEL)
                .color(t.text_secondary)
                .truncate()
                .grow(1.0),
        );

    if let Some(progress) = s.progress.active_status() {
        bar = bar
            .child(components::progress_bar(
                "status-progress-bar",
                progress.percent(),
                progress.is_indeterminate,
                t,
                accent,
            ))
            .child(
                text(progress.text.clone())
                    .key("status-progress-text")
                    .font(type_::LABEL)
                    .color(accent)
                    .truncate(),
            )
            .child(
                text(if progress.is_indeterminate {
                    String::new()
                } else {
                    format!("{:.0}%", progress.percent())
                })
                .key("status-progress-percent")
                .font(type_::LABEL)
                .color(t.text_secondary),
            );
    }
    let _ = (accent, dark);
    let _ = col;
    bar.child(
        text("F2 重命名 · Delete 移出 · Ctrl+M 移动 · Enter 打开")
            .key("shortcut-hint")
            .font(type_::LABEL)
            .color(t.text_secondary),
    )
}

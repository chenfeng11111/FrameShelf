//! Status bar: single progress slot, status text, import status and shortcut hint.

use rune::tok::{Theme, type_};
use rune::{Color, El, col, el, row, text};

use crate::app_state::{AppState, DialogState};

pub fn build(s: &AppState, t: Theme, accent: Color, _dark: bool) -> El {
    let status = s.status_text();
    let mut left = row()
        .key("status-left")
        .grow(1.0)
        .min_w(0.0)
        .gap(10.0)
        .items_center();

    // Progress sits immediately before the status text, sharing the left region.
    if let Some(progress) = s.progress.active_status() {
        let width = 96.0_f32;
        let fill_width = if progress.is_indeterminate {
            width * 0.35
        } else {
            width * (progress.percent().clamp(0.0, 100.0) as f32 / 100.0)
        };
        left = left.child(
            row()
                .key("status-progress")
                .gap(7.0)
                .items_center()
                .help("后台进度：读取视频时长、移动或移出文件、删除文件夹、读取资源库，都显示在同一处；正在执行的操作优先于后台读取")
                .child(
                    el().key("status-progress-bar")
                        .role("progressbar")
                        .label("进度")
                        .range_value(progress.percent().clamp(0.0, 100.0), 0.0, 100.0)
                        .w(width)
                        .h(6.0)
                        .radius(3.0)
                        .fill(t.control_track)
                        .child(
                            el().w(fill_width.max(2.0))
                                .h(6.0)
                                .radius(3.0)
                                .fill(accent),
                        ),
                )
                .child(
                    text(progress.text.clone())
                        .key("status-progress-text")
                        .font(type_::LABEL)
                        .color(crate::theme::muted(_dark))
                        .truncate()
                        .help(progress.text.clone()),
                ),
        );
    }

    left = left.child(
        text(status.clone())
            .key("status-text")
            .font(type_::LABEL)
            .color(t.text_secondary)
            .truncate()
            .grow(1.0)
            .help(status.clone()),
    );

    let import_status = match s.dialog.as_ref() {
        Some(DialogState::Import(state)) if state.is_running => Some(state.progress_text.clone()),
        _ => None,
    };

    let mut right = row().gap(14.0).items_center();
    if let Some(import_status) = import_status {
        right = right.child(
            text(import_status.clone())
                .key("import-status-text")
                .font(type_::LABEL)
                .color(accent)
                .truncate()
                .help(import_status),
        );
    }
    right = right.child(
        text("Ctrl+滚轮缩放 · F2 重命名（多选批量） · Delete 移出 · Enter 打开 · 拖入文件导入 · 播放时 ←/→ 快退快进、↑/↓ 音量")
            .key("shortcut-hint")
            .font(type_::LABEL)
            .color(crate::theme::muted(_dark))
            .truncate(),
    );

    col()
        .key("status-bar")
        .role("status")
        .label(status)
        .w_full()
        .h(crate::layout::STATUS_H)
        .px(12.0)
        .fill(t.card)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.separator)
        .child(
            row()
                .w_full()
                .h_full()
                .items_center()
                .gap(12.0)
                .child(left)
                .child(right),
        )
}

use crate::app_state::{AppState, UpdateDialogState, UpdateInfoState};
use crate::components;
use crate::services::UpdatePhase;
use crate::theme;
use rune::tok::{Theme, radius, type_};
use rune::{Color, El, Tx, col, el, row, text};

use super::overlay::{footer, shell};

fn format_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn format_duration(seconds: u64) -> String {
    if seconds >= 60 {
        format!("{} 分 {:02} 秒", seconds / 60, seconds % 60)
    } else {
        format!("{seconds} 秒")
    }
}

fn update_info_block(info: &UpdateInfoState, t: Theme, dark: bool) -> El {
    let mut block = col().w_full().gap(6.0).child(
        text(format!(
            "发现新版本 v{}（当前版本 {}，安装包 {}）",
            info.version,
            frameshelf_core::version::current_version_text(),
            format_size(info.size)
        ))
        .key("update-version")
        .font(type_::BODY)
        .color(t.text)
        .wrap(),
    );
    if !info.pub_date.trim().is_empty() {
        block = block.child(
            text(format!("发布时间：{}", info.pub_date))
                .key("update-pub-date")
                .font(crate::theme::CAPTION)
                .color(crate::theme::muted(dark)),
        );
    }
    let notes = info.notes.trim();
    if !notes.is_empty() {
        block = block.child(components::with_scrollbar(
            col()
                .key("update-notes-scroll")
                .w_full()
                .max_h(180.0)
                .padding(8.0)
                .radius(radius::SM)
                .fill(t.bg)
                .border(1.0, t.card_border)
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
                .child(
                    text(notes.to_string())
                        .key("update-notes")
                        .font(crate::theme::CAPTION)
                        .color(t.text)
                        .wrap(),
                ),
            dark,
        ));
    }
    block
}

pub(super) fn build_update(
    s: &AppState,
    state: &UpdateDialogState,
    t: Theme,
    accent: Color,
    dark: bool,
) -> El {
    let current = frameshelf_core::version::current_version_text();
    let mut body = col().w_full().gap(10.0);
    let mut buttons = row().gap(8.0).items_center();

    match state {
        UpdateDialogState::Checking => {
            body = body.child(
                text("正在检查更新…")
                    .key("update-status")
                    .font(type_::BODY)
                    .color(t.text)
                    .wrap(),
            );
            buttons = buttons.child(
                components::button("update-busy", "检查中", "检查中…", true, false, t, accent)
                    .w(110.0),
            );
        }
        UpdateDialogState::UpToDate { latest } => {
            body = body.child(
                text(format!(
                    "当前版本 {current} 已是最新版本（最新版本 {latest}）。"
                ))
                .key("update-status")
                .font(type_::BODY)
                .color(t.text)
                .wrap(),
            );
            buttons = buttons.child(
                components::button("update-close", "关闭", "确定", true, true, t, accent)
                    .w(84.0)
                    .default_button()
                    .autofocus()
                    .on_press(|s: &mut AppState, _tx: &mut Tx| s.close_update_dialog()),
            );
        }
        UpdateDialogState::Available { info } => {
            body = body.child(update_info_block(info, t, dark));
            buttons = buttons
                .child(
                    components::button(
                        "update-skip",
                        "跳过此版本",
                        "跳过此版本",
                        false,
                        true,
                        t,
                        accent,
                    )
                    .on_press(|s: &mut AppState, _tx: &mut Tx| s.skip_update_version()),
                )
                .child(
                    components::button("update-later", "稍后", "稍后", false, true, t, accent)
                        .w(84.0)
                        .on_press(|s: &mut AppState, _tx: &mut Tx| s.close_update_dialog()),
                )
                .child(
                    components::button("update-now", "立即更新", "立即更新", true, true, t, accent)
                        .w(96.0)
                        .default_button()
                        .autofocus()
                        .on_press(|s: &mut AppState, _tx: &mut Tx| s.start_update_download()),
                );
        }
        UpdateDialogState::Downloading {
            info,
            downloaded,
            total,
        } => {
            let detail = &s.update.download_detail;
            let percent = if *total > 0 {
                ((*downloaded as f64 / *total as f64) * 100.0).clamp(0.0, 100.0)
            } else if detail.files_total > 0 {
                ((detail.files_done.min(detail.files_total) as f64 / detail.files_total as f64)
                    * 100.0)
                    .clamp(0.0, 100.0)
            } else if matches!(detail.phase, UpdatePhase::Verifying | UpdatePhase::Staging) {
                100.0
            } else {
                0.0
            };
            let status = match detail.phase {
                UpdatePhase::Preparing => {
                    if detail.incremental && detail.files_total > 0 {
                        format!(
                            "正在校验本地文件（{}/{}），准备增量更新 v{}…",
                            detail.files_done.min(detail.files_total),
                            detail.files_total,
                            info.version
                        )
                    } else {
                        format!("正在准备更新 v{}…", info.version)
                    }
                }
                UpdatePhase::Downloading => {
                    if detail.incremental {
                        if detail.changed_files > 0 {
                            format!(
                                "正在增量下载 v{}（{}/{} 个变化文件）",
                                info.version,
                                detail.files_done.min(detail.changed_files),
                                detail.changed_files
                            )
                        } else {
                            format!("正在增量下载 v{}", info.version)
                        }
                    } else {
                        format!(
                            "正在下载更新 v{}（完整包 {}）",
                            info.version,
                            format_size(info.size)
                        )
                    }
                }
                UpdatePhase::Verifying => format!("正在校验更新 v{}…", info.version),
                UpdatePhase::Staging => format!("正在校验并准备更新 v{}…", info.version),
            };

            let mut progress_text = if *total > 0 {
                format!(
                    "{} / {}（{:.0}%）",
                    format_size(*downloaded),
                    format_size(*total),
                    percent
                )
            } else if detail.files_total > 0 {
                format!(
                    "{} / {} 个文件（{:.0}%）",
                    detail.files_done.min(detail.files_total),
                    detail.files_total,
                    percent
                )
            } else {
                format!("{:.0}%", percent)
            };
            if detail.phase == UpdatePhase::Downloading && *total > 0 && detail.speed_bps > 0 {
                progress_text.push_str(&format!(" · {}/s", format_size(detail.speed_bps)));
                let remaining = total.saturating_sub(*downloaded);
                if remaining > 0 {
                    let eta = ((remaining as f64) / detail.speed_bps as f64).ceil() as u64;
                    progress_text.push_str(&format!(" · 剩余约 {}", format_duration(eta)));
                }
            }

            let mut detail_text = if detail.incremental {
                format!(
                    "增量更新：复用 {} 个未变化文件，仅下载 {} 个变化文件（完整包 {}）",
                    detail.reused_files,
                    detail.changed_files,
                    format_size(info.size)
                )
            } else {
                format!("完整更新包 {}", format_size(info.size))
            };
            if let Some(file) = &detail.current_file {
                detail_text.push_str(&format!(" · 当前：{file}"));
            }

            body = body
                .child(
                    text(status)
                        .key("update-status")
                        .font(type_::BODY)
                        .color(t.text)
                        .wrap(),
                )
                .child(
                    el().key("update-progress")
                        .role("progressbar")
                        .label("更新下载进度")
                        .range_value(percent, 0.0, 100.0)
                        .w_full()
                        .h(8.0)
                        .radius(4.0)
                        .fill(t.control_track)
                        .child(
                            el().w_full()
                                .h(8.0)
                                .radius(4.0)
                                .fill(accent)
                                .origin(0.0, 0.5)
                                .w_frac((percent / 100.0) as f32),
                        ),
                )
                .child(
                    text(progress_text)
                        .key("update-progress-text")
                        .font(crate::theme::CAPTION)
                        .color(crate::theme::muted(dark)),
                )
                .child(
                    text(detail_text)
                        .key("update-progress-detail")
                        .font(crate::theme::CAPTION)
                        .color(crate::theme::muted(dark))
                        .wrap(),
                );
            buttons = buttons.child(
                components::button(
                    "update-cancel",
                    "取消下载",
                    "取消下载",
                    false,
                    true,
                    t,
                    accent,
                )
                .on_press(|s: &mut AppState, _tx: &mut Tx| s.cancel_update_download()),
            );
        }
        UpdateDialogState::Ready { info } => {
            body = body
                .child(
                    text(format!(
                        "更新 v{} 已下载并校验完成。",
                        info.version
                    ))
                    .key("update-status")
                    .font(type_::BODY)
                    .color(t.text)
                    .wrap(),
                )
                .child(
                    text("点击“重启并安装”后，FrameShelf 将退出并由更新助手替换安装目录，然后自动重新启动。资源库与设置不会被修改。")
                        .key("update-ready-hint")
                        .font(crate::theme::CAPTION)
                        .color(crate::theme::muted(dark))
                        .wrap(),
                );
            buttons = buttons
                .child(
                    components::button("update-later", "稍后", "稍后", false, true, t, accent)
                        .w(84.0)
                        .on_press(|s: &mut AppState, _tx: &mut Tx| s.close_update_dialog()),
                )
                .child(
                    components::button(
                        "update-install",
                        "重启并安装",
                        "重启并安装",
                        true,
                        true,
                        t,
                        accent,
                    )
                    .w(110.0)
                    .default_button()
                    .autofocus()
                    .on_press(|s: &mut AppState, _tx: &mut Tx| s.install_update_now()),
                );
        }
        UpdateDialogState::Installing { info } => {
            body = body.child(
                text(format!("正在准备安装 v{} 并重启…", info.version))
                    .key("update-status")
                    .font(type_::BODY)
                    .color(t.text)
                    .wrap(),
            );
            buttons = buttons.child(
                components::button("update-busy", "安装中", "安装中…", true, false, t, accent)
                    .w(110.0),
            );
        }
        UpdateDialogState::Error { info, message } => {
            if let Some(info) = info {
                body = body.child(update_info_block(info, t, dark));
            }
            body = body.child(
                text(message.clone())
                    .key("update-error")
                    .font(type_::BODY)
                    .color(theme::danger(dark))
                    .wrap(),
            );
            buttons = buttons.child(
                components::button("update-close", "关闭", "关闭", false, true, t, accent)
                    .w(84.0)
                    .on_press(|s: &mut AppState, _tx: &mut Tx| s.close_update_dialog()),
            );
            if info.is_some() {
                buttons = buttons.child(
                    components::button(
                        "update-retry-download",
                        "重试下载",
                        "重试下载",
                        true,
                        true,
                        t,
                        accent,
                    )
                    .w(100.0)
                    .default_button()
                    .on_press(|s: &mut AppState, _tx: &mut Tx| s.start_update_download()),
                );
            } else {
                buttons = buttons.child(
                    components::button(
                        "update-retry-check",
                        "重试检查",
                        "重试检查",
                        true,
                        true,
                        t,
                        accent,
                    )
                    .w(100.0)
                    .default_button()
                    .on_press(|s: &mut AppState, _tx: &mut Tx| s.check_for_update(true)),
                );
            }
        }
    }

    shell(
        "dialog-update",
        "检查更新",
        480.0,
        None,
        "toolbar-about",
        t,
        body,
        footer(buttons),
    )
}

use crate::app_state::{AppState, ImportDialogState};
use crate::components;
use crate::theme;
use frameshelf_core::models::{AppSettings, ImportMode};
use rune::tok::{Theme, radius, type_};
use rune::{Color, Cursor, El, FileDialogOptions, Tx, col, el, row, text};

use super::new_library::media_extensions;
use super::overlay::{dialog_grip, dialog_size_for, footer, shell};

pub(super) fn build_import(
    s: &AppState,
    state: &ImportDialogState,
    t: Theme,
    accent: Color,
    dark: bool,
    win_w: f32,
    win_h: f32,
) -> El {
    let key = AppSettings::DIALOG_SIZE_IMPORT_MEDIA;
    let (dw, dh) = dialog_size_for(s, key, (620.0, 540.0), (720.0, 620.0), win_w, win_h);

    let mut sources = col().key("import-sources").w_full().gap(2.0);
    if state.sources.is_empty() {
        sources = sources.child(
            text("尚未添加来源")
                .font(type_::LABEL)
                .color(t.text_secondary),
        );
    }
    for (index, source) in state.sources.iter().enumerate() {
        let selected = state.selected_source == Some(index);
        sources = sources.child(
            row()
                .key(format!("import-source-{index}"))
                .w_full()
                .h(24.0)
                .px(4.0)
                .gap(6.0)
                .items_center()
                .radius(radius::SM)
                .fill(if selected {
                    accent.alpha(0.12)
                } else {
                    Color::TRANSPARENT
                })
                .hover(t.hover)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut AppState, _tx: &mut Tx| s.select_import_source(index))
                .child(
                    text(source.clone())
                        .font(crate::theme::CAPTION)
                        .color(t.text)
                        .truncate()
                        .grow(1.0)
                        .help(source.clone()),
                ),
        );
    }

    let left_panel = col()
        .key("import-sources-panel")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .padding(12.0)
        .gap(8.0)
        .radius(radius::MD)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .child(components::section_heading("导入来源", t))
        .child(components::with_scrollbar(
            col()
                .key("import-source-list-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
                .child(sources),
            dark,
        ))
        .child(
            row()
                .w_full()
                .gap(6.0)
                .items_center()
                .child(
                    components::button(
                        "import-add-files",
                        "添加文件",
                        "添加文件…",
                        false,
                        !state.is_running,
                        t,
                        accent,
                    )
                    .h(24.0)
                    .px(8.0)
                    .on_press(|_s: &mut AppState, tx: &mut Tx| {
                        let exts = media_extensions();
                        tx.open_files(
                            FileDialogOptions {
                                title: "选择媒体文件".to_string(),
                                ..Default::default()
                            }
                            .filter("媒体文件", &exts),
                            |s: &mut AppState, result, _tx| {
                                if let Ok(Some(files)) = result {
                                    let paths: Vec<String> = files
                                        .into_iter()
                                        .map(|p| p.to_string_lossy().into_owned())
                                        .collect();
                                    s.add_import_sources(paths);
                                }
                            },
                        );
                    }),
                )
                .child(
                    components::button(
                        "import-add-folders",
                        "添加文件夹",
                        "添加文件夹…",
                        false,
                        !state.is_running,
                        t,
                        accent,
                    )
                    .h(24.0)
                    .px(8.0)
                    .on_press(|_s: &mut AppState, tx: &mut Tx| {
                        tx.open_folders(
                            FileDialogOptions {
                                title: "选择要导入的文件夹".to_string(),
                                ..Default::default()
                            },
                            |s: &mut AppState, result, _tx| {
                                if let Ok(Some(folders)) = result {
                                    let paths: Vec<String> = folders
                                        .into_iter()
                                        .map(|p| p.to_string_lossy().into_owned())
                                        .collect();
                                    s.add_import_sources(paths);
                                }
                            },
                        );
                    }),
                )
                .child(
                    components::button(
                        "import-remove-source",
                        "移除来源",
                        "移除",
                        false,
                        !state.is_running && state.selected_source.is_some(),
                        t,
                        accent,
                    )
                    .h(24.0)
                    .px(8.0)
                    .on_press(|s: &mut AppState, _tx: &mut Tx| s.remove_selected_import_source()),
                )
                .child(
                    components::button(
                        "import-clear-sources",
                        "清空来源",
                        "清空",
                        false,
                        !state.is_running && !state.sources.is_empty(),
                        t,
                        accent,
                    )
                    .h(24.0)
                    .px(8.0)
                    .on_press(|s: &mut AppState, _tx: &mut Tx| s.clear_import_sources()),
                ),
        );

    let mode_banner_color = if state.mode == ImportMode::Move {
        theme::danger(dark)
    } else {
        accent
    };
    let right_panel = col()
        .key("import-mode-panel")
        .w(300.0)
        .h_full()
        .padding(12.0)
        .gap(8.0)
        .radius(radius::MD)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .child(components::section_heading("导入方式", t))
        .child(
            col()
                .w_full()
                .gap(2.0)
                .child(mode_radio(
                    "import-mode-copy",
                    "复制到资源库",
                    "复制到资源库",
                    state.mode == ImportMode::Copy,
                    state.is_running,
                    t,
                    accent,
                    |s: &mut AppState, _tx: &mut Tx| s.set_import_mode(ImportMode::Copy),
                ))
                .child(mode_radio(
                    "import-mode-move",
                    "剪切到资源库（移动原文件）",
                    "剪切到资源库（移动原文件）",
                    state.mode == ImportMode::Move,
                    state.is_running,
                    t,
                    accent,
                    |s: &mut AppState, _tx: &mut Tx| s.set_import_mode(ImportMode::Move),
                ))
                .child(mode_radio(
                    "import-mode-reference",
                    "仅登记外部引用（不移动文件）",
                    "仅登记外部引用（不移动文件）",
                    state.mode == ImportMode::Reference,
                    state.is_running,
                    t,
                    accent,
                    |s: &mut AppState, _tx: &mut Tx| s.set_import_mode(ImportMode::Reference),
                )),
        )
        .child(
            col()
                .w_full()
                .padding(8.0)
                .radius(radius::SM)
                .fill(mode_banner_color.alpha(0.12))
                .border(1.0, mode_banner_color.alpha(0.55))
                .child(
                    text(state.mode_banner())
                        .key("import-mode-hint")
                        .font(crate::theme::CAPTION)
                        .color(t.text)
                        .wrap(),
                ),
        )
        .child(
            text(state.target_summary())
                .key("import-target-folder")
                .font(crate::theme::CAPTION)
                .color(crate::theme::muted(dark))
                .wrap(),
        )
        .child(components::divider(t))
        .child(components::section_heading("候选文件", t))
        .child(
            text(state.candidate_text.clone())
                .key("import-candidate-text")
                .font(type_::BODY)
                .color(t.text_secondary)
                .wrap(),
        )
        .children(if state.is_enumerating {
            Some(
                text("扫描来源中…")
                    .key("import-enumerating")
                    .font(crate::theme::CAPTION)
                    .color(crate::theme::muted(dark)),
            )
        } else {
            None
        });

    let top = row()
        .key("import-panels")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(12.0)
        .child(left_panel)
        .child(right_panel);

    let progress_fill = if state.is_running || state.was_started {
        state.progress_percent() as f32 / 100.0
    } else {
        0.0
    };
    let progress_panel = col()
        .key("import-progress-panel")
        .w_full()
        .padding(12.0)
        .gap(6.0)
        .radius(radius::MD)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .child(
            row()
                .w_full()
                .items_center()
                .gap(8.0)
                .child(
                    text(state.progress_text.clone())
                        .key("import-progress-text")
                        .font(crate::theme::CAPTION_STRONG)
                        .color(t.text_secondary)
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    text(state.current_file_text.clone())
                        .key("import-current-file")
                        .font(crate::theme::CAPTION)
                        .color(crate::theme::muted(dark))
                        .truncate()
                        .help(state.current_file_text.clone()),
                ),
        )
        .child(
            el().key("import-progress")
                .role("progressbar")
                .label("导入进度")
                .range_value(state.progress_percent(), 0.0, 100.0)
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
                        .w_frac(progress_fill.max(0.0)),
                ),
        );
    let mut progress_panel = progress_panel;
    if !state.summary_text.is_empty() {
        progress_panel = progress_panel.child(
            text(state.summary_text.clone())
                .key("import-summary")
                .font(type_::BODY)
                .color(if state.has_errors {
                    theme::danger(dark)
                } else {
                    t.text_secondary
                })
                .wrap(),
        );
    }
    if state.has_errors && !state.errors.is_empty() {
        progress_panel = progress_panel.child(components::with_scrollbar(
            col()
                .key("import-errors-scroll")
                .w_full()
                .max_h(86.0)
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
                .child(
                    text(state.errors.join("\n"))
                        .key("import-errors")
                        .font(crate::theme::CAPTION)
                        .color(theme::danger(dark))
                        .wrap(),
                ),
            dark,
        ));
    }

    let body = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(12.0)
        .child(top)
        .child(progress_panel);

    let start_caption = match state.mode {
        ImportMode::Copy => "开始复制",
        ImportMode::Move => "开始剪切",
        ImportMode::Reference => "开始登记引用",
    };
    let start_enabled = !state.is_running
        && !state.is_enumerating
        && state.candidate_count > 0
        && !state.sources.is_empty();
    let mut buttons = row().gap(8.0).items_center();
    if state.is_running {
        buttons = buttons.child(
            components::button(
                "import-cancel",
                "取消导入",
                "取消导入",
                false,
                true,
                t,
                accent,
            )
            .w(90.0)
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.cancel_import()),
        );
    }
    buttons = buttons
        .child(
            components::button(
                "import-start",
                start_caption,
                start_caption,
                true,
                start_enabled,
                t,
                accent,
            )
            .w(110.0)
            .default_button()
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.confirm_import()),
        )
        .child(
            components::button(
                "import-close",
                "关闭导入窗口",
                "关闭",
                false,
                !state.is_running,
                t,
                accent,
            )
            .w(90.0)
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.close_import_dialog()),
        );

    let mut dialog = shell(
        "dialog-import",
        "导入媒体",
        dw,
        Some(dh),
        "toolbar-import",
        t,
        body,
        footer(buttons),
    );
    dialog = dialog.child(dialog_grip(
        AppSettings::DIALOG_SIZE_IMPORT_MEDIA,
        t,
        accent,
    ));
    dialog
}

#[allow(clippy::too_many_arguments)]
fn mode_radio(
    key: &'static str,
    label: &'static str,
    caption: &'static str,
    checked: bool,
    disabled: bool,
    t: Theme,
    accent: Color,
    handler: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    el().key(key)
        .role("radio")
        .label(label)
        .checked(checked)
        .focusable(!disabled)
        .press_on_return()
        .cursor(if disabled {
            Cursor::Default
        } else {
            Cursor::Pointer
        })
        .h(24.0)
        .px(2.0)
        .gap(6.0)
        .items_center()
        .radius(radius::SM)
        .fill(Color::TRANSPARENT)
        .hover(if disabled {
            Color::TRANSPARENT
        } else {
            t.hover
        })
        .press(if disabled {
            Color::TRANSPARENT
        } else {
            t.press
        })
        .disabled(disabled)
        .on_press(move |s: &mut AppState, tx: &mut Tx| handler(s, tx))
        .child(
            el().size(14.0, 14.0)
                .radius(7.0)
                .border(1.0, if checked { accent } else { t.separator })
                .fill(t.card)
                .center()
                .child(if checked {
                    el().size(7.0, 7.0).radius(3.5).fill(accent)
                } else {
                    el().size(0.0, 0.0)
                }),
        )
        .child(text(caption).font(type_::LABEL).color(if disabled {
            t.text_secondary
        } else {
            t.text
        }))
}

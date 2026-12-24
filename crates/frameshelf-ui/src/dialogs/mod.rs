//! Modal dialogs: shell, routing and individual dialog views.

use frameshelf_core::models::{AppSettings, ImportMode};
use frameshelf_core::rules::folder_tree::{self, FolderNode};
use frameshelf_core::rules::tag_group::{self, TagGroupSection};
use rune::tok::{Theme, radius, type_};
use rune::{
    Align, Color, Cursor, Drag, El, FileDialogOptions, KeyEvent, Phase, PopupMenu, TextEdit, Tx,
    col, el, row, text, text_input,
};

use crate::app_state::{
    AppState, DialogState, FolderKey, ImportDialogState, MessageKind, UpdateDialogState,
    UpdateInfoState,
};
use crate::components;
use crate::layout;
use crate::services::UpdatePhase;
use crate::theme;
use crate::views::left::{encode_key_part, folder_node_key};

fn modal_backdrop(dialog: El) -> El {
    el().key("modal-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .fill(theme::backdrop())
        .child(dialog)
}

/// Build the modal layer for the main window, if any dialog/message is open.
pub fn build_overlay(
    s: &AppState,
    t: Theme,
    accent: Color,
    dark: bool,
    win_w: f32,
    win_h: f32,
) -> Option<El> {
    let mut layer: Option<El> = None;
    if let Some(dialog) = &s.dialog {
        let dialog_el = build_dialog(s, dialog, t, accent, dark, win_w, win_h);
        layer = Some(modal_backdrop(dialog_el));
    }
    if let Some(message) = &s.message {
        let focus_return = if s.dialog.is_some() {
            s.dialog.as_ref().map(|d| d.key()).unwrap_or("pane-center")
        } else {
            "pane-center"
        };
        let ok_caption = match message.kind {
            MessageKind::Confirm => message.confirm_label.clone(),
            MessageKind::Error | MessageKind::Info => "确定".to_string(),
        };
        let mut buttons = row().gap(8.0).items_center();
        if message.extra_action.is_some() {
            buttons = buttons.child(
                components::button(
                    "dialog-message-extra",
                    "检查更新",
                    "检查更新",
                    false,
                    true,
                    t,
                    accent,
                )
                .on_press(|s: &mut AppState, _tx: &mut Tx| s.message_extra_action()),
            );
        }
        if message.kind == MessageKind::Confirm {
            buttons = buttons.child(
                components::button(
                    "dialog-message-cancel",
                    "取消",
                    "取消",
                    false,
                    true,
                    t,
                    accent,
                )
                .on_press(|s: &mut AppState, _tx: &mut Tx| s.cancel_message()),
            );
        }
        buttons = buttons.child(
            components::button(
                "dialog-message-ok",
                "确定",
                ok_caption,
                true,
                true,
                t,
                accent,
            )
            .default_button()
            .autofocus()
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.confirm_message()),
        );
        let dialog = col()
            .key("dialog-message")
            .role("dialog")
            .label(message.title.clone())
            .w(440.0)
            .padding(16.0)
            .gap(12.0)
            .radius(radius::LG)
            .fill(t.card)
            .border(1.0, t.card_border)
            .shadow(12.0, 28.0, t.shadow)
            .modal_tx(true, |s: &mut AppState, _tx: &mut Tx| s.cancel_message())
            .on_escape(|s: &mut AppState, _tx: &mut Tx| s.cancel_message())
            .focus_return(focus_return)
            .child(
                text(message.title.clone())
                    .key("dialog-message-title")
                    .role("heading")
                    .level(2)
                    .font(theme::DIALOG_TITLE)
                    .color(if message.kind == MessageKind::Error {
                        theme::danger(dark)
                    } else {
                        t.text
                    }),
            )
            .child(
                text(message.message.clone())
                    .key("dialog-message-body")
                    .font(type_::BODY)
                    .color(t.text)
                    .wrap(),
            )
            .child(row().w_full().justify_end().child(buttons));
        let message_layer = modal_backdrop(dialog);
        // Render message above any existing dialog.
        layer = Some(match layer {
            Some(existing) => col()
                .key("modal-stack")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .child(existing)
                .child(
                    el().key("modal-message-layer")
                        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                        .center()
                        .fill(theme::backdrop())
                        .child(message_layer_child(s, t, accent, dark, win_w, win_h)),
                ),
            None => message_layer,
        });
    }
    layer
}

fn message_layer_child(
    s: &AppState,
    t: Theme,
    accent: Color,
    dark: bool,
    _win_w: f32,
    _win_h: f32,
) -> El {
    // Rebuild the message dialog without an extra backdrop for stacking.
    let message = s.message.as_ref().expect("message present");
    let focus_return = if s.dialog.is_some() {
        s.dialog.as_ref().map(|d| d.key()).unwrap_or("pane-center")
    } else {
        "pane-center"
    };
    let ok_caption = match message.kind {
        MessageKind::Confirm => message.confirm_label.clone(),
        MessageKind::Error | MessageKind::Info => "确定".to_string(),
    };
    let mut buttons = row().gap(8.0).items_center();
    if message.extra_action.is_some() {
        buttons = buttons.child(
            components::button(
                "dialog-message-extra",
                "检查更新",
                "检查更新",
                false,
                true,
                t,
                accent,
            )
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.message_extra_action()),
        );
    }
    if message.kind == MessageKind::Confirm {
        buttons = buttons.child(
            components::button(
                "dialog-message-cancel",
                "取消",
                "取消",
                false,
                true,
                t,
                accent,
            )
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.cancel_message()),
        );
    }
    buttons = buttons.child(
        components::button(
            "dialog-message-ok",
            "确定",
            ok_caption,
            true,
            true,
            t,
            accent,
        )
        .default_button()
        .autofocus()
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.confirm_message()),
    );
    col()
        .key("dialog-message")
        .role("dialog")
        .label(message.title.clone())
        .w(440.0)
        .padding(16.0)
        .gap(12.0)
        .radius(radius::LG)
        .fill(t.card)
        .border(1.0, t.card_border)
        .shadow(12.0, 28.0, t.shadow)
        .modal_tx(true, |s: &mut AppState, _tx: &mut Tx| s.cancel_message())
        .on_escape(|s: &mut AppState, _tx: &mut Tx| s.cancel_message())
        .focus_return(focus_return)
        .child(
            text(message.title.clone())
                .key("dialog-message-title")
                .role("heading")
                .level(2)
                .font(theme::DIALOG_TITLE)
                .color(if message.kind == MessageKind::Error {
                    theme::danger(dark)
                } else {
                    t.text
                }),
        )
        .child(
            text(message.message.clone())
                .key("dialog-message-body")
                .font(type_::BODY)
                .color(t.text)
                .wrap(),
        )
        .child(row().w_full().justify_end().child(buttons))
}

fn dialog_size_for(
    s: &AppState,
    key: &str,
    min: (f32, f32),
    default: (f32, f32),
    win_w: f32,
    win_h: f32,
) -> (f32, f32) {
    let max = (win_w.min(s.work_area.0), win_h.min(s.work_area.1));
    layout::clamp_dialog_size(
        s.settings
            .dialog_size(key)
            .map(|size| (size.width as f32, size.height as f32)),
        min,
        max,
        default,
    )
}

fn build_dialog(
    s: &AppState,
    dialog: &DialogState,
    t: Theme,
    accent: Color,
    dark: bool,
    win_w: f32,
    win_h: f32,
) -> El {
    match dialog {
        DialogState::NewLibrary(state) => build_new_library(s, state, t, accent, dark),
        DialogState::Import(state) => build_import(s, state, t, accent, dark, win_w, win_h),
        DialogState::MoveTo(state) => build_move_to(s, state, t, accent, dark, win_w, win_h),
        DialogState::TagPicker(state) => build_tag_picker(s, state, t, accent, dark, win_w, win_h),
        DialogState::TextPrompt(state) => build_text_prompt(state, t, accent, dark),
        DialogState::RatingNote(state) => build_rating_note(state, t, accent, dark),
        DialogState::Update(state) => build_update(s, state, t, accent, dark),
    }
}

#[allow(clippy::too_many_arguments)]
fn shell(
    key: &'static str,
    title: &str,
    width: f32,
    height: Option<f32>,
    focus_return: &'static str,
    t: Theme,
    body: El,
    footer: El,
) -> El {
    let mut dialog = col()
        .key(key)
        .role("dialog")
        .label(title.to_string())
        .w(width)
        .padding(16.0)
        .gap(12.0)
        .radius(radius::LG)
        .fill(t.card)
        .border(1.0, t.card_border)
        .shadow(12.0, 28.0, t.shadow)
        .modal_tx(true, AppState::close_dialog);
    if let Some(height) = height {
        dialog = dialog.h(height);
    }
    dialog
        .on_escape(AppState::close_dialog)
        .focus_return(focus_return)
        .child(
            row().w_full().items_center().gap(8.0).child(
                text(title.to_string())
                    .key(format!("{key}-title"))
                    .role("heading")
                    .level(2)
                    .font(crate::theme::DIALOG_TITLE)
                    .color(t.text)
                    .grow(1.0),
            ),
        )
        .child(body)
        .child(footer)
}

fn footer(row_buttons: El, t: Theme) -> El {
    let _ = t;
    row()
        .w_full()
        .justify_end()
        .items_center()
        .gap(8.0)
        .child(row_buttons)
}

fn dialog_grip(key: &'static str, t: Theme, _accent: Color) -> El {
    el().key("dialog-grip")
        .label("拖动调整弹窗尺寸")
        .cursor(Cursor::ResizeNwse)
        .pin(None, None, Some(0.0), Some(0.0))
        .size(18.0, 18.0)
        .fill(t.control_track)
        .border(1.0, t.card_border)
        .radius(4.0)
        .on_drag(
            move |s: &mut AppState, d: &mut Drag, _tx: &mut Tx| match d.phase {
                Phase::Down => {
                    let current = s
                        .settings
                        .dialog_size(key)
                        .map(|size| (size.width as f32, size.height as f32))
                        .unwrap_or((key_default_width(key), key_default_height(key)));
                    d.set_data_rect([current.0, current.1, 0.0, 0.0]);
                }
                Phase::Move => {
                    let start = d.data_rect();
                    let min = key_min(key);
                    let max = (s.work_area.0, s.work_area.1);
                    let fallback = (start[0], start[1]);
                    let (w, h) = layout::clamp_resized_size(
                        start[0] + d.dx,
                        start[1] + d.dy,
                        min,
                        max,
                        fallback,
                    );
                    s.settings.set_dialog_size(
                        key,
                        frameshelf_core::models::WindowSize {
                            width: f64::from(w),
                            height: f64::from(h),
                        },
                    );
                    s.persist_settings();
                }
                Phase::Up => {
                    let _ = t;
                }
            },
        )
}

fn key_min(key: &str) -> (f32, f32) {
    match key {
        AppSettings::DIALOG_SIZE_IMPORT_MEDIA => (620.0, 540.0),
        AppSettings::DIALOG_SIZE_MOVE_TO => (380.0, 360.0),
        AppSettings::DIALOG_SIZE_TAG_PICKER => (380.0, 400.0),
        AppSettings::DIALOG_SIZE_DUPLICATE_VIDEOS => (1000.0, 640.0),
        _ => (layout::MIN_DIALOG_W, layout::MIN_DIALOG_H),
    }
}

fn key_default_width(key: &str) -> f32 {
    match key {
        AppSettings::DIALOG_SIZE_IMPORT_MEDIA => 720.0,
        AppSettings::DIALOG_SIZE_MOVE_TO => 460.0,
        AppSettings::DIALOG_SIZE_TAG_PICKER => 460.0,
        AppSettings::DIALOG_SIZE_DUPLICATE_VIDEOS => 1360.0,
        _ => layout::DEFAULT_DIALOG_W,
    }
}

fn key_default_height(key: &str) -> f32 {
    match key {
        AppSettings::DIALOG_SIZE_IMPORT_MEDIA => 620.0,
        AppSettings::DIALOG_SIZE_MOVE_TO => 480.0,
        AppSettings::DIALOG_SIZE_TAG_PICKER => 520.0,
        AppSettings::DIALOG_SIZE_DUPLICATE_VIDEOS => 900.0,
        _ => layout::DEFAULT_DIALOG_H,
    }
}

fn build_new_library(
    s: &AppState,
    state: &crate::app_state::NewLibraryDialogState,
    t: Theme,
    accent: Color,
    dark: bool,
) -> El {
    let _ = (s, dark);
    let body = col()
        .w_full()
        .gap(5.0)
        .child(
            text("资源库文件夹")
                .font(type_::LABEL)
                .color(t.text_secondary)
                .mb(2.0),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(
                    text_input(&state.folder_edit, type_::BODY)
                        .key("new-library-folder")
                        .role("textbox")
                        .label("资源库文件夹")
                        .placeholder("选择或输入资源库文件夹", t.text_secondary)
                        .single_line()
                        .align_y(Align::Center)
                        .h(28.0)
                        .px(8.0)
                        .grow(1.0)
                        .radius(radius::SM)
                        .fill(t.bg)
                        .border(1.0, t.card_border)
                        .focus_border(theme::focus(dark))
                        .color(t.text)
                        .on_edit(|s: &mut AppState| match s.dialog.as_mut() {
                            Some(DialogState::NewLibrary(state)) => &mut state.folder_edit,
                            // 对话框可能已被后台任务替换：此时按键不应让应用崩溃。
                            _ => &mut s.scratch_edit,
                        })
                        .on_submit(|s: &mut AppState, _tx: &mut Tx| s.confirm_new_library()),
                )
                .child(
                    components::button(
                        "new-library-browse",
                        "选择资源库文件夹",
                        "浏览…",
                        false,
                        true,
                        t,
                        accent,
                    )
                    .on_press(|_s: &mut AppState, tx: &mut Tx| {
                        tx.open_folder(
                            FileDialogOptions {
                                title: "选择资源库文件夹".to_string(),
                                ..Default::default()
                            },
                            |s: &mut AppState, result, _tx| {
                                if let Ok(Some(path)) = result {
                                    s.set_new_library_folder(path.to_string_lossy().into_owned());
                                }
                            },
                        );
                    }),
                ),
        )
        .child(
            text("资源库名称")
                .font(type_::LABEL)
                .color(t.text_secondary)
                .mt(9.0)
                .mb(2.0),
        )
        .child(
            text_input(&state.name_edit, type_::BODY)
                .key("new-library-name")
                .label("资源库名称")
                .placeholder("留空则使用文件夹名", t.text_secondary)
                .single_line()
                .align_y(Align::Center)
                .h(28.0)
                .px(8.0)
                .w_full()
                .radius(radius::SM)
                .fill(t.bg)
                .border(1.0, t.card_border)
                .focus_border(theme::focus(dark))
                .color(t.text)
                .on_edit(|s: &mut AppState| match s.dialog.as_mut() {
                    Some(DialogState::NewLibrary(state)) => &mut state.name_edit,
                    // 对话框可能已被后台任务替换：此时按键不应让应用崩溃。
                    _ => &mut s.scratch_edit,
                })
                .on_submit(|s: &mut AppState, _tx: &mut Tx| s.confirm_new_library()),
        );
    let body = if let Some(error) = &state.error_text {
        body.child(
            text(error.clone())
                .key("new-library-error")
                .font(crate::theme::CAPTION)
                .color(theme::danger(dark))
                .wrap()
                .mt(4.0),
        )
    } else {
        body
    };
    let buttons = row()
        .gap(8.0)
        .items_center()
        .child(
            components::button("dialog-cancel", "取消", "取消", false, true, t, accent)
                .w(84.0)
                .on_press(|s: &mut AppState, tx: &mut Tx| s.close_dialog(tx)),
        )
        .child(
            components::button("dialog-ok", "创建", "创建", true, true, t, accent)
                .w(84.0)
                .default_button()
                .autofocus()
                .on_press(|s: &mut AppState, _tx: &mut Tx| s.confirm_new_library()),
        );
    shell(
        "dialog-new-library",
        "新建资源库",
        520.0,
        None,
        "toolbar-new-library",
        t,
        body,
        footer(buttons, t),
    )
}

fn media_extensions() -> Vec<&'static str> {
    frameshelf_core::rules::media_formats::IMAGE_EXTENSIONS
        .iter()
        .chain(frameshelf_core::rules::media_formats::VIDEO_EXTENSIONS.iter())
        .map(|ext| ext.trim_start_matches('.'))
        .collect()
}

fn build_import(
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
        footer(buttons, t),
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

fn build_move_to(
    s: &AppState,
    state: &crate::app_state::MoveToDialogState,
    t: Theme,
    accent: Color,
    dark: bool,
    win_w: f32,
    win_h: f32,
) -> El {
    let _ = s;
    let key = AppSettings::DIALOG_SIZE_MOVE_TO;
    let (dw, dh) = dialog_size_for(s, key, (380.0, 360.0), (460.0, 480.0), win_w, win_h);
    let mut list = col().key("move-to-tree").w_full().gap(1.0);
    if let Some(root) = state.roots.first() {
        list = list.child(build_move_node(root, 0, state, t, accent));
    }
    let mut body = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .child(
            text("选择资源库中的目标文件夹，库内文件会被移动到该文件夹。")
                .key("move-to-hint")
                .font(crate::theme::CAPTION)
                .color(crate::theme::muted(dark))
                .wrap(),
        )
        .child(components::with_scrollbar(
            col()
                .key("move-to-tree-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .padding(6.0)
                .radius(radius::MD)
                .fill(t.bg)
                .border(1.0, t.card_border)
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
                .child(list),
            dark,
        ));
    if let Some(error) = &state.error_text {
        body = body.child(
            text(error.clone())
                .key("move-to-error")
                .font(crate::theme::CAPTION)
                .color(theme::danger(dark))
                .wrap(),
        );
    }
    let buttons = row()
        .gap(8.0)
        .items_center()
        .child(
            components::button("dialog-cancel", "取消", "取消", false, true, t, accent)
                .w(84.0)
                .on_press(|s: &mut AppState, tx: &mut Tx| s.close_dialog(tx)),
        )
        .child(
            components::button("dialog-ok", "移动", "移动", true, true, t, accent)
                .w(84.0)
                .default_button()
                .autofocus()
                .on_press(|s: &mut AppState, _tx: &mut Tx| s.confirm_move_to()),
        );
    let mut dialog = shell(
        "dialog-move-to",
        "移动到",
        dw,
        Some(dh),
        "toolbar-move",
        t,
        body,
        footer(buttons, t),
    );
    dialog = dialog.child(dialog_grip(AppSettings::DIALOG_SIZE_MOVE_TO, t, accent));
    dialog
}

fn build_move_node(
    node: &FolderNode,
    depth: usize,
    state: &crate::app_state::MoveToDialogState,
    t: Theme,
    accent: Color,
) -> El {
    let key = FolderKey {
        location_kind: Some(
            node.location_kind
                .unwrap_or(frameshelf_core::models::MediaLocationKind::Library),
        ),
        folder: Some(node.folder.clone().unwrap_or_default()),
    };
    let node_key = if depth == 0 && node.folder.as_deref() == Some("") {
        "move-node-root".to_string()
    } else {
        format!(
            "move-node-{}",
            encode_key_part(&format!(
                "{:?}-{}",
                key.location_kind,
                key.folder.as_deref().unwrap_or("")
            ))
        )
    };
    let selected = state.selected.as_ref() == Some(&key);
    let expanded = state.expanded.contains(&key);
    let has_children = !node.children.is_empty();
    let toggle = if has_children {
        el().key(format!("{node_key}-toggle"))
            .role("button")
            .label(if expanded { "折叠" } else { "展开" })
            .size(20.0, 24.0)
            .center()
            .hover(t.hover)
            .cursor(Cursor::Pointer)
            .on_press({
                let key = key.clone();
                move |s: &mut AppState, _tx: &mut Tx| s.move_to_toggle_expanded(key.clone())
            })
            .child(
                text(if expanded { "▾" } else { "▸" })
                    .font(crate::theme::ARROW_FONT)
                    .color(t.text_secondary),
            )
    } else {
        el().w(20.0).h(24.0)
    };
    let row_el = row()
        .key(node_key.clone())
        .role("treeitem")
        .label(node.label.clone())
        .checked(selected)
        .expanded(expanded)
        .w_full()
        .h(24.0)
        .pl(4.0 + depth as f32 * 14.0)
        .gap(4.0)
        .items_center()
        .radius(radius::SM)
        .fill(if selected {
            accent.alpha(0.12)
        } else {
            Color::TRANSPARENT
        })
        .hover(t.hover)
        .cursor(Cursor::Pointer)
        .on_press({
            let key = key.clone();
            move |s: &mut AppState, _tx: &mut Tx| s.move_to_select(key.clone())
        })
        .child(toggle)
        .child(
            text(node.label.clone())
                .font(type_::LABEL)
                .color(if selected { accent } else { t.text })
                .truncate(),
        );
    let mut out = col().w_full().gap(1.0).child(row_el);
    if has_children && expanded {
        for child in &node.children {
            out = out.child(build_move_node(child, depth + 1, state, t, accent));
        }
    }
    out
}

fn build_tag_picker(
    s: &AppState,
    state: &crate::app_state::TagPickerDialogState,
    t: Theme,
    accent: Color,
    dark: bool,
    win_w: f32,
    win_h: f32,
) -> El {
    let key = AppSettings::DIALOG_SIZE_TAG_PICKER;
    let (dw, dh) = dialog_size_for(s, key, (380.0, 400.0), (460.0, 520.0), win_w, win_h);
    let (assigned, partial) = s.tag_picker_assigned_map();
    let search = state.search_edit.text.trim().to_lowercase();
    let searching = !search.is_empty();

    let search_input = text_input(&state.search_edit, type_::BODY)
        .key("tag-picker-search")
        .label("搜索标签")
        .placeholder("搜索标签", t.text_secondary)
        .single_line()
        .align_y(Align::Center)
        .w_full()
        .h(28.0)
        .px(8.0)
        .radius(radius::SM)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .focus_border(theme::focus(dark))
        .color(t.text)
        .on_edit(|s: &mut AppState| match s.dialog.as_mut() {
            Some(DialogState::TagPicker(state)) => &mut state.search_edit,
            // 对话框可能已被后台任务替换：此时按键不应让应用崩溃。
            _ => &mut s.scratch_edit,
        })
        .on_submit(|s: &mut AppState, _tx: &mut Tx| s.confirm_tag_picker());

    let show_assigned_checked = state.show_assigned;
    let show_assigned = components::checkbox(
        "tag-picker-show-assigned",
        "显示已添加的标签",
        "显示已添加的标签",
        show_assigned_checked,
        t,
        accent,
    )
    .on_press(|s: &mut AppState, _tx: &mut Tx| {
        if let Some(DialogState::TagPicker(state)) = s.dialog.as_mut() {
            state.show_assigned = !state.show_assigned;
        }
    });

    let sections = s.tag_sections();
    let mut list = col().key("tag-picker-list").w_full().gap(4.0);
    let mut any_match = false;
    for section in sections {
        let group_matches = !searching || section.name.to_lowercase().contains(&search);
        let visible_tags: Vec<frameshelf_core::models::Tag> = section
            .tags
            .iter()
            .filter(|tag| {
                let is_assigned = assigned.contains(&tag.id);
                if !searching && is_assigned && !state.show_assigned {
                    return false;
                }
                !searching || group_matches || tag.name.to_lowercase().contains(&search)
            })
            .cloned()
            .collect();
        if searching && visible_tags.is_empty() {
            continue;
        }
        if !searching && visible_tags.is_empty() && section.id.is_none() {
            continue;
        }
        any_match |= !visible_tags.is_empty();
        let section_key = section.key();
        let expanded = searching || !state.collapsed_sections.contains(&section_key);
        if section.show_header {
            list = list.child(
                row()
                    .key(format!("tag-picker-section-{section_key}"))
                    .role("button")
                    .label(format!("分组 {}", section.name))
                    .checked(expanded)
                    .w_full()
                    .h(24.0)
                    .px(4.0)
                    .gap(4.0)
                    .items_center()
                    .radius(radius::SM)
                    .hover(t.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                        if !s.tag_picker_search_active() {
                            s.toggle_tag_picker_section(section_key);
                        }
                    })
                    .child(
                        text(if expanded { "▾" } else { "▸" })
                            .font(crate::theme::ARROW_FONT)
                            .color(t.text_secondary),
                    )
                    .child(
                        text(format!("{}（{}）", section.name, visible_tags.len()))
                            .font(type_::LABEL)
                            .color(t.text_secondary)
                            .grow(1.0),
                    ),
            );
        }
        if expanded {
            for tag in visible_tags {
                let tag_id = tag.id;
                let is_assigned = assigned.contains(&tag_id);
                let is_partial = partial.contains(&tag_id);
                let checked = is_assigned || state.checked_new.contains(&tag_id);
                let caption = if is_assigned {
                    format!("{}（{}）  已添加", tag.name, tag.media_count)
                } else if is_partial {
                    format!("{}（{}）  部分已添加", tag.name, tag.media_count)
                } else {
                    format!("{}（{}）", tag.name, tag.media_count)
                };
                let row_el = components::checkbox(
                    format!("tag-picker-item-{tag_id}"),
                    format!("选择标签 {}", tag.name),
                    caption,
                    checked,
                    t,
                    accent,
                )
                .px(if section.show_header { 16.0 } else { 4.0 })
                .w_full();
                let row_el = if is_assigned {
                    row_el
                } else {
                    row_el.on_press(move |s: &mut AppState, _tx: &mut Tx| {
                        s.toggle_tag_picker_checked(tag_id)
                    })
                };
                list = list.child(row_el);
            }
        }
    }
    if !any_match {
        let empty_text = if s.catalog.tags.is_empty() {
            "标签库中还没有标签，请先在左下「标签管理」中新建。"
        } else if !state.show_assigned
            && s.catalog.tags.iter().all(|tag| assigned.contains(&tag.id))
        {
            "所选媒体的标签都已添加。"
        } else {
            "没有匹配的标签。"
        };
        list = list.child(
            text(empty_text)
                .key("tag-picker-empty")
                .font(type_::LABEL)
                .color(crate::theme::muted(dark))
                .wrap(),
        );
    }

    let count = state.checked_new.len();
    let hint = if state.media_ids.len() > 1 {
        format!("勾选要添加到这 {} 项媒体的标签。", state.media_ids.len())
    } else {
        "勾选要添加到所选媒体的标签。".to_string()
    };
    let body = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .child(
            text(hint)
                .key("tag-picker-hint")
                .font(crate::theme::CAPTION)
                .color(crate::theme::muted(dark))
                .wrap(),
        )
        .child(search_input)
        .child(show_assigned)
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .padding(6.0)
                .radius(radius::MD)
                .fill(t.bg)
                .border(1.0, t.card_border)
                .child(components::with_scrollbar(
                    col()
                        .key("tag-picker-scroll")
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .scroll(rune::ScrollSpec {
                            stick_bottom: false,
                        })
                        .child(list),
                    dark,
                )),
        )
        .child(
            text(if count == 0 {
                "还未选择标签".to_string()
            } else {
                format!("已选择 {count} 个标签")
            })
            .key("tag-picker-summary")
            .font(crate::theme::CAPTION_MEDIUM)
            .color(if count > 0 { accent } else { t.text_secondary }),
        );
    let body = if let Some(error) = &state.error_text {
        body.child(
            text(error.clone())
                .key("tag-picker-error")
                .font(type_::LABEL)
                .color(theme::danger(dark)),
        )
    } else {
        body
    };
    let buttons = row()
        .gap(8.0)
        .items_center()
        .child(
            components::button("dialog-cancel", "取消", "取消", false, true, t, accent)
                .w(84.0)
                .on_press(|s: &mut AppState, tx: &mut Tx| s.close_dialog(tx)),
        )
        .child(
            components::button("dialog-ok", "添加标签", "添加", true, count > 0, t, accent)
                .w(84.0)
                .default_button()
                .autofocus()
                .on_press(|s: &mut AppState, _tx: &mut Tx| s.confirm_tag_picker()),
        );
    let mut dialog = shell(
        "dialog-tag-picker",
        "添加标签",
        dw,
        Some(dh),
        "add-tags-button",
        t,
        body,
        footer(buttons, t),
    );
    dialog = dialog.child(dialog_grip(AppSettings::DIALOG_SIZE_TAG_PICKER, t, accent));
    dialog
}

fn build_text_prompt(
    state: &crate::app_state::TextPromptDialogState,
    t: Theme,
    accent: Color,
    dark: bool,
) -> El {
    let input = text_input(&state.edit, type_::BODY)
        .key("dialog-text-prompt-input")
        .label(state.label.clone())
        .single_line()
        .align_y(Align::Center)
        .autofocus()
        .w_full()
        .h(28.0)
        .px(8.0)
        .radius(radius::SM)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .focus_border(theme::focus(dark))
        .color(t.text)
        .on_edit(|s: &mut AppState| match s.dialog.as_mut() {
            Some(DialogState::TextPrompt(state)) => &mut state.edit,
            // 对话框可能已被后台任务替换：此时按键不应让应用崩溃。
            _ => &mut s.scratch_edit,
        })
        .on_submit(|s: &mut AppState, _tx: &mut Tx| s.confirm_text_prompt())
        .on_key_preview(|s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| {
            if ev.key == rune::Key::Escape {
                s.close_dialog(tx);
                true
            } else {
                false
            }
        });
    let mut body = col()
        .w_full()
        .gap(5.0)
        .child(
            text(state.label.clone())
                .font(crate::theme::CAPTION_STRONG)
                .color(crate::theme::muted(dark))
                .wrap(),
        )
        .child(input.mt(4.0));
    if let Some(error) = &state.error_text {
        body = body.child(
            text(error.clone())
                .key("dialog-text-prompt-error")
                .font(crate::theme::CAPTION)
                .color(theme::danger(dark))
                .wrap()
                .mt(4.0),
        );
    }
    let buttons = row()
        .gap(8.0)
        .items_center()
        .child(
            components::button("dialog-cancel", "取消", "取消", false, true, t, accent)
                .w(84.0)
                .on_press(|s: &mut AppState, tx: &mut Tx| s.close_dialog(tx)),
        )
        .child(
            components::button("dialog-ok", "确定", "确定", true, true, t, accent)
                .w(84.0)
                .default_button()
                .autofocus()
                .on_press(|s: &mut AppState, _tx: &mut Tx| s.confirm_text_prompt()),
        );
    shell(
        "dialog-text-prompt",
        &state.title,
        440.0,
        None,
        "pane-center",
        t,
        body,
        footer(buttons, t),
    )
}

fn build_rating_note(
    state: &crate::app_state::RatingNoteDialogState,
    t: Theme,
    accent: Color,
    dark: bool,
) -> El {
    let count_text = format!("{} / 2000", state.edit.text.chars().count().min(2000));
    let input = text_input(&state.edit, type_::BODY)
        .key("dialog-rating-note-input")
        .label("评分备注")
        .placeholder(
            "输入评分备注（最长 2000 字，留空表示清除）",
            t.text_secondary,
        )
        .autofocus()
        .w_full()
        .h(170.0)
        .px(8.0)
        .py(6.0)
        .radius(radius::SM)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .focus_border(theme::focus(dark))
        .color(t.text)
        .on_edit(|s: &mut AppState| match s.dialog.as_mut() {
            Some(DialogState::RatingNote(state)) => &mut state.edit,
            // 对话框可能已被后台任务替换：此时按键不应让应用崩溃。
            _ => &mut s.scratch_edit,
        })
        .on_key_preview(|s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| {
            if ev.key == rune::Key::Escape {
                s.close_dialog(tx);
                true
            } else if ev.key == rune::Key::Enter && ev.mods.ctrl {
                s.confirm_rating_note();
                tx.focus("pane-detail", false);
                true
            } else {
                false
            }
        });
    let body = col()
        .w_full()
        .gap(0.0)
        .child(
            text("评分备注按资源库分别保存；留空保存即清除。")
                .font(type_::BODY)
                .color(t.text_secondary)
                .wrap()
                .mb(12.0),
        )
        .child(input)
        .child(
            text(count_text)
                .key("dialog-rating-note-count")
                .font(crate::theme::MICRO)
                .color(crate::theme::muted(dark))
                .ml(0.0)
                .mt(5.0)
                .w_full()
                .justify_end(),
        );
    let buttons = row()
        .gap(8.0)
        .items_center()
        .child(
            components::button("dialog-cancel", "取消", "取消", false, true, t, accent)
                .w(84.0)
                .on_press(|s: &mut AppState, tx: &mut Tx| s.close_dialog(tx)),
        )
        .child(
            components::button("dialog-ok", "保存评分备注", "保存", true, true, t, accent)
                .w(84.0)
                .default_button()
                .on_press(|s: &mut AppState, _tx: &mut Tx| s.confirm_rating_note()),
        );
    shell(
        "dialog-rating-note",
        "评分备注",
        500.0,
        None,
        "rating-note-button",
        t,
        body,
        footer(buttons, t),
    )
}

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

fn build_update(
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
        footer(buttons, t),
    )
}

#[allow(dead_code)]
fn _keep_dialog_helpers(
    _: &TagGroupSection,
    _: &FolderNode,
    _: &TextEdit,
    _: FolderKey,
    _: &PopupMenu,
    _: folder_tree::FolderTreeError,
    _: tag_group::TagGroupOption,
) {
    let _ = folder_node_key;
    let _ = encode_key_part;
}

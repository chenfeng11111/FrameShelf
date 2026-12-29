use crate::app_state::{AppState, DialogState, MessageKind};
use crate::components;
use crate::layout;
use crate::theme;
use frameshelf_core::models::AppSettings;
use rune::tok::{Theme, radius, type_};
use rune::{Color, Cursor, Drag, El, Phase, Tx, col, el, row, text};

use super::import::build_import;
use super::move_to::build_move_to;
use super::new_library::build_new_library;
use super::tag_picker::build_tag_picker;
use super::text_prompt::{build_rating_note, build_text_prompt};
use super::update::build_update;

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
    let Some(message) = s.message.as_ref() else {
        return el();
    };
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

pub(super) fn dialog_size_for(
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
        DialogState::NewLibrary(state) => build_new_library(state, t, accent, dark),
        DialogState::Import(state) => build_import(s, state, t, accent, dark, win_w, win_h),
        DialogState::MoveTo(state) => build_move_to(s, state, t, accent, dark, win_w, win_h),
        DialogState::TagPicker(state) => build_tag_picker(s, state, t, accent, dark, win_w, win_h),
        DialogState::TextPrompt(state) => build_text_prompt(state, t, accent, dark),
        DialogState::RatingNote(state) => build_rating_note(state, t, accent, dark),
        DialogState::Update(state) => build_update(s, state, t, accent, dark),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn shell(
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

pub(super) fn footer(row_buttons: El) -> El {
    row()
        .w_full()
        .justify_end()
        .items_center()
        .gap(8.0)
        .child(row_buttons)
}

pub(super) fn dialog_grip(key: &'static str, t: Theme, _accent: Color) -> El {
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
                Phase::Up => {}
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

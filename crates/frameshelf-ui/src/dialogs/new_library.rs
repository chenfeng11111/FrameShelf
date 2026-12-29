use crate::app_state::{AppState, DialogState};
use crate::components;
use crate::theme;
use rune::tok::{Theme, radius, type_};
use rune::{Align, Color, El, FileDialogOptions, Tx, col, row, text, text_input};

use super::overlay::{footer, shell};

pub(super) fn build_new_library(
    state: &crate::app_state::NewLibraryDialogState,
    t: Theme,
    accent: Color,
    dark: bool,
) -> El {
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
        footer(buttons),
    )
}

pub(super) fn media_extensions() -> Vec<&'static str> {
    frameshelf_core::rules::media_formats::IMAGE_EXTENSIONS
        .iter()
        .chain(frameshelf_core::rules::media_formats::VIDEO_EXTENSIONS.iter())
        .map(|ext| ext.trim_start_matches('.'))
        .collect()
}

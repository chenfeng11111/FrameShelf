use crate::app_state::{AppState, DialogState};
use crate::components;
use crate::theme;
use rune::tok::{Theme, radius, type_};
use rune::{Align, Color, El, KeyEvent, Tx, col, row, text, text_input};

use super::overlay::{footer, shell};

pub(super) fn build_text_prompt(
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
        footer(buttons),
    )
}

pub(super) fn build_rating_note(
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
        footer(buttons),
    )
}

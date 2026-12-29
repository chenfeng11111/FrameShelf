use crate::app_state::{AppState, DialogState};
use crate::components;
use crate::theme;
use frameshelf_core::models::AppSettings;
use rune::tok::{Theme, radius, type_};
use rune::{Align, Color, Cursor, El, Tx, col, row, text, text_input};

use super::overlay::{dialog_grip, dialog_size_for, footer, shell};

pub(super) fn build_tag_picker(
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
        footer(buttons),
    );
    dialog = dialog.child(dialog_grip(AppSettings::DIALOG_SIZE_TAG_PICKER, t, accent));
    dialog
}

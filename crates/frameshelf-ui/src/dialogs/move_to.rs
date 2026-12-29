use crate::app_state::{AppState, FolderKey};
use crate::components;
use crate::theme;
use crate::views::left::encode_key_part;
use frameshelf_core::models::AppSettings;
use frameshelf_core::rules::folder_tree::FolderNode;
use rune::tok::{Theme, radius, type_};
use rune::{Color, Cursor, El, Tx, col, el, row, text};

use super::overlay::{dialog_grip, dialog_size_for, footer, shell};

pub(super) fn build_move_to(
    s: &AppState,
    state: &crate::app_state::MoveToDialogState,
    t: Theme,
    accent: Color,
    dark: bool,
    win_w: f32,
    win_h: f32,
) -> El {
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
        footer(buttons),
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

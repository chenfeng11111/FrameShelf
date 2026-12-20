//! Main toolbar: library display name, recent libraries and command entries.

use rune::tok::{Theme, radius, type_};
use rune::{Color, Cursor, El, FileDialogOptions, PopupMenu, Tx, el, row, text};

use crate::app_state::AppState;
use crate::components;

pub fn build(s: &AppState, t: Theme, accent: Color, dark: bool) -> El {
    let has_library = s.has_library();
    let has_selection = !s.browse.selection.selected.is_empty();
    let busy = s.is_busy();
    let title = if has_library {
        format!("FrameShelf — {}", s.library.display_name)
    } else {
        "FrameShelf".to_string()
    };

    let recent_enabled = !s.settings.recent_libraries.is_empty();
    let recent = components::button(
        "toolbar-recent",
        "最近打开的资源库",
        "最近 ▾",
        false,
        recent_enabled,
        t,
        accent,
    )
    .on_press(|s: &mut AppState, tx: &mut Tx| {
        let entries: Vec<(String, String)> = s
            .settings
            .recent_libraries
            .iter()
            .enumerate()
            .map(|(index, item)| {
                (
                    index.to_string(),
                    format!("{}  ·  {}", item.name, item.path),
                )
            })
            .collect();
        if entries.is_empty() {
            return;
        }
        let menu = PopupMenu::picker(entries, "");
        tx.popup_menu(menu, "toolbar-recent", |s: &mut AppState, picked, _| {
            if let Some(id) = picked
                && let Ok(index) = id.parse::<usize>()
                && let Some(item) = s.settings.recent_libraries.get(index).cloned()
            {
                if std::path::Path::new(&item.path).is_dir() {
                    s.open_library_async(item.path, None);
                } else {
                    frameshelf_core::services::settings::remove_recent_library(
                        &mut s.settings,
                        &item.path,
                    );
                    s.persist_settings();
                    s.show_error(
                        "无法打开资源库",
                        "该最近资源库目录不存在，已从最近列表移除。",
                    );
                }
            }
        });
    });

    row()
        .key("toolbar")
        .role("toolbar")
        .label("主工具栏")
        .w_full()
        .h(crate::layout::HEADER_H)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .fill(t.card)
        .border(1.0, t.control_off)
        .child(
            text(title)
                .key("app-title")
                .font(type_::TITLE)
                .color(t.text),
        )
        .child(
            components::button(
                "toolbar-new-library",
                "新建资源库",
                "新建资源库",
                false,
                true,
                t,
                accent,
            )
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.open_new_library_dialog()),
        )
        .child(
            components::button(
                "toolbar-open-library",
                "打开资源库",
                "打开资源库",
                false,
                true,
                t,
                accent,
            )
            .on_press(|_s: &mut AppState, tx: &mut Tx| {
                tx.open_folder(
                    FileDialogOptions {
                        title: "打开资源库".to_string(),
                        ..Default::default()
                    },
                    |s: &mut AppState, result, _tx| {
                        if let Ok(Some(path)) = result {
                            s.open_library_async(path.to_string_lossy().into_owned(), None);
                        }
                    },
                );
            }),
        )
        .child(recent)
        .child(
            components::button(
                "toolbar-import",
                "导入媒体",
                "导入",
                true,
                has_library && !busy,
                t,
                accent,
            )
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.open_import_dialog(Vec::new())),
        )
        .child(
            components::button(
                "toolbar-refresh",
                "刷新资源库",
                "刷新",
                false,
                has_library && !busy,
                t,
                accent,
            )
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.refresh_library_async(true)),
        )
        .child(
            components::button(
                "toolbar-rename",
                "重命名",
                "重命名",
                false,
                has_library && has_selection && !busy,
                t,
                accent,
            )
            .on_press(|s: &mut AppState, tx: &mut Tx| s.begin_rename(tx)),
        )
        .child(
            components::button(
                "toolbar-move",
                "移动到",
                "移动到…",
                false,
                has_library && has_selection && !busy,
                t,
                accent,
            )
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.open_move_to_dialog()),
        )
        .child(
            components::button(
                "toolbar-remove",
                "移出资源库",
                "移出",
                false,
                has_library && has_selection && !busy,
                t,
                accent,
            )
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.request_remove_selected()),
        )
        .child(
            components::button(
                "toolbar-duplicates",
                "查重",
                "查重…",
                false,
                s.can_find_duplicates(),
                t,
                accent,
            )
            .on_press(|s: &mut AppState, tx: &mut Tx| s.open_duplicates_window(tx)),
        )
        .child(el().grow(1.0))
        .child(
            components::button(
                "toolbar-about",
                "关于",
                "关于 FrameShelf",
                false,
                true,
                t,
                accent,
            )
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.open_about()),
        )
        .child(
            // simple library badge / hint when empty
            text(if has_library {
                s.library.window_title()
            } else {
                "未打开资源库".to_string()
            })
            .key("toolbar-library-badge")
            .font(type_::LABEL)
            .color(if has_library {
                accent
            } else {
                t.text_secondary
            })
            .help("当前窗口标题")
            .cursor(Cursor::Default)
            .px(8.0)
            .h(24.0)
            .radius(radius::SM)
            .fill(t.bg),
        )
        .child(
            text(if dark { "深色" } else { "浅色" })
                .font(type_::LABEL)
                .color(t.text_secondary),
        )
}

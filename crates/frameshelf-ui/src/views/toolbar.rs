//! Main toolbar: library display name, recent libraries and command entries.

use rune::tok::{Theme, radius, type_};
use rune::{Color, Cursor, El, FileDialogOptions, PopupMenu, Tx, el, row, text};

use crate::app_state::AppState;
use crate::components;

fn toolbar_separator(t: Theme) -> El {
    el().w(1.0).h(18.0).fill(t.separator)
}

/// Top-right theme switch: shows the theme it will switch to (sun → light, moon → dark).
fn theme_toggle_button(dark: bool, t: Theme) -> El {
    let (glyph, target) = if dark {
        ("☀", "亮色")
    } else {
        ("☾", "暗色")
    };
    let label = format!("切换到{target}主题");
    el().key("toolbar-theme-toggle")
        .role("button")
        .label(label.clone())
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .size(28.0, 28.0)
        .center()
        .radius(radius::SM)
        .fill(t.card)
        .border(1.0, t.card_border)
        .hover(t.hover)
        .press(t.press)
        .shadow(1.0, 1.5, t.shadow_soft)
        .help(label)
        .on_press(|s: &mut AppState, tx: &mut Tx| s.toggle_theme(tx))
        .child(text(glyph).font(crate::theme::ICON_FONT).color(t.text))
}

pub fn build(s: &AppState, t: Theme, accent: Color, dark: bool) -> El {
    let has_library = s.has_library();
    let has_selection = !s.browse.selection.selected.is_empty();
    let busy = s.is_busy();

    let recent_enabled = !s.settings.recent_libraries.is_empty();
    let recent = components::dropdown_trigger(
        "toolbar-recent",
        "button",
        "最近打开的资源库",
        "最近",
        recent_enabled,
        false,
        t,
        accent,
    )
    .help("打开最近的资源库")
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

    let mut bar = row()
        .key("toolbar")
        .role("toolbar")
        .label("主工具栏")
        .w_full()
        .h(crate::layout::HEADER_H)
        .px(12.0)
        .gap(6.0)
        .items_center()
        .fill(t.card)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.separator)
        .child(
            text(if has_library {
                format!("FrameShelf — {}", s.library.display_name)
            } else {
                "FrameShelf".to_string()
            })
            .key("app-title")
            .font(type_::TITLE)
            .color(t.text),
        )
        .child(
            components::button(
                "toolbar-new-library",
                "新建资源库",
                "新建…",
                false,
                true,
                t,
                accent,
            )
            .help("新建资源库")
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.open_new_library_dialog()),
        )
        .child(
            components::button(
                "toolbar-open-library",
                "打开资源库",
                "打开…",
                false,
                true,
                t,
                accent,
            )
            .help("打开已有资源库")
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
        .child(toolbar_separator(t))
        .child(
            components::button(
                "toolbar-import",
                "导入媒体",
                "导入…",
                true,
                has_library && !busy,
                t,
                accent,
            )
            .help("导入图片或视频")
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
            .help("重新读取文件夹、标签和媒体")
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.refresh_library_async(true)),
        )
        .child(
            components::button(
                "toolbar-rename",
                "重命名",
                "重命名…",
                false,
                has_library && has_selection && !busy,
                t,
                accent,
            )
            .help("重命名选中的库内文件（F2）；选中多个时按当前顺序编号")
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
            .help("将选中的库内文件移动到其他文件夹（Ctrl+M）")
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.open_move_to_dialog()),
        )
        .child(
            components::danger_button(
                "toolbar-remove",
                "移出资源库",
                "移出资源库",
                has_library && has_selection && !busy,
                t,
                crate::theme::danger(dark),
            )
            .help("从资源库移出选中的媒体（Delete）")
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.request_remove_selected()),
        )
        .child(toolbar_separator(t))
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
            .help("在左侧选中的文件夹里按时长查找疑似重复的视频")
            .on_press(|s: &mut AppState, tx: &mut Tx| s.open_duplicates_window(tx)),
        )
        .child(el().grow(1.0));

    if has_library {
        bar = bar
            .child(
                text(s.library.display_name.clone())
                    .key("library-display-name")
                    .font(type_::LABEL)
                    .color(t.text_secondary)
                    .truncate(),
            )
            .child(
                el().px(6.0)
                    .h(18.0)
                    .center()
                    .radius(4.0)
                    .fill(t.control_track)
                    .border(1.0, t.card_border)
                    .child(
                        text(format!("{} 项", s.library.total_media_count))
                            .key("library-count-badge")
                            .font(crate::theme::MICRO)
                            .color(crate::theme::muted(dark)),
                    ),
            );
    } else {
        bar = bar.child(el().grow(0.0));
    }

    bar.child(
        components::button("toolbar-about", "关于", "关于", false, true, t, accent)
            .help("关于 FrameShelf")
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.open_about()),
    )
    .child(theme_toggle_button(dark, t))
}

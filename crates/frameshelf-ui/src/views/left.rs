//! Left column: folder tree (top) and tag manager (bottom).

use std::collections::HashSet;

use frameshelf_core::models::MediaLocationKind;
use frameshelf_core::rules::folder_tree::{self, FolderNode};
use rune::tok::{Theme, radius, type_};
use rune::{
    Align, Cursor, El, Key, KeyEvent, PointerPress, PopupItem, PopupMenu, ScrollSpec, Tx, col, el,
    row, text, text_input,
};

use crate::app_state::{AppState, FolderKey};
use crate::components;

pub fn encode_key_part(path: &str) -> String {
    let mut out = String::new();
    for byte in path.as_bytes() {
        let ch = *byte as char;
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || *byte >= 0x80 {
            if *byte >= 0x80 {
                // Keep UTF-8 bytes percent-encoded for deterministic ASCII keys.
                out.push_str(&format!("%{byte:02X}"));
            } else {
                out.push(ch);
            }
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub fn folder_node_key(key: &FolderKey) -> String {
    if key.is_all() {
        "folder-node-root".to_string()
    } else if key.is_referenced_root() {
        "folder-node-ref".to_string()
    } else if key.location_kind == Some(MediaLocationKind::Library) {
        format!(
            "folder-node-lib-{}",
            encode_key_part(key.folder.as_deref().unwrap_or(""))
        )
    } else {
        format!(
            "folder-node-ref-{}",
            encode_key_part(key.folder.as_deref().unwrap_or(""))
        )
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_left_column(
    s: &AppState,
    width: f32,
    height: f32,
    top_height: f32,
    bottom_height: f32,
    t: Theme,
    accent: Color,
    dark: bool,
    splitter: El,
) -> El {
    col()
        .key("pane-left")
        .role("region")
        .label("文件夹与标签")
        .w(width)
        .h(height)
        .min_h(0.0)
        .child(build_folder_tree(s, top_height, t, accent, dark))
        .child(splitter)
        .child(build_tag_manager(s, bottom_height, t, accent, dark))
}

use rune::Color;

fn build_folder_tree(s: &AppState, height: f32, t: Theme, accent: Color, dark: bool) -> El {
    let mut panel = components::panel("pane-folder-tree", "资源库文件夹", t)
        .pane_size(height)
        .padding(8.0)
        .focusable(true)
        .on_key(
            |s: &mut AppState, ev: &KeyEvent, _tx: &mut Tx| match ev.key {
                Key::Function(2) => {
                    s.open_rename_folder_dialog();
                    true
                }
                Key::Delete => {
                    s.open_delete_folder_confirm();
                    true
                }
                _ => false,
            },
        );

    // Header row: title + folder actions (legacy 资源库文件夹).
    panel = panel.child(
        row()
            .w_full()
            .items_center()
            .gap(6.0)
            .child(
                components::section_heading("资源库文件夹", t)
                    .grow(1.0)
                    .help("F2 重命名文件夹 · Delete 删除文件夹 · 右键可置顶、重命名或删除"),
            )
            .child(
                components::button(
                    "folder-new",
                    "新建文件夹",
                    "新建文件夹",
                    false,
                    s.has_library() && !s.is_busy(),
                    t,
                    accent,
                )
                .h(24.0)
                .px(7.0)
                .help("在选中的文件夹（或资源库根目录）下新建子文件夹")
                .on_press(|s: &mut AppState, _tx: &mut Tx| s.open_new_folder_dialog()),
            )
            .child(
                components::danger_button(
                    "folder-delete",
                    "删除文件夹",
                    "删除文件夹",
                    s.has_library() && !s.is_busy() && s.folder_tree.selected.is_library_folder(),
                    t,
                    crate::theme::danger(dark),
                )
                .h(24.0)
                .px(7.0)
                .help("删除选中的文件夹及其中的所有文件和子文件夹（Delete）")
                .on_press(|s: &mut AppState, _tx: &mut Tx| s.open_delete_folder_confirm()),
            ),
    );

    if s.folder_tree.has_folders {
        panel = panel.child(
            row()
                .w_full()
                .items_center()
                .gap(6.0)
                .child(
                    text("排序")
                        .font(type_::LABEL)
                        .color(crate::theme::muted(dark)),
                )
                .child(
                    el().key("folder-sort-combo")
                        .role("combobox")
                        .label("文件夹排序方式")
                        .focusable(true)
                        .cursor(Cursor::Pointer)
                        .grow(1.0)
                        .h(26.0)
                        .px(8.0)
                        .center()
                        .radius(radius::SM)
                        .fill(t.bg)
                        .border(1.0, t.card_border)
                        .help("顶层文件夹可按名称排序，或按「置顶」记录的手动顺序显示；子文件夹始终按名称排序")
                        .on_press(|s: &mut AppState, tx: &mut Tx| {
                            let entries = vec![
                                ("name".to_string(), "按名称排序".to_string()),
                                ("manual".to_string(), "手动排序".to_string()),
                            ];
                            let selected = s.folder_tree.sort_mode.as_str();
                            tx.popup_menu(
                                PopupMenu::picker(entries, selected),
                                "folder-sort-combo",
                                |s: &mut AppState, picked, _| {
                                    let mode = match picked {
                                        Some("manual") => {
                                            frameshelf_core::models::FolderSortMode::Manual
                                        }
                                        Some("name") => {
                                            frameshelf_core::models::FolderSortMode::Name
                                        }
                                        _ => return,
                                    };
                                    s.set_folder_sort_mode(mode);
                                },
                            );
                        })
                        .child(
                            text(match s.folder_tree.sort_mode {
                                frameshelf_core::models::FolderSortMode::Name => "按名称排序",
                                frameshelf_core::models::FolderSortMode::Manual => "手动排序",
                            })
                            .font(type_::LABEL)
                            .color(t.text),
                        ),
                ),
        );
    }

    let mut list = col().key("folder-tree-list").w_full().gap(1.0);
    if s.has_library() {
        let selected = &s.folder_tree.selected;
        let expanded = &s.folder_tree.expanded;
        for node in &s.folder_tree.roots {
            list = list.child(build_folder_node(
                s, node, 0, selected, expanded, t, accent, dark,
            ));
        }
    } else {
        list = list.child(
            text("打开资源库后显示文件夹")
                .font(type_::LABEL)
                .color(crate::theme::muted(dark))
                .wrap(),
        );
    }

    panel.child(
        col()
            .key("folder-tree-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(list),
    )
}

trait PaneSizeExt {
    fn pane_size(self, height: f32) -> Self;
}

impl PaneSizeExt for El {
    fn pane_size(self, height: f32) -> Self {
        self.w_full().h(height).min_h(0.0)
    }
}

#[allow(clippy::too_many_arguments)]
fn build_folder_node(
    s: &AppState,
    node: &FolderNode,
    depth: usize,
    selected: &FolderKey,
    expanded: &HashSet<FolderKey>,
    t: Theme,
    accent: Color,
    dark: bool,
) -> El {
    let key = FolderKey::from_node(node);
    let row_key = folder_node_key(&key);
    let is_selected = *selected == key;
    let is_expanded = expanded.contains(&key) || key.is_all() || key.is_referenced_root();
    let has_children = !node.children.is_empty();
    let count = if key.is_all() {
        s.library.total_media_count as i32
    } else if key.is_referenced_root() {
        *s.folder_tree
            .counts
            .get(&FolderKey::referenced_root())
            .unwrap_or(&0)
    } else {
        *s.folder_tree.counts.get(&key).unwrap_or(&0)
    };
    let label = if key.is_all() {
        "全部媒体".to_string()
    } else {
        node.label.clone()
    };

    let toggle: El = if has_children {
        el().key(format!("{row_key}-toggle"))
            .role("button")
            .label(if is_expanded { "折叠" } else { "展开" })
            .size(20.0, 24.0)
            .center()
            .radius(radius::SM)
            .hover_fill(t.hover)
            .cursor(Cursor::Pointer)
            .on_press({
                let key = key.clone();
                move |s: &mut AppState, _tx: &mut Tx| s.toggle_folder_expanded(key.clone())
            })
            .child(
                text(if is_expanded { "▾" } else { "▸" })
                    .font(crate::theme::ARROW_FONT)
                    .color(t.text_secondary),
            )
    } else {
        el().w(20.0).h(24.0)
    };

    let row_el = row()
        .key(row_key.clone())
        .role("treeitem")
        .label(label.clone())
        .checked(is_selected)
        .expanded(is_expanded)
        .w_full()
        .h(24.0)
        .pr(6.0)
        .pl(4.0 + depth as f32 * 12.0)
        .gap(2.0)
        .items_center()
        .radius(radius::SM)
        .fill(if is_selected {
            accent.alpha(0.16)
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(t.hover)
        .cursor(Cursor::Pointer)
        .on_press({
            let key = key.clone();
            move |s: &mut AppState, _tx: &mut Tx| s.select_folder(key.clone())
        })
        .on_secondary_press({
            let key = key.clone();
            move |s: &mut AppState, press: PointerPress, tx: &mut Tx| {
                s.select_folder(key.clone());
                open_folder_context_menu(s, &key, press, tx);
            }
        })
        .child(toggle)
        .child(
            text(label)
                .font(type_::LABEL)
                .color(if is_selected { accent } else { t.text })
                .truncate()
                .grow(1.0)
                .help(node.folder.clone().unwrap_or_default()),
        )
        .child(
            el().px(6.0)
                .h(18.0)
                .center()
                .radius(8.0)
                .fill(t.control_off)
                .child(
                    text(count.to_string())
                        .key(format!("{row_key}-count"))
                        .font(rune::TextStyle::new(10.0, 500.0))
                        .color(crate::theme::muted(dark)),
                ),
        );

    let mut output = col().w_full().gap(1.0).child(row_el);
    if has_children && is_expanded {
        for child in &node.children {
            output = output.child(build_folder_node(
                s,
                child,
                depth + 1,
                selected,
                expanded,
                t,
                accent,
                dark,
            ));
        }
    }
    output
}

fn open_folder_context_menu(s: &AppState, key: &FolderKey, press: PointerPress, tx: &mut Tx) {
    let is_library_folder = key.is_library_folder();
    if !is_library_folder {
        return;
    }
    let node = s.find_folder_node(key).cloned();
    let top_level = node
        .as_ref()
        .is_some_and(folder_tree::is_top_level_library_folder);
    let menu = PopupMenu::new()
        .item(PopupItem::new("pin", "置顶").enabled(top_level))
        .separator()
        .item(PopupItem::new("rename", "重命名文件夹"))
        .item(PopupItem::new("new-folder", "新建子文件夹"))
        .item(PopupItem::new("delete", "删除文件夹").destructive(true));
    let key = key.clone();
    tx.popup_menu(
        menu,
        press,
        move |s: &mut AppState, picked, _| match picked {
            Some("pin") => s.pin_folder_to_top(&key),
            Some("new-folder") => s.open_new_folder_dialog(),
            Some("rename") => s.open_rename_folder_dialog(),
            Some("delete") => s.open_delete_folder_confirm(),
            _ => {}
        },
    );
}

fn build_tag_manager(s: &AppState, height: f32, t: Theme, accent: Color, dark: bool) -> El {
    let mut panel = components::panel("pane-tag-manager", "标签管理", t)
        .w_full()
        .h(height)
        .min_h(0.0)
        .padding(8.0);

    panel = panel.child(
        row()
            .w_full()
            .items_center()
            .gap(6.0)
            .child(
                components::section_heading("标签管理", t)
                    .grow(1.0)
                    .help("分组只用于整理标签：在这里和「添加标签」时按分组折叠、查找，不影响筛选"),
            )
            .child(
                components::flat_button(
                    "tag-group-add",
                    "新建标签分组",
                    "＋ 分组",
                    false,
                    t,
                    accent,
                    dark,
                )
                .help("新建标签分组，把标签归类，方便查找")
                .on_press(|s: &mut AppState, _tx: &mut Tx| s.start_new_tag_group_dialog()),
            ),
    );

    let has_groups = !s.catalog.groups.is_empty();
    let new_row = row()
        .w_full()
        .gap(6.0)
        .items_center()
        .child(
            text_input(&s.catalog.new_tag_edit, type_::LABEL)
                .key("tag-new-name")
                .label("新标签名称")
                .placeholder("新标签名称", t.text_secondary)
                .single_line()
                .align_y(Align::Center)
                .h(28.0)
                .px(7.0)
                .grow(1.0)
                .radius(radius::SM)
                .fill(t.bg)
                .border(1.0, t.card_border)
                .focus_border(accent)
                .color(t.text)
                .help("输入新标签名称，按 Enter 添加")
                .on_edit(|s: &mut AppState| &mut s.catalog.new_tag_edit)
                .on_submit(|s: &mut AppState, _tx: &mut Tx| s.create_tag_from_input()),
        )
        .child(
            components::button(
                "tag-add",
                "添加标签",
                "添加",
                true,
                s.has_library() && !s.is_busy(),
                t,
                accent,
            )
            .h(28.0)
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.create_tag_from_input()),
        );
    panel = panel.child(new_row);

    if has_groups {
        let target_row = row()
            .w_full()
            .gap(6.0)
            .items_center()
            .child(
                text("添加到")
                    .font(type_::LABEL)
                    .color(crate::theme::muted(dark)),
            )
            .child(
                el().key("tag-target-group")
                    .role("combobox")
                    .label("新标签的分组")
                    .focusable(true)
                    .cursor(Cursor::Pointer)
                    .grow(1.0)
                    .h(26.0)
                    .px(7.0)
                    .center()
                    .radius(radius::SM)
                    .fill(t.bg)
                    .border(1.0, t.card_border)
                    .help("新建的标签放入这个分组")
                    .on_press(|s: &mut AppState, tx: &mut Tx| {
                        let entries: Vec<(String, String)> = s
                            .tag_group_options()
                            .into_iter()
                            .map(|option| {
                                (
                                    option
                                        .id
                                        .map(|id| id.to_string())
                                        .unwrap_or_else(|| "-1".to_string()),
                                    option.name,
                                )
                            })
                            .collect();
                        let selected = s
                            .catalog
                            .selected_target_group
                            .map(|id| id.to_string())
                            .unwrap_or_else(|| "-1".to_string());
                        tx.popup_menu(
                            PopupMenu::picker(entries, &selected),
                            "tag-target-group",
                            |s: &mut AppState, picked, _| {
                                if let Some(id) = picked {
                                    s.catalog.selected_target_group = if id == "-1" {
                                        None
                                    } else {
                                        id.parse::<i64>().ok()
                                    };
                                }
                            },
                        );
                    })
                    .child(
                        text(
                            s.tag_group_options()
                                .into_iter()
                                .find(|option| option.id == s.catalog.selected_target_group)
                                .map(|option| option.name)
                                .unwrap_or_else(|| "未分组".to_string()),
                        )
                        .font(type_::LABEL)
                        .color(t.text),
                    ),
            );
        panel = panel.child(target_row);
    }

    if let Some(error) = &s.catalog.error_text {
        panel = panel.child(
            text(error.clone())
                .key("tag-manager-error")
                .font(type_::LABEL)
                .color(crate::theme::danger(dark))
                .wrap(),
        );
    }

    let mut content = col().key("tag-manager-list").w_full().gap(4.0);
    if s.catalog.tags.is_empty() {
        content = content.child(
            text("还没有标签，在上方输入名称后点击“添加”。")
                .font(type_::LABEL)
                .color(crate::theme::muted(dark))
                .wrap(),
        );
    } else {
        for section in s.tag_sections() {
            if section.show_header {
                let section_id = section.key();
                let section_key = format!("tag-section-{section_id}");
                let collapsed = !section.is_expanded;
                let group_id = section.id;
                let section_name = section.name.clone();
                let section_tag_count = section.tags.len();
                let mut header = row()
                    .key(section_key.clone())
                    .role("button")
                    .label(section_name.clone())
                    .checked(!collapsed)
                    .w_full()
                    .h(24.0)
                    .px(4.0)
                    .items_center()
                    .gap(4.0)
                    .radius(radius::SM)
                    .hover_fill(t.hover)
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                        s.toggle_tag_section(section_id)
                    })
                    .child(
                        text(if collapsed { "▸" } else { "▾" })
                            .font(crate::theme::ARROW_FONT)
                            .color(t.text_secondary),
                    )
                    .child(
                        text(format!("{}（{}）", section_name, section_tag_count))
                            .font(type_::LABEL)
                            .color(t.text)
                            .truncate()
                            .grow(1.0)
                            .help(section_name.clone()),
                    );
                if let Some(group_id) = group_id {
                    header = header
                        .child(
                            components::flat_button(
                                format!("tag-group-rename-{group_id}"),
                                "重命名分组",
                                "重命名",
                                false,
                                t,
                                accent,
                                dark,
                            )
                            .help("重命名分组")
                            .on_press(
                                move |s: &mut AppState, _tx: &mut Tx| {
                                    s.start_rename_tag_group_dialog(group_id)
                                },
                            ),
                        )
                        .child(
                            components::flat_button(
                                format!("tag-group-delete-{group_id}"),
                                "删除分组",
                                "删除",
                                true,
                                t,
                                accent,
                                dark,
                            )
                            .help("删除分组（标签会变为未分组）")
                            .on_press(
                                move |s: &mut AppState, _tx: &mut Tx| {
                                    s.request_delete_tag_group(group_id)
                                },
                            ),
                        );
                }
                content = content.child(header);
            }
            if section.is_expanded || !section.show_header {
                for tag in section.tags.clone() {
                    let tag_id = tag.id;
                    let tag_name = tag.name.clone();
                    let tag_for_row = tag.clone();
                    let row_key = format!("tag-row-{tag_id}");
                    let row_el = row()
                        .key(row_key)
                        .role("listitem")
                        .label(format!("标签 {}", tag_name))
                        .w_full()
                        .h(24.0)
                        .pl(if section.show_header { 24.0 } else { 10.0 })
                        .pr(2.0)
                        .items_center()
                        .gap(2.0)
                        .radius(radius::SM)
                        .hover_fill(t.hover)
                        .cursor(Cursor::Pointer)
                        .help("右键可重命名、移动到分组或删除")
                        .on_secondary_press(
                            move |s: &mut AppState, press: PointerPress, tx: &mut Tx| {
                                open_tag_context_menu(s, &tag_for_row, press, tx);
                            },
                        )
                        .child(
                            text(tag_name.clone())
                                .font(type_::LABEL)
                                .color(t.text)
                                .truncate()
                                .grow(1.0)
                                .help(tag_name.clone()),
                        )
                        .child(
                            el().px(6.0)
                                .h(18.0)
                                .center()
                                .radius(8.0)
                                .fill(t.control_off)
                                .help("使用该标签的媒体数量")
                                .child(
                                    text(tag.media_count.to_string())
                                        .font(rune::TextStyle::new(10.0, 500.0))
                                        .color(crate::theme::muted(dark)),
                                ),
                        )
                        .child(
                            components::flat_button(
                                format!("tag-rename-{tag_id}"),
                                "重命名标签",
                                "重命名",
                                false,
                                t,
                                accent,
                                dark,
                            )
                            .help("重命名标签")
                            .on_press(
                                move |s: &mut AppState, _tx: &mut Tx| {
                                    s.start_rename_tag_dialog(tag_id)
                                },
                            ),
                        )
                        .child(
                            components::flat_button(
                                format!("tag-delete-{tag_id}"),
                                "删除标签",
                                "删除",
                                true,
                                t,
                                accent,
                                dark,
                            )
                            .help("删除标签")
                            .on_press(
                                move |s: &mut AppState, _tx: &mut Tx| s.request_delete_tag(tag_id),
                            ),
                        );
                    content = content.child(row_el);
                }
            }
        }
    }

    panel.child(
        col()
            .key("tag-manager-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(content),
    )
}

fn open_tag_context_menu(
    s: &AppState,
    tag: &frameshelf_core::models::Tag,
    press: PointerPress,
    tx: &mut Tx,
) {
    let mut menu = PopupMenu::new().item(PopupItem::new("rename", "重命名标签"));
    let targets = s.tag_move_targets(tag);
    if !targets.is_empty() {
        menu = menu.separator();
        for (index, target) in targets.iter().enumerate() {
            menu = menu.item(PopupItem::new(
                format!("move-{index}"),
                format!("移到：{}", target.name),
            ));
        }
    }
    menu = menu.separator();
    menu = menu.item(PopupItem::new("delete", "删除标签").destructive(true));
    let tag_id = tag.id;
    let targets_for_pick: Vec<(String, Option<i64>, String)> = targets
        .into_iter()
        .enumerate()
        .map(|(index, target)| (format!("move-{index}"), target.group_id, target.name))
        .collect();
    tx.popup_menu(
        menu,
        press,
        move |s: &mut AppState, picked, _| match picked {
            Some("rename") => s.start_rename_tag_dialog(tag_id),
            Some("delete") => s.request_delete_tag(tag_id),
            Some(id) => {
                if let Some((_, group_id, _)) =
                    targets_for_pick.iter().find(|(pick, _, _)| pick == id)
                {
                    s.move_tag_to_group(tag_id, *group_id);
                }
            }
            None => {}
        },
    );
}

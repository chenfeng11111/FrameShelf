//! Center column: browse toolbar, filters, virtualized thumbnail grid and drop zone.

use std::borrow::Cow;
use std::rc::Rc;

use frameshelf_core::models::{MediaSortField, TagMatchMode};
use rune::tok::{Theme, radius, type_};
use rune::{
    Color, Cursor, El, GrowthSpec, Key, KeyEvent, PointerPress, PopupMenu, ScrollPos, ScrollSpec,
    SurfaceFit, Tx, WheelEvent, col, el, row, text, text_input,
};

use crate::app_state::{AppState, RatingFilter};
use crate::components;
use crate::layout;

pub fn build_center(s: &AppState, width: f32, t: Theme, accent: Color, dark: bool) -> El {
    let body = if !s.has_library() {
        build_empty_state(s, t, accent, dark)
    } else {
        build_browse_body(s, width, t, accent, dark)
    };

    col()
        .key("pane-center")
        .role("region")
        .label("浏览区")
        .w(width)
        .h_full()
        .min_h(0.0)
        .min_w(layout::MIN_CENTER_PX)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .radius(radius::SM)
        .padding(8.0)
        .gap(6.0)
        .focusable(true)
        .on_key(|s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| s.handle_browse_key(ev, tx))
        .child(body)
}

fn build_empty_state(s: &AppState, t: Theme, accent: Color, dark: bool) -> El {
    let _ = dark;
    let mut col_el = col()
        .key("browse-empty")
        .w_full()
        .grow(1.0)
        .center()
        .gap(12.0)
        .child(
            text("尚未打开资源库")
                .key("empty-title")
                .font(type_::TITLE)
                .color(t.text),
        )
        .child(
            text("新建一个资源库，或打开已有资源库开始整理媒体。")
                .font(type_::BODY)
                .color(t.text_secondary)
                .wrap(),
        )
        .child(
            row()
                .gap(8.0)
                .child(
                    components::button(
                        "empty-new-library",
                        "新建资源库",
                        "新建资源库",
                        true,
                        true,
                        t,
                        accent,
                    )
                    .on_press(|s: &mut AppState, _tx: &mut Tx| s.open_new_library_dialog()),
                )
                .child(
                    components::button(
                        "empty-open-library",
                        "打开资源库",
                        "打开资源库",
                        false,
                        true,
                        t,
                        accent,
                    )
                    .on_press(|_s: &mut AppState, tx: &mut Tx| {
                        tx.open_folder(
                            rune::FileDialogOptions {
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
                ),
        );
    if !s.settings.recent_libraries.is_empty() {
        col_el = col_el.child(
            text(format!(
                "最近：{}",
                s.settings
                    .recent_libraries
                    .iter()
                    .take(3)
                    .map(|item| item.name.clone())
                    .collect::<Vec<_>>()
                    .join("、")
            ))
            .font(type_::LABEL)
            .color(t.text_secondary),
        );
    }
    col_el
}

fn build_browse_body(s: &AppState, width: f32, t: Theme, accent: Color, dark: bool) -> El {
    let _ = width;
    let cols = s.browse.items_per_row.max(1);
    let mut body = col()
        .key("browse-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .child(build_toolbar(s, t, accent, dark))
        .child(build_filter_chips(s, t, accent));

    if let Some(rename) = &s.browse.rename {
        let caption = if rename.is_batch {
            format!("批量重命名 {} 个文件：", rename.target_ids.len())
        } else {
            "重命名：".to_string()
        };
        let input = text_input(&rename.edit, type_::BODY)
            .key("browse-rename-input")
            .label("新名称")
            .single_line()
            .autofocus()
            .w(280.0)
            .h(28.0)
            .px(8.0)
            .radius(radius::SM)
            .fill(t.bg)
            .border(1.0, accent)
            .focus_border(accent)
            .color(t.text)
            .on_edit(|s: &mut AppState| {
                &mut s.browse.rename.as_mut().expect("rename dialog open").edit
            })
            .on_submit(|s: &mut AppState, tx: &mut Tx| s.commit_rename(tx))
            .on_key_preview(|s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| {
                if ev.key == Key::Escape {
                    s.cancel_rename(tx);
                    true
                } else {
                    false
                }
            });
        let mut bar = row()
            .key("browse-rename-bar")
            .w_full()
            .h(36.0)
            .px(8.0)
            .gap(8.0)
            .items_center()
            .fill(t.card)
            .radius(radius::SM)
            .border(1.0, t.card_border)
            .child(text(caption).font(type_::LABEL).color(accent))
            .child(input)
            .child(
                text("Enter 提交 · Esc 取消")
                    .font(type_::LABEL)
                    .color(t.text_secondary),
            );
        if let Some(error) = &rename.error_text {
            bar = bar.child(
                text(error.clone())
                    .key("browse-rename-error")
                    .font(type_::LABEL)
                    .color(crate::theme::danger(dark))
                    .truncate(),
            );
        }
        body = body.child(bar);
    }

    // Drop zone wraps the grid/empty state; transparent background gives it hit area.
    let content = if s.browse.is_loading && s.browse.items.is_empty() {
        col().w_full().grow(1.0).center().child(
            text("加载中…")
                .key("browse-loading")
                .font(type_::BODY)
                .color(t.text_secondary),
        )
    } else if s.browse.items.is_empty() {
        build_empty_result(s, t, accent)
    } else {
        build_grid(s, cols, t, accent, dark)
    };

    let drop_zone = col()
        .key("drop-zone")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(t.bg)
        .on_drop_files(|s: &mut AppState, files, tx| s.handle_drop_files(files, tx))
        .accepts_drag(|s: &AppState, paths| s.accepts_drop(paths))
        .on_drop_hover(|s: &mut AppState, over, tx| s.on_drop_hover(over, tx))
        .on_drop_rejected_hover(|s: &mut AppState, over, tx| s.on_drop_rejected(over, tx))
        .child(content);

    let mut drop_zone = drop_zone;
    if s.browse.drop_over {
        drop_zone = drop_zone.child(
            col()
                .key("drop-overlay")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .center()
                .gap(6.0)
                .radius(radius::SM)
                .fill(accent.alpha(0.20))
                .border(2.0, accent)
                .child(text("松开以导入").font(type_::TITLE).color(t.text))
                .child(
                    text(format!(
                        "默认目标：{} · 松开后在导入窗口选择方式",
                        s.drop_target_label()
                    ))
                    .font(type_::LABEL)
                    .color(t.text_secondary),
                ),
        );
    } else if s.browse.drop_rejected {
        drop_zone = drop_zone.child(
            col()
                .key("drop-rejected-overlay")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .center()
                .gap(6.0)
                .radius(radius::SM)
                .fill(crate::theme::danger(dark).alpha(0.16))
                .border(2.0, crate::theme::danger(dark))
                .child(
                    text("不支持的投放内容")
                        .font(type_::TITLE)
                        .color(crate::theme::danger(dark)),
                ),
        );
    }

    body = body.child(drop_zone);
    body
}

fn build_toolbar(s: &AppState, t: Theme, accent: Color, dark: bool) -> El {
    let _ = dark;
    let search = text_input(&s.browse.search_edit, type_::BODY)
        .key("search-input")
        .role("searchbox")
        .label("搜索媒体")
        .placeholder("搜索文件名（支持中文）", t.text_secondary)
        .single_line()
        .w(210.0)
        .h(28.0)
        .px(8.0)
        .radius(radius::SM)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .focus_border(accent)
        .color(t.text)
        .on_edit(|s: &mut AppState| &mut s.browse.search_edit)
        .on_input_change(|s: &mut AppState, tx: &mut Tx| {
            let clock = tx.clock();
            s.on_search_changed(clock, tx);
        })
        .on_submit(|s: &mut AppState, _tx: &mut Tx| s.submit_search());

    let sort_labels = sort_options();
    let sort_combo = el()
        .key("browse-sort")
        .role("combobox")
        .label("排序字段")
        .focusable(true)
        .cursor(Cursor::Pointer)
        .h(28.0)
        .px(8.0)
        .center()
        .radius(radius::SM)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .on_press(move |s: &mut AppState, tx: &mut Tx| {
            let entries: Vec<(String, String)> = sort_options()
                .into_iter()
                .map(|(field, label)| (field.as_str().to_string(), label.to_string()))
                .collect();
            let selected = s.browse.sort_field.as_str();
            tx.popup_menu(
                PopupMenu::picker(entries, selected),
                "browse-sort",
                |s: &mut AppState, picked, tx| {
                    if let Some(id) = picked
                        && let Ok(field) = id.parse::<MediaSortField>()
                    {
                        s.set_sort_field(field);
                        tx.focus("pane-center", true);
                    }
                },
            );
        })
        .child(
            text(format!(
                "{} ▾",
                sort_labels
                    .iter()
                    .find(|(field, _)| *field == s.browse.sort_field)
                    .map(|(_, label)| *label)
                    .unwrap_or("文件名")
            ))
            .font(type_::LABEL)
            .color(t.text),
        );

    let dir_button = components::button(
        "browse-sort-dir",
        "切换升序降序",
        if s.browse.sort_descending {
            "↓ 降序"
        } else {
            "↑ 升序"
        },
        false,
        !s.is_random_sort(),
        t,
        accent,
    )
    .on_press(|s: &mut AppState, _tx: &mut Tx| {
        let next = !s.browse.sort_descending;
        s.set_sort_descending(next);
    });

    let shuffle = components::button(
        "browse-shuffle",
        "随机排序（换一个种子）",
        "随机",
        s.is_random_sort(),
        true,
        t,
        accent,
    )
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.shuffle_random());

    let rating_filter = RatingFilter::OPTIONS[s.browse.rating_filter.index()];
    let rating_combo = el()
        .key("browse-rating-filter")
        .role("combobox")
        .label("评分筛选")
        .focusable(true)
        .cursor(Cursor::Pointer)
        .h(28.0)
        .px(8.0)
        .center()
        .radius(radius::SM)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .on_press(|s: &mut AppState, tx: &mut Tx| {
            let entries: Vec<(String, String)> = RatingFilter::OPTIONS
                .iter()
                .enumerate()
                .map(|(index, filter)| (index.to_string(), filter.label().to_string()))
                .collect();
            let selected = s.browse.rating_filter.index().to_string();
            tx.popup_menu(
                PopupMenu::picker(entries, &selected),
                "browse-rating-filter",
                |s: &mut AppState, picked, tx| {
                    if let Some(id) = picked
                        && let Ok(index) = id.parse::<usize>()
                        && let Some(filter) = RatingFilter::OPTIONS.get(index)
                    {
                        s.set_rating_filter(*filter);
                        tx.focus("pane-center", true);
                    }
                },
            );
        })
        .child(
            text(format!("评分：{} ▾", rating_filter.label()))
                .font(type_::LABEL)
                .color(t.text),
        );

    let match_combo = el()
        .key("browse-tag-match")
        .role("combobox")
        .label("标签匹配方式")
        .focusable(true)
        .cursor(Cursor::Pointer)
        .h(28.0)
        .px(8.0)
        .center()
        .radius(radius::SM)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .on_press(|s: &mut AppState, tx: &mut Tx| {
            let entries = vec![
                ("all".to_string(), "同时满足所选标签".to_string()),
                ("any".to_string(), "满足任一标签".to_string()),
            ];
            let selected = s.browse.tag_match.as_str();
            tx.popup_menu(
                PopupMenu::picker(entries, selected),
                "browse-tag-match",
                |s: &mut AppState, picked, tx| {
                    let mode = match picked {
                        Some("any") => TagMatchMode::Any,
                        Some("all") => TagMatchMode::All,
                        _ => return,
                    };
                    s.set_tag_match(mode);
                    tx.focus("pane-center", true);
                },
            );
        })
        .child(
            text(format!(
                "标签：{} ▾",
                match s.browse.tag_match {
                    TagMatchMode::All => "全部",
                    TagMatchMode::Any => "任一",
                }
            ))
            .font(type_::LABEL)
            .color(t.text),
        );

    let cols = s.browse.items_per_row;
    let zoom_slider = el()
        .key("browse-zoom")
        .role("slider")
        .label("每行显示数量")
        .focusable(true)
        .w(90.0)
        .h(24.0)
        .range_value(cols as f64, 2.0, 10.0)
        .range_step(1.0)
        .on_step(|s: &mut AppState, delta: i32, tx: &mut Tx| {
            let next = (s.browse.items_per_row as i32 + delta).clamp(2, 10) as usize;
            s.set_items_per_row_anchored(next, tx);
        })
        .child(
            el().w(90.0).h(8.0).radius(4.0).fill(t.control_track).child(
                el().w(90.0 * (cols as f32 - 2.0) / 8.0)
                    .h(8.0)
                    .radius(4.0)
                    .fill(accent),
            ),
        );

    row()
        .key("browse-toolbar")
        .w_full()
        .min_h(32.0)
        .flex_wrap()
        .gap(6.0)
        .items_center()
        .child(search)
        .child(sort_combo)
        .child(dir_button)
        .child(shuffle)
        .child(rating_combo)
        .child(match_combo)
        .child(zoom_slider)
        .child(
            components::button(
                "browse-clear-filters",
                "清除筛选",
                "清除筛选",
                false,
                s.has_filters(),
                t,
                accent,
            )
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.clear_filters()),
        )
        .child(el().grow(1.0))
        .child(
            text(format!(
                "{} · 每行 {} 个 · 已选 {}",
                s.result_count_text(),
                cols,
                s.browse.selection.selected_count()
            ))
            .key("browse-result-count")
            .font(type_::LABEL)
            .color(t.text_secondary),
        )
}

fn sort_options() -> Vec<(MediaSortField, &'static str)> {
    vec![
        (MediaSortField::FileName, "文件名"),
        (MediaSortField::Size, "大小"),
        (MediaSortField::Duration, "时长"),
        (MediaSortField::LastWriteTime, "修改时间"),
        (MediaSortField::Rating, "评分"),
        (MediaSortField::ImportedAt, "导入时间"),
        (MediaSortField::Random, "随机"),
    ]
}

fn build_filter_chips(s: &AppState, t: Theme, accent: Color) -> El {
    if s.catalog.tags.is_empty() {
        return row().w_full().h(0.0);
    }
    row()
        .key("browse-filter-tags")
        .w_full()
        .flex_wrap()
        .gap(6.0)
        .children(s.catalog.tags.iter().map(|tag| {
            let tag_id = tag.id;
            let checked = s.browse.checked_tag_ids.contains_key(&tag_id);
            components::checkbox(
                format!("filter-tag-{tag_id}"),
                format!("按标签筛选 {}", tag.name),
                format!("{} ({})", tag.name, tag.media_count),
                checked,
                t,
                accent,
            )
            .h(22.0)
            .on_press(move |s: &mut AppState, _tx: &mut Tx| s.toggle_filter_tag(tag_id))
        }))
}

fn build_empty_result(s: &AppState, t: Theme, accent: Color) -> El {
    let mut empty = col()
        .key("browse-empty-result")
        .w_full()
        .grow(1.0)
        .center()
        .gap(8.0)
        .child(
            text(s.empty_message())
                .key("browse-empty-text")
                .font(type_::BODY)
                .color(t.text_secondary),
        );
    if s.has_filters() {
        empty = empty.child(
            components::button(
                "browse-empty-clear",
                "清除筛选",
                "清除筛选",
                false,
                true,
                t,
                accent,
            )
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.clear_filters()),
        );
    }
    empty
}

fn build_grid(s: &AppState, cols: usize, t: Theme, accent: Color, dark: bool) -> El {
    let center_width = s.layout_probe.center_width.get();
    let metrics = layout::card_metrics(center_width, cols);
    let rows = layout::grid_rows(s.browse.items.len(), cols);
    let pitch = metrics.row_pitch;

    let row_list = col()
        .key("browse-grid-rows")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            rows,
            pitch,
            |s: &AppState, row| Cow::Owned(format!("grid-row-{}-{row}", s.browse.items_per_row)),
            move |s: &AppState, row| build_grid_row(s, row, metrics, dark, t, accent),
        )
        .virtual_rows_version(cols as u64)
        .virtual_overscan(0.5, 0.25)
        .on_visible_rows(|s: &mut AppState, range: std::ops::Range<usize>| {
            s.on_visible_rows(range);
            false
        });

    let scroll_probe = Rc::clone(&s.scroll_probe);
    col()
        .key("browse-grid-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .on_scroll_offset(move |pos: ScrollPos| {
            scroll_probe.y.set(pos.offset[1] as f64);
            scroll_probe.max_y.set(pos.max[1] as f64);
            scroll_probe.viewport_h.set(pos.viewport[1]);
        })
        .on_wheel(|s: &mut AppState, ev: WheelEvent, tx: &mut Tx| {
            if ev.mods.ctrl || ev.mods.cmd {
                let current = s.browse.items_per_row as i32;
                let next = if ev.dy < 0.0 {
                    current - 1
                } else if ev.dy > 0.0 {
                    current + 1
                } else {
                    current
                };
                let next = next.clamp(2, 10) as usize;
                s.set_items_per_row_anchored(next, tx);
                true
            } else {
                s.browse_wheel_scroll(&ev, tx);
                true
            }
        })
        .child(row_list)
}

fn build_grid_row(
    s: &AppState,
    row_idx: usize,
    metrics: layout::CardMetrics,
    dark: bool,
    t: Theme,
    accent: Color,
) -> El {
    let cols = s.browse.items_per_row.max(1);
    let start = row_idx * cols;
    let mut cards = Vec::with_capacity(cols);
    for offset in 0..cols {
        let index = start + offset;
        if let Some(item) = s.browse.items.get(index) {
            cards.push(build_card(s, item, metrics, dark, t, accent));
        } else {
            cards.push(el().w_full().h(metrics.card_height));
        }
    }
    el().w_full()
        .h(metrics.row_pitch)
        .pb(layout::GRID_GAP)
        .equal_columns(cols)
        .gap(layout::GRID_GAP)
        .children(cards)
}

fn build_card(
    s: &AppState,
    item: &crate::app_state::BrowseItem,
    metrics: layout::CardMetrics,
    dark: bool,
    t: Theme,
    accent: Color,
) -> El {
    let id = item.record.id;
    let selected = s.browse.selection.selected.contains(&id);
    let primary = s.browse.selection.primary == Some(id);
    let name = item.record.file_name.clone();

    let thumb_el = if item.is_missing {
        col()
            .key(format!("thumb-{id}"))
            .w_full()
            .h(metrics.thumb_height)
            .radius(radius::SM)
            .fill(crate::theme::missing_fill(dark))
            .border(1.0, crate::theme::missing_border(dark))
            .center()
            .gap(2.0)
            .child(
                text("✕")
                    .font(type_::TITLE)
                    .color(crate::theme::missing_border(dark)),
            )
            .child(
                text("原文件丢失")
                    .font(type_::LABEL)
                    .color(crate::theme::missing_border(dark)),
            )
    } else if let Some(pixels) = s.thumbs.get(id) {
        el().key(format!("thumb-{id}"))
            .w_full()
            .h(metrics.thumb_height)
            .radius(radius::SM)
            .pixels_fit(pixels, SurfaceFit::Fill)
    } else if s.thumbs.is_failed(id) {
        el().key(format!("thumb-{id}"))
            .w_full()
            .h(metrics.thumb_height)
            .radius(radius::SM)
            .fill(t.control_track)
            .center()
            .child(text("无法预览").font(type_::LABEL).color(t.text_secondary))
    } else {
        el().key(format!("thumb-{id}"))
            .w_full()
            .h(metrics.thumb_height)
            .radius(radius::SM)
            .fill(t.control_track)
            .center()
            .child(text("加载中…").font(type_::LABEL).color(t.text_secondary))
    };

    let second_line = format!(
        "{} · {}{}{}",
        if item.record.kind == frameshelf_core::models::MediaKind::Video {
            "视频"
        } else {
            "图片"
        },
        frameshelf_core::rules::format::format_size(item.record.size_bytes),
        if item.record.rating > 0 {
            format!(" · {}★", item.record.rating)
        } else {
            String::new()
        },
        if item.tags.is_empty() {
            String::new()
        } else {
            format!(
                " · {}",
                item.tags
                    .iter()
                    .map(|tag| tag.name.as_str())
                    .collect::<Vec<_>>()
                    .join(",")
            )
        }
    );

    let border_color = if selected {
        accent
    } else if item.is_missing {
        crate::theme::missing_border(dark)
    } else {
        t.card_border
    };

    let card = col()
        .key(format!("card-{id}"))
        .role("option")
        .label(name.clone())
        .checked(selected)
        .w_full()
        .h(metrics.card_height)
        .gap(2.0)
        .radius(radius::SM)
        .fill(if item.is_missing {
            crate::theme::missing_fill(dark)
        } else if selected {
            accent.alpha(0.14)
        } else {
            t.card
        })
        .border(if primary && selected { 2.0 } else { 1.0 }, border_color)
        .cursor(Cursor::Pointer)
        .child(thumb_el)
        .child(
            col()
                .w_full()
                .h(layout::CARD_TEXT_H)
                .px(4.0)
                .gap(1.0)
                .justify_center()
                .child(
                    text(name)
                        .key(format!("card-label-{id}"))
                        .font(type_::LABEL)
                        .color(if selected { accent } else { t.text })
                        .truncate(),
                )
                .child(
                    text(second_line)
                        .font(type_::LABEL)
                        .color(t.text_secondary)
                        .truncate(),
                ),
        )
        .on_press(move |s: &mut AppState, tx: &mut Tx| {
            let mods = tx.mods();
            let ctrl = mods.ctrl || mods.cmd;
            s.click_item(id, ctrl, mods.shift);
            tx.focus("pane-center", true);
        })
        .on_double_press(move |s: &mut AppState, tx: &mut Tx| s.open_item_external(id, tx))
        .on_secondary_press(move |s: &mut AppState, press: PointerPress, tx: &mut Tx| {
            if !s.browse.selection.selected.contains(&id) {
                s.select_single(id);
            }
            s.open_card_menu(id, press, tx);
        });

    let _ = colors_marker(t, accent, dark);
    card
}

fn colors_marker(t: Theme, accent: Color, dark: bool) -> (Theme, Color, bool) {
    (t, accent, dark)
}

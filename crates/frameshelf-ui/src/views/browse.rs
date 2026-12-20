//! Center column: browse toolbar, filters, virtualized thumbnail grid and drop zone.

use std::borrow::Cow;
use std::rc::Rc;

use frameshelf_core::models::{MediaSortField, TagMatchMode};
use rune::tok::{Theme, radius, type_};
use rune::{
    Align, Color, Cursor, El, GrowthSpec, Key, KeyEvent, PointerPress, PopupMenu, ScrollPos,
    ScrollSpec, SurfaceFit, Tx, WheelEvent, col, el, row, text, text_input,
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
        .radius(radius::MD)
        .padding(8.0)
        .gap(8.0)
        .focusable(true)
        .on_key(|s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| s.handle_browse_key(ev, tx))
        .child(body)
}

fn build_empty_state(s: &AppState, t: Theme, accent: Color, dark: bool) -> El {
    let col_el = col()
        .key("browse-empty")
        .w_full()
        .grow(1.0)
        .center()
        .gap(0.0)
        .child(
            text("尚未打开资源库。")
                .key("empty-title")
                .font(type_::BODY)
                .color(t.text_secondary),
        )
        .child(
            row()
                .gap(8.0)
                .mt(14.0)
                .child(
                    components::button(
                        "empty-new-library",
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
    let _ = (s, dark);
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
        .child(build_toolbar(s, t, accent, dark));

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
            .align_y(Align::Center)
            .autofocus()
            .w(280.0)
            .h(28.0)
            .px(8.0)
            .radius(radius::SM)
            .fill(t.bg)
            .border(1.0, accent)
            .focus_border(crate::theme::focus(dark))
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
        build_empty_result(s, t, accent, dark)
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
                .radius(radius::MD)
                .fill(accent.alpha(0.18))
                .border(2.0, accent)
                .child(text("松开以导入").font(type_::TITLE).color(t.text))
                .child(
                    text(format!(
                        "默认目标：{} · 松开后在导入窗口选择方式",
                        s.drop_target_label()
                    ))
                    .font(type_::LABEL)
                    .color(t.text),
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
                .radius(radius::MD)
                .fill(crate::theme::danger_bg(dark))
                .border(2.0, crate::theme::danger_border(dark))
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
        .label("搜索文件名")
        .placeholder("搜索文件名", t.text_secondary)
        .single_line()
        .align_y(Align::Center)
        .w(210.0)
        .h(28.0)
        .px(8.0)
        .radius(radius::SM)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .focus_border(crate::theme::focus(dark))
        .color(t.text)
        .help("按文件名搜索")
        .on_edit(|s: &mut AppState| &mut s.browse.search_edit)
        .on_input_change(|s: &mut AppState, tx: &mut Tx| {
            let clock = tx.clock();
            s.on_search_changed(clock, tx);
        })
        .on_submit(|s: &mut AppState, _tx: &mut Tx| s.submit_search());

    let sort_label = sort_display_label(s.browse.sort_field, s.browse.sort_descending);
    let sort_combo = el()
        .key("browse-sort")
        .role("combobox")
        .label("排序方式")
        .focusable(true)
        .cursor(Cursor::Pointer)
        .w(176.0)
        .h(28.0)
        .px(8.0)
        .gap(4.0)
        .justify_between()
        .items_center()
        .radius(radius::SM)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .hover(t.hover)
        .press(t.press)
        .help("排序方式（含升序/降序）；选择“随机”会重新打乱顺序")
        .on_press(move |s: &mut AppState, tx: &mut Tx| {
            let entries = sort_entries();
            let selected = sort_choice_id(s.browse.sort_field, s.browse.sort_descending);
            tx.popup_menu(
                PopupMenu::picker(entries, &selected),
                "browse-sort",
                |s: &mut AppState, picked, tx| {
                    if let Some(id) = picked
                        && let Some((field, descending)) = parse_sort_choice(&id)
                    {
                        s.set_sort(field, descending);
                        tx.focus("pane-center", false);
                    }
                },
            );
        })
        .child(
            text(format!("排序：{sort_label}"))
                .font(type_::LABEL)
                .color(t.text)
                .truncate(),
        )
        .child(
            text("▾")
                .font(crate::theme::CAPTION)
                .color(t.text_secondary),
        );

    let rating_filter = RatingFilter::OPTIONS[s.browse.rating_filter.index()];
    let rating_combo = el()
        .key("browse-rating-filter")
        .role("combobox")
        .label("评分筛选")
        .focusable(true)
        .cursor(Cursor::Pointer)
        .w(156.0)
        .h(28.0)
        .px(8.0)
        .gap(4.0)
        .justify_between()
        .items_center()
        .radius(radius::SM)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .hover(t.hover)
        .press(t.press)
        .help("评分筛选")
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
                        tx.focus("pane-center", false);
                    }
                },
            );
        })
        .child(
            text(format!("评分：{}", rating_filter.label()))
                .font(type_::LABEL)
                .color(t.text)
                .truncate(),
        )
        .child(
            text("▾")
                .font(crate::theme::CAPTION)
                .color(t.text_secondary),
        );

    let checked_tag_count = s.browse.checked_tag_ids.len();
    let tag_filter_caption = if checked_tag_count == 0 {
        "标签筛选".to_string()
    } else {
        format!("标签筛选（{checked_tag_count}）")
    };
    let tag_filter_active = s.browse.tag_filter_open || checked_tag_count > 0;
    let tag_filter_button = el()
        .key("browse-tag-filter")
        .role("button")
        .label("按标签筛选")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(28.0)
        .px(12.0)
        .center()
        .radius(radius::SM)
        .fill(if tag_filter_active {
            accent.alpha(0.16)
        } else {
            t.card
        })
        .border(
            1.0,
            if tag_filter_active {
                accent
            } else {
                t.card_border
            },
        )
        .hover(t.hover)
        .press(t.press)
        .shadow(1.0, 1.5, t.shadow_soft)
        .help("按标签筛选")
        .on_layout(|s: &mut AppState, rect: [f32; 4]| {
            s.layout_probe.tag_filter_rect.set(rect);
        })
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.toggle_tag_filter_popup())
        .child(
            text(format!("{tag_filter_caption} ▾"))
                .font(type_::LABEL)
                .color(t.text),
        );

    let mut toolbar = row()
        .key("browse-toolbar")
        .w_full()
        .min_h(32.0)
        .flex_wrap()
        .gap(6.0)
        .items_center()
        .child(search)
        .child(sort_combo)
        .child(rating_combo)
        .child(tag_filter_button);
    if s.has_filters() {
        toolbar = toolbar.child(
            components::button(
                "browse-clear-filters",
                "清除筛选",
                "清除筛选",
                false,
                true,
                t,
                accent,
            )
            .help("清除搜索、评分、标签和文件夹筛选")
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.clear_filters()),
        );
    }
    toolbar.child(
        text(format!(
            "{} · 已选 {}",
            s.result_count_text(),
            s.browse.selection.selected_count()
        ))
        .key("browse-result-count")
        .font(type_::LABEL)
        .color(crate::theme::muted(dark)),
    )
}

fn sort_field_label(field: MediaSortField) -> &'static str {
    match field {
        MediaSortField::FileName => "文件名",
        MediaSortField::Size => "大小",
        MediaSortField::Duration => "时长",
        MediaSortField::LastWriteTime => "修改时间",
        MediaSortField::Rating => "评分",
        MediaSortField::ImportedAt => "导入时间",
        MediaSortField::Random => "随机",
    }
}

fn sort_options() -> Vec<(MediaSortField, &'static str)> {
    [
        MediaSortField::FileName,
        MediaSortField::Size,
        MediaSortField::Duration,
        MediaSortField::LastWriteTime,
        MediaSortField::Rating,
        MediaSortField::ImportedAt,
        MediaSortField::Random,
    ]
    .into_iter()
    .map(|field| (field, sort_field_label(field)))
    .collect()
}

fn sort_display_label(field: MediaSortField, descending: bool) -> String {
    if field == MediaSortField::Random {
        "随机".to_string()
    } else {
        format!(
            "{}（{}）",
            sort_field_label(field),
            if descending { "降序" } else { "升序" }
        )
    }
}

fn sort_choice_id(field: MediaSortField, descending: bool) -> String {
    if field == MediaSortField::Random {
        "random".to_string()
    } else {
        format!(
            "{}:{}",
            field.as_str(),
            if descending { "desc" } else { "asc" }
        )
    }
}

fn parse_sort_choice(id: &str) -> Option<(MediaSortField, bool)> {
    if id == "random" {
        return Some((MediaSortField::Random, false));
    }
    let (field, direction) = id.split_once(':')?;
    let field = field.parse::<MediaSortField>().ok()?;
    match direction {
        "asc" => Some((field, false)),
        "desc" => Some((field, true)),
        _ => None,
    }
}

fn sort_entries() -> Vec<(String, String)> {
    let mut entries = Vec::new();
    for (field, label) in sort_options() {
        if field == MediaSortField::Random {
            entries.push(("random".to_string(), "随机".to_string()));
        } else {
            entries.push((sort_choice_id(field, false), format!("{label}（升序）")));
            entries.push((sort_choice_id(field, true), format!("{label}（降序）")));
        }
    }
    entries
}

fn tag_match_option(
    key: &'static str,
    label: &'static str,
    caption: &str,
    checked: bool,
    t: Theme,
    accent: Color,
    handler: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    el().key(key)
        .role("radio")
        .label(label)
        .checked(checked)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(24.0)
        .px(2.0)
        .gap(6.0)
        .items_center()
        .radius(radius::SM)
        .hover(t.hover)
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
        .child(text(caption.to_string()).font(type_::LABEL).color(t.text))
}

/// Dropdown panel for tag filtering: multi-select tag list plus AND / OR matching mode.
pub fn build_tag_filter_popup(
    s: &AppState,
    win_w: f32,
    win_h: f32,
    t: Theme,
    accent: Color,
    dark: bool,
) -> Option<El> {
    if !s.browse.tag_filter_open || !s.has_library() {
        return None;
    }
    let rect = s.layout_probe.tag_filter_rect.get();
    let popup_w = 260.0_f32;
    let popup_h = 330.0_f32;
    let x = rect[0].min((win_w - popup_w - 8.0).max(8.0)).max(8.0);
    let below = rect[1] + rect[3] + 4.0;
    let y = if below + popup_h + 8.0 <= win_h {
        below
    } else {
        (rect[1] - popup_h - 4.0).max(8.0)
    };

    let backdrop = el()
        .key("tag-filter-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(t.bg.alpha(0.001))
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.close_tag_filter_popup());

    let mut list = col().key("tag-filter-list").w_full().gap(1.0);
    if s.catalog.tags.is_empty() {
        list = list.child(
            text("还没有标签，请先在标签管理中添加。")
                .key("tag-filter-empty")
                .font(crate::theme::CAPTION)
                .color(crate::theme::muted(dark))
                .wrap(),
        );
    } else {
        for tag in &s.catalog.tags {
            let tag_id = tag.id;
            let checked = s.browse.checked_tag_ids.contains_key(&tag_id);
            list = list.child(
                components::checkbox(
                    format!("filter-tag-{tag_id}"),
                    format!("按标签筛选 {}", tag.name),
                    format!("{}（{}）", tag.name, tag.media_count),
                    checked,
                    t,
                    accent,
                )
                .w_full()
                .h(26.0)
                .px(4.0)
                .radius(radius::SM)
                .on_press(move |s: &mut AppState, _tx: &mut Tx| s.toggle_filter_tag(tag_id)),
            );
        }
    }

    let panel = col()
        .key("tag-filter-popup")
        .role("dialog")
        .label("选择标签")
        .pin(Some(x), Some(y), None, None)
        .w(popup_w)
        .padding(10.0)
        .gap(6.0)
        .radius(radius::MD)
        .fill(t.card)
        .border(1.0, t.card_border)
        .shadow(8.0, 24.0, t.shadow)
        .child(components::section_heading("选择标签", t))
        .child(
            col()
                .key("tag-filter-scroll")
                .w_full()
                .max_h(220.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(list),
        )
        .child(components::divider(t))
        .child(
            row()
                .w_full()
                .gap(4.0)
                .items_center()
                .mb(2.0)
                .child(components::section_heading("匹配方式", t).grow(1.0))
                .child(
                    text(match s.browse.tag_match {
                        TagMatchMode::All => "且",
                        TagMatchMode::Any => "或",
                    })
                    .font(crate::theme::CAPTION_MEDIUM)
                    .color(accent),
                ),
        )
        .child(tag_match_option(
            "browse-tag-match-all",
            "同时满足所选标签（且）",
            "同时满足所选标签（且）",
            s.browse.tag_match == TagMatchMode::All,
            t,
            accent,
            |s: &mut AppState, _tx: &mut Tx| s.set_tag_match(TagMatchMode::All),
        ))
        .child(tag_match_option(
            "browse-tag-match-any",
            "满足任一标签（或）",
            "满足任一标签（或）",
            s.browse.tag_match == TagMatchMode::Any,
            t,
            accent,
            |s: &mut AppState, _tx: &mut Tx| s.set_tag_match(TagMatchMode::Any),
        ));

    Some(
        col()
            .key("tag-filter-layer")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .child(backdrop)
            .child(panel),
    )
}

fn build_empty_result(s: &AppState, t: Theme, accent: Color, dark: bool) -> El {
    let empty = col()
        .key("browse-empty-result")
        .w_full()
        .grow(1.0)
        .center()
        .gap(6.0)
        .child(
            text(s.empty_message())
                .key("browse-empty-text")
                .font(type_::TITLE)
                .color(t.text_secondary),
        )
        .child(
            text("使用工具栏的“导入…”，或把文件拖到这里。")
                .key("browse-empty-hint")
                .font(type_::LABEL)
                .color(crate::theme::muted(dark)),
        );
    let _ = accent;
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
    let name = item.record.file_name.clone();
    let extension = item
        .record
        .file_name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_uppercase())
        .unwrap_or_default();
    let is_referenced =
        item.record.location_kind == frameshelf_core::models::MediaLocationKind::Referenced;
    let kind_label = if item.record.kind == frameshelf_core::models::MediaKind::Video {
        "视频"
    } else {
        "图片"
    };
    let tile_bg = if item.is_missing {
        crate::theme::missing_fill(dark)
    } else {
        crate::theme::tile(dark)
    };
    let mut thumb_content = col()
        .key(format!("thumb-{id}"))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .radius(radius::SM)
        .clip_rounded(radius::SM)
        .fill(tile_bg);

    if item.is_missing {
        thumb_content = thumb_content.child(
            col()
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .center()
                .gap(2.0)
                .child(
                    text("✕")
                        .font(type_::TITLE)
                        .color(crate::theme::danger(dark)),
                )
                .child(
                    text("原文件丢失")
                        .font(crate::theme::MICRO_STRONG)
                        .color(crate::theme::danger(dark)),
                ),
        );
    } else if let Some(pixels) = s.thumbs.get(id) {
        thumb_content = thumb_content.child(
            el().pin(Some(3.0), Some(3.0), Some(3.0), Some(3.0))
                .pixels_fit(pixels, SurfaceFit::Fit),
        );
    } else {
        thumb_content = thumb_content.child(
            text(extension.clone())
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .center()
                .font(crate::theme::PLACEHOLDER_FONT)
                .color(crate::theme::muted(dark)),
        );
    }

    let mut top_badges = row().gap(4.0).items_center();
    if is_referenced {
        top_badges = top_badges.child(
            el().px(6.0)
                .h(16.0)
                .center()
                .radius(4.0)
                .fill(t.card.alpha(0.9))
                .border(1.0, t.card_border)
                .child(
                    text("引用")
                        .font(crate::theme::MICRO)
                        .color(t.text),
                ),
        );
    }
    if item.is_missing {
        top_badges = top_badges.child(
            el().px(6.0)
                .h(16.0)
                .center()
                .radius(4.0)
                .fill(crate::theme::danger_bg(dark))
                .border(1.0, crate::theme::danger_border(dark))
                .child(
                    text("丢失")
                        .font(crate::theme::MICRO_STRONG)
                        .color(crate::theme::danger(dark)),
                ),
        );
    }
    let overlays = col()
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .padding(6.0)
        .justify_between()
        .child(top_badges)
        .child(
            row().w_full().justify_end().child(
                el().px(6.0)
                    .h(16.0)
                    .center()
                    .radius(4.0)
                    .fill(t.card.alpha(0.9))
                    .border(1.0, t.card_border)
                    .child(
                        text(kind_label)
                            .font(crate::theme::MICRO)
                            .color(t.text),
                    ),
            ),
        );
    thumb_content = thumb_content.child(overlays);

    let border_color = if selected {
        accent
    } else if item.is_missing {
        crate::theme::danger_border(dark)
    } else {
        t.card_border
    };
    let card_bg = if item.is_missing {
        crate::theme::missing_fill(dark)
    } else if selected {
        accent.alpha(0.12)
    } else {
        t.card
    };
    let stars = if item.record.rating > 0 {
        "★".repeat(item.record.rating.clamp(0, 5) as usize)
    } else {
        String::new()
    };

    let card = col()
        .key(format!("card-{id}"))
        .role("option")
        .label(name.clone())
        .checked(selected)
        .w_full()
        .h(metrics.card_height)
        .padding(2.0)
        .gap(2.0)
        .radius(radius::MD)
        .fill(card_bg)
        .border(
            if selected && item.is_missing {
                2.0
            } else {
                1.0
            },
            border_color,
        )
        .cursor(Cursor::Pointer)
        .help(item.record.stored_path.clone())
        .child(thumb_content)
        .child(
            col()
                .w_full()
                .h(layout::CARD_TEXT_H)
                .px(5.0)
                .py(2.0)
                .gap(2.0)
                .justify_center()
                .child(
                    text(name)
                        .key(format!("card-label-{id}"))
                        .font(type_::LABEL)
                        .color(if selected { accent } else { t.text })
                        .truncate(),
                )
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .child(
                            text(frameshelf_core::rules::format::format_size(
                                item.record.size_bytes,
                            ))
                            .font(crate::theme::MICRO)
                            .color(crate::theme::muted(dark))
                            .grow(1.0),
                        )
                        .child(
                            text(stars)
                                .font(crate::theme::MICRO)
                                .color(crate::theme::star(dark)),
                        ),
                ),
        )
        .on_press(move |s: &mut AppState, tx: &mut Tx| {
            let mods = tx.mods();
            let ctrl = mods.ctrl || mods.cmd;
            s.click_item(id, ctrl, mods.shift);
            // Keep keyboard navigation on the grid without drawing the pane-wide focus ring:
            // the selected card itself carries the highlight.
            tx.focus("pane-center", false);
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

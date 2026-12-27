//! Center column: browse toolbar, filters, virtualized thumbnail grid and drop zone.

use std::borrow::Cow;
use std::rc::Rc;

use frameshelf_core::models::{MediaSortField, TagMatchMode};
use rune::tok::{Theme, radius, type_};
use rune::{
    Align, Color, Cursor, El, KeyEvent, PointerPress, PopupMenu, ScrollPos, ScrollSpec, SurfaceFit,
    Tx, WheelEvent, col, el, row, text, text_input,
};

use crate::app_state::{AppState, RatingFilter};
use crate::components;
use crate::layout;

pub fn build_center(s: &AppState, width: f32, t: Theme, accent: Color, dark: bool) -> El {
    let body = if !s.has_library() {
        build_empty_state(t, accent)
    } else {
        build_browse_body(s, t, accent, dark)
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

fn build_empty_state(t: Theme, accent: Color) -> El {
    col()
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
        )
}

fn build_browse_body(s: &AppState, t: Theme, accent: Color, dark: bool) -> El {
    let mut body = col()
        .key("browse-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .child(build_toolbar(s, t, accent, dark));

    // Drop zone wraps the grid/empty state; transparent background gives it hit area.
    let content = if s.browse.is_loading && s.browse.items.is_empty() {
        col().w_full().grow(1.0).center().child(
            text("加载中…")
                .key("browse-loading")
                .font(type_::BODY)
                .color(t.text_secondary),
        )
    } else if s.browse.items.is_empty() {
        build_empty_result(s, t, dark)
    } else {
        build_grid(s, t, accent, dark)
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
    let sort_combo = components::dropdown_trigger(
        "browse-sort",
        "combobox",
        "排序方式",
        format!("排序：{sort_label}"),
        true,
        s.browse.sort_popup_open,
        t,
        accent,
    )
    .w(176.0)
    .help("排序方式（字段与升序/降序分开选择）；选择“随机”会重新打乱顺序")
    .on_layout(|s: &mut AppState, rect: [f32; 4]| {
        s.layout_probe.sort_rect.set(rect);
    })
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.toggle_sort_popup());

    let rating_filter = RatingFilter::OPTIONS[s.browse.rating_filter.index()];
    let rating_combo = components::dropdown_trigger(
        "browse-rating-filter",
        "combobox",
        "评分筛选",
        format!("评分：{}", rating_filter.label()),
        true,
        false,
        t,
        accent,
    )
    .w(156.0)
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
    });

    let checked_tag_count = s.browse.checked_tag_ids.len();
    let tag_filter_caption = if checked_tag_count == 0 {
        "标签筛选".to_string()
    } else {
        format!("标签筛选（{checked_tag_count}）")
    };
    let tag_filter_active = s.browse.tag_filter_open || checked_tag_count > 0;
    let tag_filter_button = components::dropdown_trigger(
        "browse-tag-filter",
        "button",
        "按标签筛选",
        tag_filter_caption,
        true,
        tag_filter_active,
        t,
        accent,
    )
    .help("按标签筛选")
    .on_layout(|s: &mut AppState, rect: [f32; 4]| {
        s.layout_probe.tag_filter_rect.set(rect);
    })
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.toggle_tag_filter_popup());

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

#[allow(clippy::too_many_arguments)]
fn radio_option(
    key: impl Into<String>,
    label: impl Into<String>,
    caption: &str,
    checked: bool,
    enabled: bool,
    t: Theme,
    accent: Color,
    handler: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    let selected = checked && enabled;
    let foreground = if enabled { t.text } else { t.text_secondary };
    let mut option = el()
        .key(key.into())
        .role("radio")
        .label(label.into())
        .checked(selected)
        .focusable(enabled)
        .press_on_return()
        .cursor(if enabled {
            Cursor::Pointer
        } else {
            Cursor::Default
        })
        .w_full()
        .h(24.0)
        .px(2.0)
        .gap(6.0)
        .items_center()
        .radius(radius::SM);
    if enabled {
        option = option
            .hover(t.hover)
            .on_press(move |s: &mut AppState, tx: &mut Tx| handler(s, tx));
    } else {
        // Swallow clicks on disabled options so they do not reach the popup backdrop.
        option = option.on_press(|_s: &mut AppState, _tx: &mut Tx| {});
    }
    option
        .child(
            el().size(14.0, 14.0)
                .radius(7.0)
                .border(1.0, if selected { accent } else { t.separator })
                .fill(t.card)
                .center()
                .child(if selected {
                    el().size(7.0, 7.0).radius(3.5).fill(accent)
                } else {
                    el().size(0.0, 0.0)
                }),
        )
        .child(
            text(caption.to_string())
                .font(type_::LABEL)
                .color(foreground),
        )
}

/// Dropdown panel for sorting: sort field list plus a separate ascending/descending section.
/// The direction choices are disabled while the random sort field is selected.
pub fn build_sort_popup(
    s: &AppState,
    win_w: f32,
    win_h: f32,
    t: Theme,
    accent: Color,
    dark: bool,
) -> Option<El> {
    if !s.browse.sort_popup_open || !s.has_library() {
        return None;
    }
    let rect = s.layout_probe.sort_rect.get();
    let popup_w = 220.0_f32;
    let popup_h = 360.0_f32;
    let x = rect[0].min((win_w - popup_w - 8.0).max(8.0)).max(8.0);
    let below = rect[1] + rect[3] + 4.0;
    let y = if below + popup_h + 8.0 <= win_h {
        below
    } else {
        (rect[1] - popup_h - 4.0).max(8.0)
    };

    let backdrop = el()
        .key("sort-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(t.bg.alpha(0.001))
        .on_press(|s: &mut AppState, _tx: &mut Tx| s.close_sort_popup());

    let mut list = col().key("sort-field-list").w_full().gap(1.0);
    for (field, label) in sort_options() {
        list = list.child(radio_option(
            format!("sort-field-{}", field.as_str()),
            format!("按{label}排序"),
            label,
            s.browse.sort_field == field,
            true,
            t,
            accent,
            move |s: &mut AppState, _tx: &mut Tx| {
                let descending = if field == MediaSortField::Random {
                    false
                } else {
                    s.browse.sort_descending
                };
                s.set_sort(field, descending);
            },
        ));
    }

    let direction_enabled = s.browse.sort_field != MediaSortField::Random;
    let (direction_badge, direction_color) = if !direction_enabled {
        ("不生效", crate::theme::muted(dark))
    } else if s.browse.sort_descending {
        ("降序", accent)
    } else {
        ("升序", accent)
    };

    let mut panel = col()
        .key("sort-popup")
        .role("dialog")
        .label("排序方式")
        .pin(Some(x), Some(y), None, None)
        .w(popup_w)
        .padding(10.0)
        .gap(6.0)
        .radius(radius::MD)
        .fill(t.card)
        .border(1.0, t.card_border)
        .shadow(8.0, 24.0, t.shadow)
        .child(components::section_heading("排序字段", t))
        .child(list)
        .child(components::divider(t))
        .child(
            row()
                .w_full()
                .gap(4.0)
                .items_center()
                .mb(2.0)
                .child(components::section_heading("排序方向", t).grow(1.0))
                .child(
                    text(direction_badge)
                        .font(crate::theme::CAPTION_MEDIUM)
                        .color(direction_color),
                ),
        );
    if !direction_enabled {
        panel = panel.child(
            text("随机排序不区分升序/降序")
                .font(crate::theme::CAPTION)
                .color(crate::theme::muted(dark))
                .wrap(),
        );
    }
    panel = panel
        .child(radio_option(
            "sort-direction-asc",
            "升序",
            "升序",
            direction_enabled && !s.browse.sort_descending,
            direction_enabled,
            t,
            accent,
            |s: &mut AppState, _tx: &mut Tx| s.set_sort_descending(false),
        ))
        .child(radio_option(
            "sort-direction-desc",
            "降序",
            "降序",
            direction_enabled && s.browse.sort_descending,
            direction_enabled,
            t,
            accent,
            |s: &mut AppState, _tx: &mut Tx| s.set_sort_descending(true),
        ));

    Some(
        col()
            .key("sort-layer")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .child(backdrop)
            .child(panel),
    )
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
        .child(components::with_scrollbar(
            col()
                .key("tag-filter-scroll")
                .w_full()
                .max_h(220.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(list),
            dark,
        ))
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
        .child(radio_option(
            "browse-tag-match-all",
            "同时满足所选标签（且）",
            "同时满足所选标签（且）",
            s.browse.tag_match == TagMatchMode::All,
            true,
            t,
            accent,
            |s: &mut AppState, _tx: &mut Tx| s.set_tag_match(TagMatchMode::All),
        ))
        .child(radio_option(
            "browse-tag-match-any",
            "满足任一标签（或）",
            "满足任一标签（或）",
            s.browse.tag_match == TagMatchMode::Any,
            true,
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

fn build_empty_result(s: &AppState, t: Theme, dark: bool) -> El {
    col()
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
        )
}

fn build_grid(s: &AppState, t: Theme, accent: Color, dark: bool) -> El {
    let metrics = s.grid_metrics();
    let cols = s.grid_columns();

    let row_list = col()
        .key("browse-grid-rows")
        .w_full()
        .gap(layout::GRID_GAP)
        .on_layout(|s: &mut AppState, rect: [f32; 4]| {
            s.layout_probe.grid_width.set(rect[2]);
        })
        .virtual_grid(
            s.browse.items.len(),
            (metrics.card_width, metrics.card_height),
            |s: &AppState, index| {
                let id = s
                    .browse
                    .items
                    .get(index)
                    .map(|item| item.record.id)
                    .unwrap_or(index as i64);
                Cow::Owned(format!("card-{id}"))
            },
            move |s: &AppState, index| {
                if let Some(item) = s.browse.items.get(index) {
                    if cols == 1 {
                        build_detail_row(s, item, metrics, dark, t, accent)
                    } else {
                        build_card(s, item, metrics, dark, t, accent)
                    }
                } else {
                    el()
                }
            },
        )
        .virtual_grid_cols(cols)
        .virtual_overscan(0.5, 0.25)
        .on_visible_rows(|s: &mut AppState, range: std::ops::Range<usize>| {
            s.on_visible_rows(range);
            false
        });

    let scroll_probe = Rc::clone(&s.scroll_probe);
    components::with_scrollbar(
        col()
            .key("browse-grid-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            // 排序/重排后保持滚动条位置不变：禁用虚拟列表的行锚定，
            // 避免随重排前可见/选中项的新位置自动跳动。
            .no_scroll_anchor()
            .on_scroll_offset(move |pos: ScrollPos| {
                scroll_probe.y.set(pos.offset[1] as f64);
                scroll_probe.max_y.set(pos.max[1] as f64);
                scroll_probe.viewport_h.set(pos.viewport[1]);
            })
            .on_wheel(|s: &mut AppState, ev: WheelEvent, tx: &mut Tx| {
                if ev.mods.ctrl || ev.mods.cmd {
                    let current = s.browse.items_per_row as i32;
                    // Wheel down (negative dy) shows more cards per row; wheel up fewer.
                    let next = if ev.dy < 0.0 {
                        current + 1
                    } else if ev.dy > 0.0 {
                        current - 1
                    } else {
                        current
                    };
                    let next = next.clamp(
                        layout::MIN_ITEMS_PER_ROW as i32,
                        layout::MAX_ITEMS_PER_ROW as i32,
                    ) as usize;
                    s.set_items_per_row_anchored(next, tx);
                    true
                } else {
                    s.browse_wheel_scroll(&ev, tx);
                    true
                }
            })
            .child(row_list),
        dark,
    )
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
                .child(text("引用").font(crate::theme::MICRO).color(t.text)),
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
                    .child(text(kind_label).font(crate::theme::MICRO).color(t.text)),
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

    col()
        .key(format!("card-{id}"))
        .role("option")
        .label(name.clone())
        .checked(selected)
        .w(metrics.card_width)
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
        })
}

/// One-item-per-row mode: a horizontal details row with the thumbnail on the
/// left, size/resolution/duration beside it, and the media kind, tags and
/// rating aligned on the right.
fn build_detail_row(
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
    let kind_label = AppState::format_media_kind(item.record.kind);
    let tile_bg = if item.is_missing {
        crate::theme::missing_fill(dark)
    } else {
        crate::theme::tile(dark)
    };

    let mut thumb = el()
        .key(format!("thumb-{id}"))
        .w(layout::DETAIL_THUMB_W)
        .h(layout::DETAIL_THUMB_H)
        .radius(radius::SM)
        .clip_rounded(radius::SM)
        .fill(tile_bg);
    if item.is_missing {
        thumb = thumb.child(
            col()
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .center()
                .gap(0.0)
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
        thumb = thumb.child(
            el().pin(Some(2.0), Some(2.0), Some(2.0), Some(2.0))
                .pixels_fit(pixels, SurfaceFit::Fit),
        );
    } else {
        thumb = thumb.child(
            text(extension)
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .center()
                .font(crate::theme::CAPTION_STRONG)
                .color(crate::theme::muted(dark)),
        );
    }

    let mut badges = row().gap(4.0).items_center();
    if is_referenced {
        badges = badges.child(
            el().px(6.0)
                .h(18.0)
                .center()
                .radius(4.0)
                .fill(t.card.alpha(0.9))
                .border(1.0, t.card_border)
                .child(text("引用").font(crate::theme::MICRO).color(t.text)),
        );
    }
    if item.is_missing {
        badges = badges.child(
            el().px(6.0)
                .h(18.0)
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
    let stars = if item.record.rating > 0 {
        "★".repeat(item.record.rating.clamp(0, 5) as usize)
    } else {
        String::new()
    };

    let mut meta_parts = vec![frameshelf_core::rules::format::format_size(
        item.record.size_bytes,
    )];
    if let Some(meta) = &item.metadata {
        let resolution = frameshelf_core::rules::format::format_resolution(meta.width, meta.height);
        if resolution != "—" {
            meta_parts.push(resolution);
        }
        if item.record.kind == frameshelf_core::models::MediaKind::Video
            && let Some(duration_ms) = meta.duration_ms
        {
            meta_parts.push(frameshelf_core::rules::format::format_duration_millis(
                duration_ms,
            ));
        }
    }
    let meta_text = meta_parts.join(" · ");

    let mut right = col()
        .key(format!("detail-row-right-{id}"))
        .items_end()
        .justify_center()
        .gap(6.0)
        .max_w(300.0)
        .child(
            el().px(8.0)
                .h(20.0)
                .center()
                .radius(4.0)
                .fill(t.card.alpha(0.9))
                .border(1.0, t.card_border)
                .child(
                    text(kind_label.to_string())
                        .key(format!("card-kind-{id}"))
                        .font(crate::theme::MICRO)
                        .color(t.text),
                ),
        );
    if !item.tags.is_empty() {
        let mut tags_row = row()
            .key(format!("card-tags-{id}"))
            .flex_wrap()
            .gap(4.0)
            .justify_end();
        for tag in &item.tags {
            tags_row = tags_row.child(
                el().h(22.0)
                    .px(8.0)
                    .center()
                    .radius(radius::SM)
                    .fill(accent.alpha(0.12))
                    .border(1.0, t.card_border)
                    .child(
                        text(tag.name.clone())
                            .font(crate::theme::CAPTION_MEDIUM)
                            .color(t.text),
                    ),
            );
        }
        right = right.child(tags_row);
    }
    right = right.child(
        text(stars)
            .key(format!("card-rating-{id}"))
            .font(crate::theme::CAPTION)
            .color(crate::theme::star(dark)),
    );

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

    let info = col()
        .key(format!("detail-row-info-{id}"))
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .justify_center()
        .child(
            row()
                .w_full()
                .gap(6.0)
                .items_center()
                .child(
                    text(name.clone())
                        .key(format!("card-label-{id}"))
                        .font(type_::LABEL)
                        .color(if selected { accent } else { t.text })
                        .truncate()
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(badges),
        )
        .child(
            text(meta_text.clone())
                .key(format!("card-meta-{id}"))
                .font(crate::theme::CAPTION)
                .color(crate::theme::muted(dark))
                .truncate()
                .w_full()
                .help(meta_text),
        );

    row()
        .key(format!("card-{id}"))
        .role("option")
        .label(name)
        .checked(selected)
        .w(metrics.card_width)
        .h(metrics.card_height)
        .padding(6.0)
        .gap(10.0)
        .items_center()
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
        .child(thumb)
        .child(info)
        .child(right)
        .on_press(move |s: &mut AppState, tx: &mut Tx| {
            let mods = tx.mods();
            let ctrl = mods.ctrl || mods.cmd;
            s.click_item(id, ctrl, mods.shift);
            tx.focus("pane-center", false);
        })
        .on_double_press(move |s: &mut AppState, tx: &mut Tx| s.open_item_external(id, tx))
        .on_secondary_press(move |s: &mut AppState, press: PointerPress, tx: &mut Tx| {
            if !s.browse.selection.selected.contains(&id) {
                s.select_single(id);
            }
            s.open_card_menu(id, press, tx);
        })
}

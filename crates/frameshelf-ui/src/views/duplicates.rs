//! Duplicate-videos second window (shared AppState).

use std::borrow::Cow;

use frameshelf_core::models::{
    DuplicateCandidate, DuplicateGroup, DuplicateGroupVisualKind, MediaKind, MediaLocationKind,
};
use frameshelf_core::rules::duplicate_scan::{PICTURE_TOLERANCE_OPTIONS, TOLERANCE_OPTIONS};
use frameshelf_core::rules::format as format_rules;
use frameshelf_core::rules::playback_rates;
use frameshelf_core::services::duplicate_scan as duplicate_service;
use rune::tok::{self, radius, type_};
use rune::{
    Color, Cursor, Cx, Drag, El, GrowthSpec, KeyEvent, Phase, PopupMenu, SurfaceFit, Tx, col, el,
    row, text,
};

use crate::app_state::{AppState, DuplicateGroupState, DuplicateRow, DuplicateWindowState};
use crate::components;
use crate::layout;

fn format_decimal(value: f64, min_decimals: usize, max_decimals: usize) -> String {
    let mut out = format!("{value:.max_decimals$}");
    if let Some(dot) = out.find('.') {
        let decimals = out.len() - dot - 1;
        if decimals > min_decimals {
            while out.ends_with('0') && out.len() - dot - 1 > min_decimals {
                out.pop();
            }
            if out.ends_with('.') {
                out.pop();
            }
        }
    }
    out
}

fn describe_delta(max_delta_ms: i64) -> String {
    if max_delta_ms == 0 {
        "时长完全相同".to_string()
    } else {
        format!(
            "最大差 {} 秒",
            format_decimal(max_delta_ms as f64 / 1000.0, 1, 2)
        )
    }
}

fn describe_tolerance(tolerance_ms: i64) -> String {
    if tolerance_ms <= 0 {
        "完全相同".to_string()
    } else {
        format!("±{} 秒", format_decimal(tolerance_ms as f64 / 1000.0, 0, 2))
    }
}

fn group_header_text(group: &DuplicateGroup, tolerance_ms: i64) -> String {
    let length = format_rules::format_duration_millis(group.anchor_ms());
    match group.visual_kind {
        DuplicateGroupVisualKind::SinglePicture => format!("{length} · 1 个"),
        DuplicateGroupVisualKind::Manual => {
            format!("{length} · 手动合并 · {} 个", group.items.len())
        }
        _ => format!(
            "{length}（{}）· {} 个",
            describe_tolerance(tolerance_ms),
            group.items.len()
        ),
    }
}

fn group_detail_text(group: &DuplicateGroup, pictures_compared: bool) -> String {
    match group.visual_kind {
        DuplicateGroupVisualKind::Manual => {
            format!("手动合并 · {}", describe_delta(group.max_delta_ms()))
        }
        DuplicateGroupVisualKind::SamePicture => {
            format!("{} · 画面一致", describe_delta(group.max_delta_ms()))
        }
        DuplicateGroupVisualKind::SinglePicture => {
            if group
                .items
                .first()
                .and_then(|item| item.visual_hash)
                .is_none()
            {
                "没有可比对的缩略图".to_string()
            } else {
                "画面与同长度的视频不同 · 未找到重复".to_string()
            }
        }
        DuplicateGroupVisualKind::NotCompared => {
            let mut parts = vec![describe_delta(group.max_delta_ms())];
            if pictures_compared && group.items.iter().all(|item| item.visual_hash.is_none()) {
                parts.push("画面未知".to_string());
            }
            parts.join(" · ")
        }
    }
}

fn duration_text(duration_ms: i64) -> String {
    let seconds = duration_ms.max(0) / 1000 * 1000;
    let tenths = (duration_ms.max(0) % 1000) / 100;
    format!("{}.{}", format_rules::format_time(seconds), tenths)
}

fn folder_text(candidate: &DuplicateCandidate) -> String {
    if candidate.record.location_kind == MediaLocationKind::Referenced {
        format!("外部引用 · {}", candidate.record.folder)
    } else if candidate.record.folder.is_empty() {
        "资源库根目录".to_string()
    } else {
        candidate.record.folder.clone()
    }
}

fn relative_size_text(group: &DuplicateGroup, candidate: &DuplicateCandidate) -> String {
    let alone = group.visual_kind == DuplicateGroupVisualKind::SinglePicture;
    if alone {
        return "无重复".to_string();
    }
    if candidate.is_suggested_keep {
        return "组内最大 · 建议保留".to_string();
    }
    let Some(keep) = group.items.iter().find(|item| item.is_suggested_keep) else {
        return String::new();
    };
    let difference = candidate.record.size_bytes - keep.record.size_bytes;
    match difference {
        0 => "与建议保留同样大".to_string(),
        d if d < 0 => format!("比建议保留小 {}", format_rules::format_size(-d)),
        d => format!("比建议保留大 {}", format_rules::format_size(d)),
    }
}

fn similarity_text(
    group: &DuplicateGroup,
    candidate: &DuplicateCandidate,
    similarity: Option<i32>,
    picture_tolerance_percent: i32,
) -> String {
    let alone = group.visual_kind == DuplicateGroupVisualKind::SinglePicture;
    if alone {
        return if candidate.visual_hash.is_none() {
            "画面未知 · 未找到相似画面".to_string()
        } else {
            "画面与同长度的视频不同".to_string()
        };
    }
    if candidate.is_suggested_keep {
        return String::new();
    }
    match similarity {
        None => "画面未知".to_string(),
        Some(percent) if percent >= picture_tolerance_percent => {
            format!("画面 {percent}% 相似")
        }
        Some(percent) => format!("画面仅 {percent}% 相似"),
    }
}

pub fn duplicates_window(s: &AppState, cx: &mut Cx<AppState>) -> El {
    // 不显示键盘焦点环；焦点本身保留，快捷键与键盘操作不受影响。
    cx.focus_ring(0.0, 0.0, Color::TRANSPARENT);
    let dark = s.is_dark_theme();
    let t = tok::theme(dark);
    let accent = crate::theme::accent(dark);
    let red = crate::theme::danger(dark);
    let (win_w, _win_h) = cx.window_size();

    let Some(dup) = s.duplicate.as_ref() else {
        return col()
            .key("duplicates-window")
            .w_full()
            .h_full()
            .center()
            .fill(t.bg)
            .child(text("查重窗口已关闭").font(type_::TITLE).color(t.text));
    };

    let separator = layout::SPLITTER;
    let total = (win_w - 40.0 - separator).max(0.0);
    let min_left = 560.0_f32.min(total * 0.5);
    let min_right = 340.0_f32.min(total * 0.5);
    let mut left_w = (total as f64 * (1.0 - dup.preview_ratio)) as f32;
    let mut right_w = total - left_w;
    if left_w < min_left {
        left_w = min_left;
        right_w = (total - left_w).max(0.0);
    }
    if right_w < min_right {
        right_w = min_right;
        left_w = (total - right_w).max(0.0);
    }

    let header = col()
        .w_full()
        .gap(2.0)
        .mb(12.0)
        .child(
            row()
                .w_full()
                .items_center()
                .gap(12.0)
                .child(
                    text("查找疑似重复视频")
                        .key("dup-window-title")
                        .font(crate::theme::DISPLAY)
                        .color(t.text),
                )
                .child(
                    text("按视频时长比对。结果只是“疑似”，请对照缩略图与预览确认后再移出。")
                        .font(crate::theme::CAPTION)
                        .color(crate::theme::muted(dark))
                        .truncate(),
                ),
        )
        .child(
            text(dup.summary_text())
                .key("dup-summary")
                .font(crate::theme::CAPTION_MEDIUM)
                .color(t.text_secondary)
                .truncate(),
        )
        .children(if dup.detail_text().is_empty() {
            None
        } else {
            Some(
                text(dup.detail_text())
                    .key("dup-detail")
                    .font(crate::theme::CAPTION)
                    .color(crate::theme::muted(dark))
                    .wrap()
                    .mt(2.0),
            )
        });

    let left = build_left_results(dup, left_w, t, accent, dark, red);
    let right = build_preview_pane(dup, right_w, t, accent, dark);
    let separator_el = el()
        .key("dup-split")
        .role("separator")
        .label("调整结果与预览宽度")
        .w(separator)
        .h_full()
        .fill(t.bg)
        .hover(t.hover)
        .cursor(Cursor::ResizeEw)
        .on_drag(move |s: &mut AppState, d: &mut Drag, _tx: &mut Tx| {
            let Some(dup) = s.duplicate.as_mut() else {
                return;
            };
            match d.phase {
                Phase::Down => {
                    d.set_data_rect([dup.preview_ratio as f32, 0.0, 0.0, 0.0]);
                }
                Phase::Move => {
                    let start = f64::from(d.data_rect()[0]);
                    let avail = (win_w - 40.0 - separator).max(1.0);
                    let next = (start - f64::from(d.dx) / f64::from(avail)).clamp(0.15, 0.75);
                    dup.preview_ratio = next;
                }
                Phase::Up => {
                    if d.cancelled() {
                        let start = f64::from(d.data_rect()[0]);
                        dup.preview_ratio = start;
                    }
                    s.settings.duplicate_preview_ratio = dup.preview_ratio;
                    s.persist_settings();
                }
            }
        });

    let footer = build_footer(dup, t, accent, dark, red);

    col()
        .key("duplicates-window")
        .w_full()
        .h_full()
        .fill(t.bg)
        .padding(20.0)
        .focusable(true)
        .on_key(|s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| s.handle_duplicate_key(ev, tx))
        .child(header)
        .child(
            row()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(left)
                .child(separator_el)
                .child(right),
        )
        .child(footer.mt(12.0))
}

#[allow(clippy::too_many_arguments)]
fn build_left_results(
    dup: &crate::app_state::DuplicateWindowState,
    width: f32,
    t: tok::Theme,
    accent: Color,
    dark: bool,
    red: Color,
) -> El {
    let selected_tolerance =
        frameshelf_core::rules::duplicate_scan::resolve_tolerance(dup.tolerance_ms);
    let selected_picture_tolerance =
        frameshelf_core::rules::duplicate_scan::resolve_picture_tolerance(
            dup.picture_tolerance_percent,
        );
    let controls_disabled = dup.is_scanning;
    let tolerance_combo = components::dropdown_trigger(
        "dup-tolerance-combo",
        "combobox",
        "时长容差",
        selected_tolerance.label,
        !controls_disabled,
        false,
        t,
        accent,
    )
    .w(140.0)
    .help("组成员之间允许的最大时长差；改变容差只重新分组，不重新读取文件")
    .on_press(move |s: &mut AppState, tx: &mut Tx| {
        if s.duplicate.as_ref().is_some_and(|d| d.is_scanning) {
            return;
        }
        let entries: Vec<(String, String)> = TOLERANCE_OPTIONS
            .iter()
            .map(|option| (option.tolerance_ms.to_string(), option.label.to_string()))
            .collect();
        let selected = s
            .duplicate
            .as_ref()
            .map(|d| d.tolerance_ms)
            .unwrap_or(1000)
            .to_string();
        tx.popup_menu(
            PopupMenu::picker(entries, &selected),
            "dup-tolerance-combo",
            |s: &mut AppState, picked, _| {
                if let Some(id) = picked
                    && let Ok(ms) = id.parse::<i64>()
                {
                    s.duplicate_change_tolerance(ms);
                }
            },
        );
    });

    let picture_tolerance_combo = components::dropdown_trigger(
        "dup-picture-tolerance-combo",
        "combobox",
        "画面相似度容差",
        selected_picture_tolerance.label,
        !controls_disabled,
        false,
        t,
        accent,
    )
    .w(120.0)
    .help("两个画面至少相似到这个程度才算重复；改变容差只重新分组，不重新读取文件")
    .on_press(move |s: &mut AppState, tx: &mut Tx| {
        if s.duplicate.as_ref().is_some_and(|d| d.is_scanning) {
            return;
        }
        let entries: Vec<(String, String)> = PICTURE_TOLERANCE_OPTIONS
            .iter()
            .map(|option| (option.percent.to_string(), option.label.to_string()))
            .collect();
        let selected = s
            .duplicate
            .as_ref()
            .map(|d| d.picture_tolerance_percent)
            .unwrap_or(90)
            .to_string();
        tx.popup_menu(
            PopupMenu::picker(entries, &selected),
            "dup-picture-tolerance-combo",
            |s: &mut AppState, picked, _| {
                if let Some(id) = picked
                    && let Ok(percent) = id.parse::<i32>()
                {
                    s.duplicate_change_picture_tolerance(percent);
                }
            },
        );
    });

    let include_subfolders = components::checkbox(
        "dup-include-subfolders",
        "包含子文件夹",
        "包含子文件夹",
        dup.include_subfolders,
        t,
        accent,
    )
    .help("把当前文件夹的子文件夹里的视频也一起比对（会读取尚未读过的时长）")
    .disabled(controls_disabled)
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.duplicate_toggle_include_subfolders());

    let compare_thumbnails = components::checkbox(
        "dup-compare-thumbnails",
        "比对画面",
        "比对画面",
        dup.compare_thumbnails,
        t,
        accent,
    )
    .help("读取缩略图并比对画面（首次会生成缩略图，之后使用缓存）；关闭后只按时长判断")
    .disabled(controls_disabled)
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.duplicate_toggle_compare_thumbnails());

    let rescan = components::button(
        "dup-rescan",
        "重新扫描",
        "重新扫描",
        false,
        !dup.is_scanning,
        t,
        accent,
    )
    .help("重新读取该范围内的视频并比对")
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.start_duplicate_scan());

    let mut scan_controls = row()
        .w_full()
        .flex_wrap()
        .gap(6.0)
        .items_center()
        .padding(10.0)
        .pb(4.0)
        .child(
            text("时长")
                .font(crate::theme::CAPTION)
                .color(crate::theme::muted(dark))
                .mr(2.0),
        )
        .child(tolerance_combo)
        .child(
            text("画面内容相似度")
                .font(crate::theme::CAPTION)
                .color(crate::theme::muted(dark))
                .mr(2.0),
        )
        .child(picture_tolerance_combo)
        .child(include_subfolders)
        .child(compare_thumbnails)
        .child(rescan);
    if dup.is_scanning {
        scan_controls = scan_controls.child(
            components::button(
                "dup-cancel-scan",
                "取消扫描",
                "取消扫描",
                false,
                true,
                t,
                accent,
            )
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.duplicate_cancel_scan()),
        );
    }

    let selected_in_order = dup
        .flattened_ids()
        .into_iter()
        .filter(|id| dup.selected_ids.contains(id))
        .count();
    let can_merge = selected_in_order >= 2 && !dup.is_scanning;
    let current_in_manual = dup.current_item.is_some_and(|id| {
        dup.manual
            .group_for(id)
            .is_some_and(|group| group.keep_id != id)
    });
    let can_unmerge = !dup.is_scanning
        && dup
            .selected_ids
            .iter()
            .any(|id| dup.manual.group_for(*id).is_some());
    let merge = components::button(
        "dup-merge",
        "合并所选",
        "合并所选",
        false,
        can_merge,
        t,
        accent,
    )
    .h(26.0)
    .px(8.0)
    .help("把选中的行合并为一个手动分组（封面或时长不同也可以合并）")
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.duplicate_merge_selected());
    let set_keep = components::button(
        "dup-set-keep",
        "设为保留",
        "设为保留",
        false,
        current_in_manual && !dup.is_scanning,
        t,
        accent,
    )
    .h(26.0)
    .px(8.0)
    .help("把手动分组里当前预览的视频设为保留项，同组其余成员勾选待移出")
    .on_press(|s: &mut AppState, _tx: &mut Tx| {
        if let Some(id) = s.duplicate.as_ref().and_then(|d| d.current_item) {
            s.duplicate_set_keep(id);
        }
    });
    let unmerge = components::button(
        "dup-unmerge",
        "取消合并",
        "取消合并",
        false,
        can_unmerge,
        t,
        accent,
    )
    .h(26.0)
    .px(8.0)
    .help("解散包含所选行的手动分组，恢复自动分组")
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.duplicate_unmerge_selected());

    let merge_footer = row()
        .key("dup-merge-footer")
        .w_full()
        .padding(10.0)
        .pt(7.0)
        .pb(7.0)
        .items_center()
        .gap(8.0)
        .border(1.0, t.card_border)
        .child(
            text(dup.merge_hint_text())
                .key("dup-merge-hint")
                .font(crate::theme::CAPTION)
                .color(crate::theme::muted(dark))
                .truncate()
                .grow(1.0)
                .help(dup.merge_hint_text()),
        )
        .child(merge)
        .child(set_keep)
        .child(unmerge);

    let mut left = col()
        .key("duplicates-results-pane")
        .role("region")
        .label("查重结果")
        .w(width)
        .h_full()
        .min_h(0.0)
        .gap(0.0)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .radius(radius::MD)
        .clip_rounded(8.0)
        .child(
            row().w_full().items_center().child(
                text(format!("文件夹：{}", dup.scope_folder))
                    .key("dup-title")
                    .font(crate::theme::CAPTION_MEDIUM)
                    .color(crate::theme::muted(dark))
                    .truncate()
                    .grow(1.0),
            ),
        )
        .child(scan_controls);

    if dup.is_scanning {
        left = left
            .child(
                col()
                    .key("dup-scanning")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .center()
                    .child(
                        col()
                            .w(300.0)
                            .padding(12.0)
                            .pt(18.0)
                            .pb(18.0)
                            .gap(6.0)
                            .radius(radius::MD)
                            .fill(t.card)
                            .border(1.0, t.card_border)
                            .child(
                                text(dup.scan_text.clone())
                                    .key("dup-scan-text")
                                    .font(type_::TITLE)
                                    .color(t.text)
                                    .wrap(),
                            )
                            .child(
                                el().key("dup-scan-progress")
                                    .role("progressbar")
                                    .label("扫描进度")
                                    .range_value(dup.scan_percent.clamp(0.0, 100.0), 0.0, 100.0)
                                    .w_full()
                                    .h(8.0)
                                    .radius(4.0)
                                    .fill(t.control_track)
                                    .mt(6.0)
                                    .child(
                                        el().w_full()
                                            .h(8.0)
                                            .radius(4.0)
                                            .fill(accent)
                                            .origin(0.0, 0.5)
                                            .w_frac(
                                                dup.scan_percent.clamp(0.0, 100.0) as f32 / 100.0,
                                            ),
                                    ),
                            )
                            .child(
                                text("采集完当前文件夹的全部视频时长后，自动开始比对并显示结果。")
                                    .font(crate::theme::CAPTION)
                                    .color(crate::theme::muted(dark))
                                    .wrap()
                                    .mt(4.0),
                            ),
                    ),
            )
            .child(merge_footer);
        return left;
    }

    let mut results_area = col().key("dup-results-area").w_full().grow(1.0).min_h(0.0);

    if dup.groups.is_empty() {
        let empty = dup.empty_text();
        let message = if empty.is_empty() {
            if dup.result.is_some() {
                "没有找到疑似重复的视频。".to_string()
            } else {
                "点击「重新扫描」开始按时长查重。".to_string()
            }
        } else {
            empty
        };
        results_area = results_area.child(
            col()
                .key("dup-empty")
                .w_full()
                .h_full()
                .center()
                .padding(24.0)
                .child(
                    text(message)
                        .font(type_::BODY)
                        .color(crate::theme::muted(dark))
                        .wrap(),
                ),
        );
    } else {
        // 虚拟列表：只为视口附近的行构建元素，几千个候选时也不至于每帧构建全部行。
        let list = col()
            .key("dup-groups")
            .w_full()
            .growth(GrowthSpec::default())
            .virtual_rows(
                dup.rows.len(),
                125.0,
                |s: &AppState, index| duplicate_row_key(s, index),
                move |s: &AppState, index| build_duplicate_row(s, index, t, accent, dark, red),
            )
            .virtual_overscan(0.5, 0.25)
            // 少量结果时全部挂载（与虚拟化之前的渲染一致）；超过上限后才按视口窗口化。
            .virtual_keep_mounted_up_to(200)
            .on_visible_rows(|s: &mut AppState, range: std::ops::Range<usize>| {
                s.on_duplicate_visible_rows(range);
                false
            });
        results_area = results_area.child(components::with_scrollbar(
            col()
                .key("dup-results-scroll")
                .w_full()
                .h_full()
                .padding(10.0)
                .pt(4.0)
                .pb(10.0)
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
                .child(list),
            dark,
        ));
    }

    left = left.child(results_area).child(merge_footer);
    left
}

/// 虚拟列表行的稳定键。行元素自身的键会被这个键取代，因此成员行沿用原来的
/// `dup-row-{id}`。
fn duplicate_row_key(s: &AppState, index: usize) -> Cow<'_, str> {
    let Some(dup) = s.duplicate.as_ref() else {
        return Cow::Borrowed("dup-vrow-missing");
    };
    match dup.rows.get(index) {
        Some(DuplicateRow::Group(group)) => Cow::Owned(format!("dup-group-row-{group}")),
        Some(DuplicateRow::Item { group, item }) => {
            match dup
                .groups
                .get(*group)
                .and_then(|state| state.group.items.get(*item))
            {
                Some(candidate) => Cow::Owned(format!("dup-row-{}", candidate.record.id)),
                None => Cow::Owned(format!("dup-vrow-{index}")),
            }
        }
        None => Cow::Owned(format!("dup-vrow-{index}")),
    }
}

fn build_duplicate_row(
    s: &AppState,
    index: usize,
    t: tok::Theme,
    accent: Color,
    dark: bool,
    red: Color,
) -> El {
    let Some(dup) = s.duplicate.as_ref() else {
        return el();
    };
    match dup.rows.get(index).copied() {
        Some(DuplicateRow::Group(group_index)) => {
            let Some(group_state) = dup.groups.get(group_index) else {
                return el();
            };
            build_group_header_row(dup, group_index, group_state, t, dark)
        }
        Some(DuplicateRow::Item { group, item }) => {
            let Some(group_state) = dup.groups.get(group) else {
                return el();
            };
            let Some(candidate) = group_state.group.items.get(item) else {
                return el();
            };
            build_candidate_row(dup, &group_state.group, candidate, t, accent, dark, red)
        }
        None => el(),
    }
}

fn build_group_header_row(
    dup: &DuplicateWindowState,
    index: usize,
    group_state: &DuplicateGroupState,
    t: tok::Theme,
    dark: bool,
) -> El {
    let pictures_compared = dup
        .result
        .as_ref()
        .map(|result| result.compared_thumbnails)
        .unwrap_or(dup.compare_thumbnails);
    let group = &group_state.group;
    let title = group_header_text(group, dup.tolerance_ms);
    let detail = group_detail_text(group, pictures_compared);
    row()
        .key(format!("dup-group-row-{index}"))
        .w_full()
        .h(24.0)
        .mb(10.0)
        .items_center()
        .gap(6.0)
        .child(
            row()
                .key(format!("dup-group-{index}"))
                .role("button")
                .label(title.clone())
                .checked(group_state.is_expanded)
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .grow(1.0)
                .min_w(0.0)
                .h(24.0)
                .px(2.0)
                .gap(4.0)
                .items_center()
                .radius(radius::SM)
                .hover(t.hover)
                .help("点击折叠或展开这一组")
                .on_press(move |s: &mut AppState, _tx: &mut Tx| s.duplicate_toggle_group(index))
                .child(
                    text(if group_state.is_expanded {
                        "▾"
                    } else {
                        "▸"
                    })
                    .font(crate::theme::ARROW_FONT)
                    .color(t.text_secondary),
                )
                .child(
                    text(title)
                        .font(crate::theme::CAPTION_STRONG)
                        .color(t.text_secondary)
                        .truncate()
                        .grow(1.0),
                ),
        )
        .child(
            text(detail)
                .font(crate::theme::MICRO)
                .color(crate::theme::muted(dark))
                .truncate(),
        )
}

#[allow(clippy::too_many_arguments)]
fn build_candidate_row(
    dup: &crate::app_state::DuplicateWindowState,
    group: &DuplicateGroup,
    candidate: &DuplicateCandidate,
    t: tok::Theme,
    accent: Color,
    dark: bool,
    red: Color,
) -> El {
    let id = candidate.record.id;
    let checked = dup.checked_for(group, candidate);
    let is_keep = candidate.is_suggested_keep;
    let is_current = dup.current_item == Some(id);
    let is_selected = dup.selected_ids.contains(&id);
    let is_manual = group.visual_kind == DuplicateGroupVisualKind::Manual;
    let alone = group.visual_kind == DuplicateGroupVisualKind::SinglePicture;
    let visually_different = duplicate_service::shows_visually_different_badge_with_tolerance(
        group,
        candidate,
        dup.picture_tolerance_percent,
    );
    let similarity = duplicate_service::image_similarity_percent(group, candidate);

    let extension = candidate
        .record
        .file_name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_uppercase())
        .unwrap_or_default();

    let mut thumb = col()
        .key(format!("dup-thumb-{id}"))
        .size(192.0, 108.0)
        .radius(radius::SM)
        .clip_rounded(radius::SM)
        .fill(crate::theme::tile(dark))
        .border(1.0, t.card_border)
        .center()
        .child(
            text(extension.clone())
                .font(crate::theme::DIALOG_TITLE)
                .color(crate::theme::muted(dark)),
        );
    if let Some(pixels) = dup.thumbs.get(id) {
        thumb = thumb.child(
            el().absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .pixels_fit(pixels, SurfaceFit::Fit),
        );
    } else if dup.thumbs.is_failed(id) {
        thumb = thumb.child(
            text("无法预览")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .center()
                .font(type_::LABEL)
                .color(t.text_secondary),
        );
    }

    let checkbox = components::checkbox(
        format!("dup-check-{id}"),
        format!("勾选移出 {}", candidate.record.file_name),
        "",
        checked,
        t,
        accent,
    )
    .help("勾选后会随「移出资源库」一起处理")
    .on_press(move |s: &mut AppState, _tx: &mut Tx| s.duplicate_toggle_checked(id));

    let mut badges = col().gap(4.0).items_end();
    if is_keep {
        badges = badges.child(
            el().px(6.0)
                .h(18.0)
                .center()
                .radius(4.0)
                .fill(accent.alpha(0.14))
                .border(1.0, accent.alpha(0.6))
                .child(
                    text(if is_manual { "保留" } else { "建议保留" })
                        .font(crate::theme::MICRO_STRONG)
                        .color(t.text),
                ),
        );
    }
    if visually_different {
        badges = badges.child(
            el().px(6.0)
                .h(18.0)
                .center()
                .radius(4.0)
                .fill(crate::theme::danger_bg(dark))
                .border(1.0, crate::theme::danger_border(dark))
                .child(
                    text("画面不同")
                        .font(crate::theme::MICRO_STRONG)
                        .color(red),
                ),
        );
    }

    let row_bg = if checked {
        crate::theme::remove_row_fill(dark)
    } else if is_keep {
        crate::theme::keep_row_fill(dark)
    } else {
        t.card
    };
    let strip_color = if checked {
        red
    } else if is_keep {
        accent
    } else {
        Color::TRANSPARENT
    };
    let border_color = if is_current || is_selected {
        accent
    } else {
        t.card_border
    };
    let border_width = if is_selected { 2.0 } else { 1.0 };
    let detail = format!(
        "{} · {}",
        folder_text(candidate),
        relative_size_text(group, candidate)
    );
    let similarity_line = similarity_text(
        group,
        candidate,
        similarity,
        dup.picture_tolerance_percent,
    );

    let mut info = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(
            text(candidate.record.file_name.clone())
                .key(format!("dup-name-{id}"))
                .font(crate::theme::BODY_MEDIUM)
                .color(t.text)
                .truncate()
                .help(candidate.record.stored_path.clone()),
        )
        .child(
            text(format!(
                "{} · {} · {}",
                duration_text(candidate.duration_ms),
                format_rules::format_resolution(candidate.width, candidate.height),
                format_rules::format_size(candidate.record.size_bytes)
            ))
            .font(crate::theme::CAPTION)
            .color(t.text_secondary)
            .truncate(),
        )
        .child(
            text(detail.clone())
                .font(crate::theme::CAPTION)
                .color(crate::theme::muted(dark))
                .truncate()
                .help(detail),
        );
    if !similarity_line.is_empty() {
        info = info.child(
            text(similarity_line.clone())
                .font(crate::theme::CAPTION)
                .color(crate::theme::muted(dark))
                .truncate()
                .help("与“建议保留”的缩略图画面比对结果；时长相同但画面不同时，默认不会勾选"),
        );
    }
    let _ = alone;

    row()
        .key(format!("dup-row-{id}"))
        .role("option")
        .label(candidate.record.file_name.clone())
        .checked(is_selected)
        .w_full()
        .min_h(122.0)
        .mt(3.0)
        .padding(7.0)
        .gap(0.0)
        .items_center()
        .radius(radius::MD)
        .fill(row_bg)
        .border(border_width, border_color)
        .hover(t.hover)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut AppState, tx: &mut Tx| {
            let mods = tx.mods();
            s.duplicate_row_click(id, mods.ctrl || mods.cmd, mods.shift);
        })
        .on_double_press(move |s: &mut AppState, tx: &mut Tx| s.duplicate_open_external(id, tx))
        .child(el().w(3.0).h(108.0).radius(1.5).fill(strip_color).mr(9.0))
        .child(row().gap(9.0).items_center().mr(9.0).child(checkbox))
        .child(thumb.mr(12.0))
        .child(info)
        .children(if badges_has_children(is_keep, visually_different) {
            Some(badges.ml(8.0))
        } else {
            None
        })
}

fn badges_has_children(is_keep: bool, visually_different: bool) -> bool {
    is_keep || visually_different
}

#[allow(clippy::too_many_arguments)]
fn build_preview_pane(
    dup: &crate::app_state::DuplicateWindowState,
    width: f32,
    t: tok::Theme,
    accent: Color,
    dark: bool,
) -> El {
    let title = dup
        .current_candidate()
        .map(|candidate| candidate.record.file_name.clone())
        .unwrap_or_else(|| "未选择媒体".to_string());
    let candidate = dup.current_candidate();
    let is_video = candidate.is_some_and(|c| c.record.kind == MediaKind::Video);
    let speed_combo = if is_video {
        Some(
            components::dropdown_trigger(
                "dup-speed-combo",
                "combobox",
                "播放速度",
                playback_rates::format(dup.preview.playback_rate),
                true,
                false,
                t,
                accent,
            )
            .w(92.0)
            .help("播放速度（倍速）；播放时也可按 [ / ] 减速 / 加速")
            .on_press(|s: &mut AppState, tx: &mut Tx| {
                let entries: Vec<(String, String)> = playback_rates::SUPPORTED
                    .iter()
                    .map(|rate| (rate.to_string(), playback_rates::format(*rate)))
                    .collect();
                let selected = s
                    .duplicate
                    .as_ref()
                    .map(|d| playback_rates::normalize(d.preview.playback_rate))
                    .unwrap_or(1.0)
                    .to_string();
                tx.popup_menu(
                    PopupMenu::picker(entries, &selected),
                    "dup-speed-combo",
                    |s: &mut AppState, picked, tx| {
                        if let Some(id) = picked
                            && let Ok(rate) = id.parse::<f64>()
                        {
                            s.duplicate_preview_set_speed(rate);
                        }
                        tx.focus("preview-pane", true);
                    },
                );
            })
        )
    } else {
        None
    };

    let mut pane = col()
        .key("preview-pane")
        .role("region")
        .label("预览")
        .w(width)
        .h_full()
        .min_h(0.0)
        .padding(10.0)
        .gap(8.0)
        .fill(t.card)
        .border(1.0, t.card_border)
        .radius(radius::MD)
        .clip_rounded(8.0)
        .focusable(true)
        .on_key(|s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| {
            if tx.text_focused() {
                return false;
            }
            match &ev.key {
                rune::Key::Left => {
                    s.duplicate_preview_seek_relative(-5000);
                    true
                }
                rune::Key::Right => {
                    s.duplicate_preview_seek_relative(5000);
                    true
                }
                rune::Key::Up => {
                    s.duplicate_preview_adjust_volume(5);
                    true
                }
                rune::Key::Down => {
                    s.duplicate_preview_adjust_volume(-5);
                    true
                }
                rune::Key::Text(t) if t == "[" => {
                    let rate = s
                        .duplicate
                        .as_ref()
                        .map(|d| d.preview.playback_rate)
                        .unwrap_or(1.0);
                    if let Some(index) = playback_rates::SUPPORTED
                        .iter()
                        .position(|r| (*r - playback_rates::normalize(rate)).abs() < 1e-9)
                    {
                        let next = index.saturating_sub(1);
                        s.duplicate_preview_set_speed(playback_rates::SUPPORTED[next]);
                    }
                    true
                }
                rune::Key::Text(t) if t == "]" => {
                    let rate = s
                        .duplicate
                        .as_ref()
                        .map(|d| d.preview.playback_rate)
                        .unwrap_or(1.0);
                    if let Some(index) = playback_rates::SUPPORTED
                        .iter()
                        .position(|r| (*r - playback_rates::normalize(rate)).abs() < 1e-9)
                    {
                        let next = (index + 1).min(playback_rates::SUPPORTED.len() - 1);
                        s.duplicate_preview_set_speed(playback_rates::SUPPORTED[next]);
                    }
                    true
                }
                _ => false,
            }
        })
        .child(
            row()
                .w_full()
                .items_center()
                .gap(6.0)
                .child(components::section_heading("预览 / 播放", t))
                .child(
                    text(title)
                        .key("preview-title")
                        .font(crate::theme::CAPTION)
                        .color(crate::theme::muted(dark))
                        .truncate()
                        .grow(1.0)
                        .ml(4.0),
                )
                .children(speed_combo.map(|combo| {
                    row()
                        .gap(6.0)
                        .items_center()
                        .child(
                            text("倍速")
                                .font(type_::LABEL)
                                .color(crate::theme::muted(dark)),
                        )
                        .child(combo)
                })),
        );

    let Some(candidate) = candidate else {
        return pane.child(
            text("选择一行以预览")
                .key("dup-preview-hint")
                .font(type_::BODY)
                .color(crate::theme::muted(dark)),
        );
    };
    let id = candidate.record.id;
    let surface_fill = crate::theme::tile(dark);

    if dup.preview.show_video {
        pane = pane.child(if let Some(slot) = dup.preview.native_view.as_ref() {
            el().key("preview-native-view")
                .role("region")
                .label("视频画面")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .radius(radius::MD)
                .clip_rounded(radius::MD)
                .border(1.0, t.card_border)
                .fill(Color::BLACK)
                .native_view(slot)
        } else {
            col()
                .key("preview-native-view")
                .role("region")
                .label("视频画面")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .center()
                .gap(6.0)
                .radius(radius::MD)
                .fill(Color::BLACK)
                .child(text("视频画面").font(type_::TITLE).color(Color::WHITE))
        });
    } else if let Some(pixels) = dup.thumbs.get(id) {
        pane = pane.child(
            col()
                .key("preview-cover")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .radius(radius::MD)
                .clip_rounded(radius::MD)
                .fill(surface_fill)
                .border(1.0, t.card_border)
                .child(el().w_full().h_full().pixels_fit(pixels, SurfaceFit::Fit)),
        );
    } else {
        pane = pane.child(
            col()
                .key("preview-cover")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .center()
                .radius(radius::MD)
                .fill(surface_fill)
                .border(1.0, t.card_border)
                .child(
                    text(if dup.thumbs.is_failed(id) {
                        "无法生成封面"
                    } else {
                        "封面加载中…"
                    })
                    .font(type_::LABEL)
                    .color(crate::theme::muted(dark)),
                ),
        );
    }

    let duration = dup.preview.duration_ms.max(0);
    let fraction = if duration > 0 {
        (dup.preview.position_ms as f32 / duration as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let play_button = components::button(
        "play-toggle",
        if dup.preview.is_playing {
            "暂停播放"
        } else {
            "播放视频"
        },
        if dup.preview.is_playing {
            "暂停"
        } else {
            "播放"
        },
        false,
        candidate.record.kind == MediaKind::Video
            && dup.preview.message.as_deref() != Some("文件不存在。"),
        t,
        accent,
    )
    .w(52.0)
    .h(26.0)
    .px(0.0)
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.duplicate_preview_play_pause());
    let stop_button = components::button(
        "stop-button",
        "停止播放",
        "停止",
        false,
        dup.preview.show_video,
        t,
        accent,
    )
    .w(52.0)
    .h(26.0)
    .px(0.0)
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.duplicate_preview_stop());
    let seek_slider = el()
        .key("seek-slider")
        .role("slider")
        .label("播放进度")
        .focusable(true)
        .preserve_focus_on_press(true)
        .grow(1.0)
        .min_w(80.0)
        .h(20.0)
        .items_center()
        .range_value(fraction as f64 * 1000.0, 0.0, 1000.0)
        .range_step(10.0)
        .on_step(|s: &mut AppState, delta: i32, _tx: &mut Tx| {
            s.duplicate_preview_seek_relative(i64::from(delta) * 500);
        })
        .on_drag(|s: &mut AppState, d: &mut Drag, tx: &mut Tx| {
            let fraction = if d.w > 0.0 {
                (d.x / d.w).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let duration = s
                .duplicate
                .as_ref()
                .map(|dup| dup.preview.duration_ms)
                .unwrap_or(0);
            let show_video = s
                .duplicate
                .as_ref()
                .is_some_and(|dup| dup.preview.show_video);
            match d.phase {
                Phase::Down => {
                    if !show_video || duration <= 0 {
                        return;
                    }
                    d.data = s
                        .duplicate
                        .as_ref()
                        .map(|dup| dup.preview.position_ms as f32)
                        .unwrap_or(0.0);
                    s.duplicate_preview_drag_seek_to_fraction(fraction);
                    tx.live_only();
                }
                Phase::Move => {
                    let seeking = s
                        .duplicate
                        .as_ref()
                        .is_some_and(|dup| dup.preview.is_seeking);
                    if !show_video || !seeking || duration <= 0 {
                        return;
                    }
                    s.duplicate_preview_drag_seek_to_fraction(fraction);
                    tx.live_only();
                }
                Phase::Up => {
                    if !s
                        .duplicate
                        .as_ref()
                        .is_some_and(|dup| dup.preview.is_seeking)
                    {
                        return;
                    }
                    let original = d.data.round() as i64;
                    s.duplicate_preview_end_drag_seek(d.cancelled(), original);
                    tx.live_only();
                }
            }
        })
        .child(
            el().w_full()
                .h(6.0)
                .radius(3.0)
                .fill(t.control_track)
                .child(
                    el().w_full()
                        .h(6.0)
                        .radius(3.0)
                        .fill(accent)
                        .origin(0.0, 0.5)
                        .live_w_frac(&dup.preview.seek_live),
                ),
        );
    let mute_button = components::button(
        "mute-toggle",
        "静音",
        "静音",
        dup.preview.is_muted,
        true,
        t,
        accent,
    )
    .h(26.0)
    .px(8.0)
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.duplicate_preview_toggle_mute());
    let volume_slider = el()
        .key("volume-slider")
        .role("slider")
        .label("音量")
        .focusable(true)
        .preserve_focus_on_press(true)
        .w(76.0)
        .h(20.0)
        .items_center()
        .range_value(dup.preview.volume as f64, 0.0, 100.0)
        .range_step(5.0)
        .on_step(|s: &mut AppState, delta: i32, _tx: &mut Tx| {
            s.duplicate_preview_adjust_volume(delta * 5)
        })
        .on_drag(|s: &mut AppState, d: &mut Drag, tx: &mut Tx| {
            let fraction = if d.w > 0.0 {
                (d.x / d.w).clamp(0.0, 1.0)
            } else {
                0.0
            };
            match d.phase {
                Phase::Down => {
                    let (volume, muted) = s
                        .duplicate
                        .as_ref()
                        .map(|dup| (dup.preview.volume, dup.preview.is_muted))
                        .unwrap_or((80, false));
                    d.data = volume as f32;
                    d.set_data_xy([if muted { 1.0 } else { 0.0 }, 0.0]);
                    s.duplicate_preview_drag_set_volume(fraction);
                    let muted_after = s.duplicate.as_ref().is_some_and(|dup| dup.preview.is_muted);
                    if muted_after == muted {
                        tx.live_only();
                    }
                }
                Phase::Move => {
                    let muted_before = s.duplicate.as_ref().is_some_and(|dup| dup.preview.is_muted);
                    s.duplicate_preview_drag_set_volume(fraction);
                    let muted_after = s.duplicate.as_ref().is_some_and(|dup| dup.preview.is_muted);
                    if muted_after == muted_before {
                        tx.live_only();
                    }
                }
                Phase::Up => {
                    if d.cancelled() {
                        let original = d.data.round() as i32;
                        let muted = d.data_xy()[0] > 0.5;
                        s.duplicate_preview_restore_volume(original, muted);
                        tx.live_only();
                    } else {
                        let muted_before =
                            s.duplicate.as_ref().is_some_and(|dup| dup.preview.is_muted);
                        s.duplicate_preview_drag_set_volume(fraction);
                        s.duplicate_preview_commit_volume();
                        let muted_after =
                            s.duplicate.as_ref().is_some_and(|dup| dup.preview.is_muted);
                        if muted_after == muted_before {
                            tx.live_only();
                        }
                    }
                }
            }
        })
        .child(
            el().w(76.0).h(6.0).radius(3.0).fill(t.control_track).child(
                el().w_full()
                    .h(6.0)
                    .radius(3.0)
                    .fill(accent)
                    .origin(0.0, 0.5)
                    .live_w_frac(&dup.preview.volume_live),
            ),
        );
    let time_text = text("00:00 / 00:00")
        .key("time-text")
        .font(crate::theme::CAPTION_MEDIUM)
        .color(t.text_secondary)
        .live_text(&dup.preview.time_live);

    let mut final_pane = pane.child(
        col()
            .key("dup-preview-controls")
            .w_full()
            .gap(6.0)
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .items_center()
                    .child(
                        row()
                            .gap(6.0)
                            .items_center()
                            .child(play_button)
                            .child(stop_button),
                    )
                    .child(seek_slider)
                    .child(time_text)
                    .child(mute_button)
                    .child(volume_slider),
            )
            .child(
                text("Space 播放/暂停 · ↑/↓ 换行 · ←/→ ±5 秒 · Esc 关闭")
                    .font(crate::theme::MICRO)
                    .color(crate::theme::muted(dark))
                    .wrap(),
            ),
    );
    if let Some(message) = &dup.preview.message {
        final_pane = final_pane.child(
            text(message.clone())
                .key("dup-preview-message")
                .font(type_::LABEL)
                .color(crate::theme::danger(dark))
                .wrap(),
        );
    }
    final_pane
}

fn build_footer(
    dup: &crate::app_state::DuplicateWindowState,
    t: tok::Theme,
    accent: Color,
    dark: bool,
    red: Color,
) -> El {
    let checked_count = dup.checked_ids().len();
    let has_groups = !dup.groups.is_empty() && !dup.is_scanning;
    let current_id = dup.current_item;

    let select_all = components::flat_button(
        "dup-select-all-but-keep",
        "每组只留一个",
        "每组只留一个",
        false,
        t,
        accent,
        dark,
    )
    .h(26.0)
    .px(6.0)
    .disabled(!has_groups)
    .help("勾选每一组里除建议保留以外的全部副本")
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.duplicate_select_all_but_keep());
    let clear = components::flat_button(
        "dup-clear-selection",
        "全不选",
        "全不选",
        false,
        t,
        accent,
        dark,
    )
    .h(26.0)
    .px(6.0)
    .disabled(!has_groups)
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.duplicate_clear_checked());

    let open_external = components::button(
        "dup-open-external",
        "用系统播放器打开",
        "用系统播放器打开",
        false,
        current_id.is_some(),
        t,
        accent,
    )
    .h(26.0)
    .px(9.0)
    .help("用 Windows 默认程序打开当前视频")
    .on_press(move |s: &mut AppState, tx: &mut Tx| {
        if let Some(id) = current_id {
            s.duplicate_open_external(id, tx);
        }
    });
    let reveal = components::button(
        "dup-reveal",
        "定位到浏览区",
        "定位到浏览区",
        false,
        current_id.is_some(),
        t,
        accent,
    )
    .h(26.0)
    .px(9.0)
    .help("关闭窗口，并在资源库浏览区选中当前视频")
    .on_press(|s: &mut AppState, tx: &mut Tx| s.duplicate_reveal_current(tx));
    let remove = components::danger_button(
        "dup-remove",
        "移出资源库",
        "移出资源库",
        !dup.is_scanning && checked_count > 0,
        t,
        red,
    )
    .h(26.0)
    .px(9.0)
    .help("把勾选的副本移入回收站（会先确认）")
    .on_press(|s: &mut AppState, tx: &mut Tx| s.duplicate_remove_checked(tx));
    let close = components::button("dup-close", "关闭", "关闭", false, true, t, accent)
        .w(84.0)
        .h(26.0)
        .on_press(|_s: &mut AppState, tx: &mut Tx| tx.close_window());

    row()
        .w_full()
        .items_center()
        .gap(8.0)
        .child(
            row()
                .items_center()
                .gap(4.0)
                .child(
                    text(dup.selection_text())
                        .key("dup-selection-text")
                        .font(crate::theme::CAPTION_MEDIUM)
                        .color(t.text_secondary),
                )
                .child(select_all.ml(10.0))
                .child(clear),
        )
        .child(el().grow(1.0))
        .child(
            row()
                .items_center()
                .gap(8.0)
                .child(open_external)
                .child(reveal)
                .child(remove)
                .child(close),
        )
}

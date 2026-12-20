//! Duplicate-videos second window (shared AppState).

use frameshelf_core::models::{DuplicateGroupVisualKind, MediaKind};
use frameshelf_core::rules::duplicate_scan::TOLERANCE_OPTIONS;
use frameshelf_core::rules::format as format_rules;
use frameshelf_core::services::duplicate_scan as duplicate_service;
use rune::tok::{self, radius, type_};
use rune::{
    Color, Cursor, Cx, Drag, El, KeyEvent, Phase, PopupMenu, SurfaceFit, Tx, col, el, row, text,
};

use crate::app_state::AppState;
use crate::components;
use crate::layout;

pub fn duplicates_window(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let dark = cx.system_dark();
    let t = tok::theme(dark);
    let accent = crate::theme::accent(dark);
    let blue = crate::theme::blue();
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
    let total = (win_w - separator).max(0.0);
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

    let left = build_left_results(s, dup, left_w, t, accent, dark, blue, red);
    let right = build_preview_pane(s, dup, right_w, t, accent, dark);
    let separator_el = el()
        .key("dup-split")
        .role("separator")
        .label("调整结果与预览宽度")
        .w(separator)
        .h_full()
        .fill(t.bg)
        .hover_fill(t.hover)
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
                    let avail = (win_w - separator).max(1.0);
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

    col()
        .key("duplicates-window")
        .w_full()
        .h_full()
        .fill(t.bg)
        .focusable(true)
        .on_key(|s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| s.handle_duplicate_key(ev, tx))
        .child(
            row()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .padding(8.0)
                .child(left)
                .child(separator_el)
                .child(right),
        )
}

#[allow(clippy::too_many_arguments)]
fn build_left_results(
    s: &AppState,
    dup: &crate::app_state::DuplicateWindowState,
    width: f32,
    t: tok::Theme,
    accent: Color,
    dark: bool,
    blue: Color,
    red: Color,
) -> El {
    let selected_tolerance =
        frameshelf_core::rules::duplicate_scan::resolve_tolerance(dup.tolerance_ms);
    let tolerance_combo = el()
        .key("dup-tolerance-combo")
        .role("combobox")
        .label("时长容差")
        .focusable(true)
        .cursor(Cursor::Pointer)
        .h(26.0)
        .px(8.0)
        .center()
        .radius(radius::SM)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .on_press(move |s: &mut AppState, tx: &mut Tx| {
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
        })
        .child(
            text(format!("容差：{} ▾", selected_tolerance.label))
                .font(type_::LABEL)
                .color(t.text),
        );

    let include_subfolders = components::checkbox(
        "dup-include-subfolders",
        "包含子文件夹",
        "包含子文件夹",
        dup.include_subfolders,
        t,
        accent,
    )
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.duplicate_toggle_include_subfolders());

    let compare_thumbnails = components::checkbox(
        "dup-compare-thumbnails",
        "比对画面",
        "比对画面",
        dup.compare_thumbnails,
        t,
        accent,
    )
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
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.start_duplicate_scan());

    let cancel_scan = components::button(
        "dup-cancel-scan",
        "取消扫描",
        "取消扫描",
        false,
        dup.is_scanning,
        t,
        accent,
    )
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.duplicate_cancel_scan());

    let selected_in_order = dup
        .flattened_ids()
        .into_iter()
        .filter(|id| dup.selected_ids.contains(id))
        .count();
    let can_merge = selected_in_order >= 2;
    let current_in_manual = dup
        .current_item
        .is_some_and(|id| dup.manual.group_for(id).is_some());
    let merge = components::button(
        "dup-merge",
        "合并所选",
        "合并所选",
        false,
        can_merge,
        t,
        accent,
    )
    .h(24.0)
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.duplicate_merge_selected());
    let unmerge = components::button(
        "dup-unmerge",
        "取消合并",
        "取消合并",
        false,
        !dup.selected_ids.is_empty(),
        t,
        accent,
    )
    .h(24.0)
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.duplicate_unmerge_selected());
    let set_keep = components::button(
        "dup-set-keep",
        "设为保留",
        "设为保留",
        false,
        current_in_manual,
        t,
        accent,
    )
    .h(24.0)
    .on_press(|s: &mut AppState, _tx: &mut Tx| {
        if let Some(id) = s.duplicate.as_ref().and_then(|d| d.current_item) {
            s.duplicate_set_keep(id);
        }
    });
    let reveal = components::button(
        "dup-reveal",
        "定位到浏览区",
        "定位到浏览区",
        false,
        dup.current_item.is_some(),
        t,
        accent,
    )
    .h(24.0)
    .on_press(|s: &mut AppState, tx: &mut Tx| s.duplicate_reveal_current(tx));
    let checked_count = dup.checked_ids().len();
    let remove = components::button(
        "dup-remove",
        "移出资源库",
        format!("移出资源库（{}）", checked_count),
        true,
        checked_count > 0,
        t,
        accent,
    )
    .h(24.0)
    .on_press(|s: &mut AppState, tx: &mut Tx| s.duplicate_remove_checked(tx));

    let mut left = col()
        .key("duplicates-results-pane")
        .role("region")
        .label("查重结果")
        .w(width)
        .h_full()
        .min_h(0.0)
        .gap(6.0)
        .padding(8.0)
        .fill(t.card)
        .border(1.0, t.card_border)
        .radius(radius::SM)
        .child(
            row()
                .w_full()
                .items_center()
                .gap(6.0)
                .child(
                    text(format!("文件夹：{}", dup.scope_folder))
                        .key("dup-title")
                        .font(type_::TITLE)
                        .color(t.text)
                        .truncate()
                        .grow(1.0),
                )
                .child(tolerance_combo)
                .child(include_subfolders)
                .child(compare_thumbnails)
                .child(rescan)
                .child(cancel_scan),
        )
        .child(
            row()
                .w_full()
                .items_center()
                .gap(6.0)
                .child(
                    text(if dup.result.is_some() && !dup.is_scanning {
                        dup.summary_text()
                    } else {
                        "等待扫描".to_string()
                    })
                    .key("dup-summary")
                    .font(type_::LABEL)
                    .color(t.text_secondary)
                    .truncate()
                    .grow(1.0),
                )
                .child(
                    text(dup.selection_text())
                        .key("dup-selection-text")
                        .font(type_::LABEL)
                        .color(accent),
                ),
        )
        .child(
            row()
                .w_full()
                .items_center()
                .gap(6.0)
                .child(merge)
                .child(unmerge)
                .child(set_keep)
                .child(el().grow(1.0))
                .child(reveal)
                .child(remove),
        );

    if dup.is_scanning {
        left = left.child(
            col()
                .key("dup-scanning")
                .w_full()
                .grow(1.0)
                .center()
                .gap(8.0)
                .child(
                    text(dup.scan_text.clone())
                        .key("dup-scan-text")
                        .font(type_::BODY)
                        .color(t.text),
                )
                .child(components::progress_bar(
                    "dup-scan-progress",
                    dup.scan_percent,
                    false,
                    t,
                    accent,
                ))
                .child(
                    text(format!("{:.0}%", dup.scan_percent))
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                ),
        );
        return left;
    }

    if let Some(error) = &dup.scan_error {
        left = left.child(
            text(error.clone())
                .key("dup-scan-error")
                .font(type_::BODY)
                .color(crate::theme::danger(dark))
                .wrap(),
        );
    }
    if dup.scan_cancelled {
        left = left.child(
            text("已取消扫描")
                .key("dup-scan-cancelled")
                .font(type_::BODY)
                .color(t.text_secondary),
        );
    }

    if dup.result.is_none() || dup.groups.is_empty() {
        left = left.child(
            col()
                .key("dup-empty")
                .w_full()
                .grow(1.0)
                .center()
                .gap(6.0)
                .child(
                    text(if dup.result.is_some() {
                        "没有找到疑似重复的视频。"
                    } else {
                        "点击「重新扫描」开始按时长查重。"
                    })
                    .font(type_::BODY)
                    .color(t.text_secondary),
                ),
        );
        return left;
    }

    let mut list = col().key("dup-groups").w_full().gap(8.0);
    for (index, group_state) in dup.groups.iter().enumerate() {
        let group = &group_state.group;
        let is_manual = group.visual_kind == DuplicateGroupVisualKind::Manual;
        let visual_text = match group.visual_kind {
            DuplicateGroupVisualKind::NotCompared => "未比对画面",
            DuplicateGroupVisualKind::SamePicture => "画面一致",
            DuplicateGroupVisualKind::SinglePicture => "画面不同",
            DuplicateGroupVisualKind::Manual => "手动合并",
        };
        let title = format!(
            "{} 开始 · {} · {} 个{} · 最大差 {}ms",
            format_rules::format_duration_millis(group.anchor_ms()),
            visual_text,
            group.items.len(),
            if is_manual { "（手动合并）" } else { "" },
            group.max_delta_ms()
        );
        let header = row()
            .key(format!("dup-group-{index}"))
            .role("button")
            .label(title.clone())
            .checked(group_state.is_expanded)
            .w_full()
            .h(28.0)
            .px(8.0)
            .gap(6.0)
            .items_center()
            .radius(radius::SM)
            .fill(t.control_off)
            .hover_fill(t.hover)
            .cursor(Cursor::Pointer)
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
                    .font(type_::LABEL)
                    .color(if is_manual { accent } else { t.text })
                    .truncate()
                    .grow(1.0),
            );
        let mut group_col = col()
            .key(format!("dup-group-card-{index}"))
            .w_full()
            .gap(4.0)
            .radius(radius::SM)
            .border(1.0, t.card_border)
            .padding(4.0)
            .child(header);
        if group_state.is_expanded {
            for candidate in &group.items {
                group_col = group_col.child(build_candidate_row(
                    s, dup, group, candidate, t, accent, dark, blue, red,
                ));
            }
        }
        list = list.child(group_col);
    }

    left.child(
        col()
            .key("dup-results-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(rune::ScrollSpec {
                stick_bottom: false,
            })
            .child(list),
    )
}

#[allow(clippy::too_many_arguments)]
fn build_candidate_row(
    s: &AppState,
    dup: &crate::app_state::DuplicateWindowState,
    group: &frameshelf_core::models::DuplicateGroup,
    candidate: &frameshelf_core::models::DuplicateCandidate,
    t: tok::Theme,
    accent: Color,
    dark: bool,
    blue: Color,
    red: Color,
) -> El {
    let id = candidate.record.id;
    let checked = dup.checked_for(group, candidate);
    let is_keep = candidate.is_suggested_keep;
    let is_current = dup.current_item == Some(id);
    let is_selected = dup.selected_ids.contains(&id);
    let alone = group.visual_kind == DuplicateGroupVisualKind::SinglePicture;

    let keep_size = group
        .items
        .iter()
        .find(|item| item.is_suggested_keep)
        .map(|item| item.record.size_bytes)
        .unwrap_or(candidate.record.size_bytes);
    let smaller = (keep_size - candidate.record.size_bytes).max(0);
    let similarity = duplicate_service::image_similarity_percent(group, candidate);
    let visually_different = duplicate_service::shows_visually_different_badge(group, candidate);

    let folder = if candidate.record.folder.is_empty() {
        "资源库根目录"
    } else {
        candidate.record.folder.as_str()
    };
    let mut info = format!(
        "{:.1} 秒 · {} · {} · {}",
        candidate.duration_ms as f64 / 1000.0,
        format_rules::format_resolution(candidate.width, candidate.height),
        format_rules::format_size(candidate.record.size_bytes),
        folder,
    );
    if is_keep {
        info.push_str(" · 建议保留");
    } else if alone {
        info.push_str(" · 无重复");
    } else if smaller > 0 {
        info.push_str(&format!(
            " · 比保留项小 {}",
            format_rules::format_size(smaller)
        ));
    }
    if let Some(percent) = similarity
        && !alone
    {
        info.push_str(&format!(" · 画面相似度 {percent}%"));
    }

    let mut badges = row().gap(4.0).items_center();
    if is_keep {
        badges = badges.child(text("建议保留").font(type_::LABEL).color(blue));
    } else if alone {
        badges = badges.child(text("无重复").font(type_::LABEL).color(t.text_secondary));
    }
    if visually_different {
        badges = badges.child(text("画面不同").font(type_::LABEL).color(red));
    }

    let thumb = if let Some(pixels) = s.thumbs.get(id) {
        el().key(format!("dup-thumb-{id}"))
            .size(96.0, 54.0)
            .radius(radius::SM)
            .pixels_fit(pixels, SurfaceFit::Fill)
    } else if s.thumbs.is_failed(id) {
        el().key(format!("dup-thumb-{id}"))
            .size(96.0, 54.0)
            .radius(radius::SM)
            .fill(t.control_track)
            .center()
            .child(text("无法预览").font(type_::LABEL).color(t.text_secondary))
    } else {
        el().key(format!("dup-thumb-{id}"))
            .size(96.0, 54.0)
            .radius(radius::SM)
            .fill(t.control_track)
            .center()
            .child(text("缩略图").font(type_::LABEL).color(t.text_secondary))
    };

    let checkbox = components::checkbox(
        format!("dup-check-{id}"),
        format!("勾选移出 {}", candidate.record.file_name),
        "",
        checked,
        t,
        accent,
    )
    .on_press(move |s: &mut AppState, _tx: &mut Tx| s.duplicate_toggle_checked(id));

    let row_bg = if is_keep {
        crate::theme::keep_row_fill(dark)
    } else if checked {
        crate::theme::remove_row_fill(dark)
    } else {
        t.card
    };
    let border_color = if is_current {
        blue
    } else if is_selected {
        accent
    } else {
        t.card_border
    };
    let border_width = if is_selected { 2.0 } else { 1.0 };

    row()
        .key(format!("dup-row-{id}"))
        .role("option")
        .label(candidate.record.file_name.clone())
        .checked(is_selected)
        .w_full()
        .min_h(62.0)
        .gap(0.0)
        .items_center()
        .radius(radius::SM)
        .fill(row_bg)
        .border(border_width, border_color)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut AppState, tx: &mut Tx| {
            let mods = tx.mods();
            s.duplicate_row_click(id, mods.ctrl || mods.cmd, mods.shift);
        })
        .on_double_press(move |s: &mut AppState, tx: &mut Tx| s.duplicate_open_external(id, tx))
        .child(el().w(3.0).h_full().fill(if is_keep {
            blue
        } else if checked {
            red
        } else {
            Color::TRANSPARENT
        }))
        .child(
            row()
                .grow(1.0)
                .padding(6.0)
                .gap(8.0)
                .items_center()
                .child(checkbox)
                .child(thumb)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text(candidate.record.file_name.clone())
                                .key(format!("dup-name-{id}"))
                                .font(type_::LABEL)
                                .color(t.text)
                                .truncate(),
                        )
                        .child(
                            text(info)
                                .font(type_::LABEL)
                                .color(t.text_secondary)
                                .truncate(),
                        )
                        .child(badges),
                ),
        )
}

fn build_preview_pane(
    s: &AppState,
    dup: &crate::app_state::DuplicateWindowState,
    width: f32,
    t: tok::Theme,
    accent: Color,
    dark: bool,
) -> El {
    let _ = dark;
    let title = dup
        .current_candidate()
        .map(|candidate| candidate.record.file_name.clone())
        .unwrap_or_else(|| "预览".to_string());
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
        .radius(radius::SM)
        .child(
            row()
                .w_full()
                .items_center()
                .gap(6.0)
                .child(
                    text(title)
                        .key("preview-title")
                        .font(type_::LABEL)
                        .color(t.text)
                        .truncate()
                        .grow(1.0),
                )
                .child(
                    text(format!(
                        "倍速 {}",
                        frameshelf_core::rules::playback_rates::format(dup.preview.playback_rate)
                    ))
                    .font(type_::LABEL)
                    .color(t.text_secondary),
                ),
        );

    let Some(candidate) = dup.current_candidate() else {
        return pane.child(
            text("选择一行以预览")
                .key("dup-preview-hint")
                .font(type_::BODY)
                .color(t.text_secondary),
        );
    };
    let id = candidate.record.id;

    if dup.preview.show_video {
        pane = pane.child(if let Some(slot) = dup.preview.native_view.as_ref() {
            el().key("preview-native-view")
                .role("region")
                .label("视频画面")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .radius(radius::SM)
                .fill(crate::theme::rgba(0.04, 0.04, 0.05, 1.0))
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
                .radius(radius::SM)
                .fill(crate::theme::rgba(0.04, 0.04, 0.05, 1.0))
                .child(text("视频画面").font(type_::TITLE).color(Color::WHITE))
        });
    } else if let Some(pixels) = s.thumbs.get(id) {
        pane = pane.child(
            el().key("preview-cover")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .pixels_fit(pixels, SurfaceFit::Fit),
        );
    } else {
        pane = pane.child(
            col()
                .key("preview-cover")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .center()
                .radius(radius::SM)
                .fill(t.control_track)
                .child(
                    text("封面加载中…")
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                ),
        );
    }

    let is_playing = dup.preview.is_playing;
    let play_button = components::button(
        "play-toggle",
        if is_playing {
            "暂停播放"
        } else {
            "播放视频"
        },
        if is_playing { "暂停" } else { "播放" },
        true,
        candidate.record.kind == MediaKind::Video,
        t,
        accent,
    )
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
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.duplicate_preview_stop());
    let time_text = format!(
        "{} / {}",
        format_rules::format_time(dup.preview.position_ms),
        format_rules::format_time(dup.preview.duration_ms)
    );
    let final_pane = pane.child(
        col()
            .key("dup-preview-controls")
            .w_full()
            .gap(6.0)
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .items_center()
                    .child(play_button)
                    .child(stop_button)
                    .child(
                        text(time_text)
                            .key("time-text")
                            .font(type_::LABEL)
                            .color(t.text),
                    ),
            )
            .child(
                text("Space 播放/暂停 · ↑/↓ 换行 · ←/→ ±5 秒 · Esc 关闭")
                    .font(type_::LABEL)
                    .color(t.text_secondary)
                    .wrap(),
            ),
    );
    if let Some(message) = &dup.preview.message {
        final_pane.child(
            text(message.clone())
                .key("dup-preview-message")
                .font(type_::LABEL)
                .color(crate::theme::danger(dark))
                .wrap(),
        )
    } else {
        final_pane
    }
}

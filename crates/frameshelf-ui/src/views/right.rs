//! Right column: preview (top) and detail (bottom).

use frameshelf_core::rules::{format as format_rules, playback_rates};
use rune::tok::{Theme, radius, type_};
use rune::{
    Color, Cursor, Drag, El, KeyEvent, Phase, PopupMenu, SurfaceFit, Tx, col, el, row, text,
};

use crate::app_state::AppState;
use crate::components;

#[allow(clippy::too_many_arguments)]
pub fn build_right_column(
    s: &AppState,
    width: f32,
    top_height: f32,
    bottom_height: f32,
    t: Theme,
    accent: Color,
    dark: bool,
    splitter: El,
) -> El {
    col()
        .key("pane-right")
        .role("region")
        .label("预览与详情")
        .w(width)
        .h_full()
        .min_h(0.0)
        .child(build_preview(s, width, top_height, t, accent, dark))
        .child(splitter)
        .child(build_detail(s, bottom_height, t, accent, dark))
}

fn build_preview(s: &AppState, width: f32, height: f32, t: Theme, accent: Color, dark: bool) -> El {
    // Approximate the image area available below the title/controls for
    // zoom/pan clamping (clamped to a sensible minimum).
    let image_area = (
        (width - 20.0).max(40.0),
        (height - if s.preview.is_video { 120.0 } else { 48.0 }).max(40.0),
    );
    s.layout_probe.preview_image_size.set(image_area);
    let item = s.primary_item();
    let title = item
        .map(|item| item.record.file_name.clone())
        .unwrap_or_else(|| "预览".to_string());

    let speed_combo = el()
        .key("speed-combo")
        .role("combobox")
        .label("播放倍速")
        .focusable(true)
        .cursor(Cursor::Pointer)
        .h(24.0)
        .px(8.0)
        .center()
        .radius(radius::SM)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .on_press(|s: &mut AppState, tx: &mut Tx| {
            let entries: Vec<(String, String)> = playback_rates::SUPPORTED
                .iter()
                .map(|rate| (rate.to_string(), playback_rates::format(*rate)))
                .collect();
            let selected = playback_rates::normalize(s.preview.playback_rate).to_string();
            tx.popup_menu(
                PopupMenu::picker(entries, &selected),
                "speed-combo",
                |s: &mut AppState, picked, tx| {
                    if let Some(id) = picked
                        && let Ok(rate) = id.parse::<f64>()
                    {
                        s.preview_set_speed(rate);
                    }
                    tx.focus("pane-preview", true);
                },
            );
        })
        .child(
            text(format!(
                "倍速 {} ▾",
                playback_rates::format(s.preview.playback_rate)
            ))
            .font(type_::LABEL)
            .color(t.text),
        );

    let add_marker = components::button(
        "add-marker",
        "添加标记",
        "＋ 添加标记",
        false,
        s.preview.is_video
            && s.preview.show_video
            && !s.preview.is_missing
            && s.preview.marker_editing_enabled,
        t,
        accent,
    )
    .h(24.0)
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.request_add_marker());

    let animation_button = s.preview.animation.as_ref().map(|animation| {
        components::button(
            "animation-toggle",
            if animation.is_playing {
                "暂停动图"
            } else {
                "播放动图"
            },
            if animation.is_playing {
                "暂停动图"
            } else {
                "播放动图"
            },
            false,
            true,
            t,
            accent,
        )
        .h(24.0)
        .on_press(|s: &mut AppState, tx: &mut Tx| {
            s.preview_toggle_animation();
            tx.live_only();
        })
    });

    let mut panel = components::panel("pane-preview", "预览", t)
        .w_full()
        .h(height)
        .min_h(0.0)
        .padding(10.0)
        .gap(6.0)
        .focusable(true)
        .on_key(|s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| s.handle_preview_key(ev, tx))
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
                .children(animation_button)
                .child(speed_combo)
                .child(add_marker),
        );

    let Some(item) = item else {
        return panel.child(
            text("选择一个媒体以预览")
                .key("preview-hint")
                .font(type_::BODY)
                .color(t.text_secondary)
                .wrap(),
        );
    };
    let id = item.record.id;
    let is_video = item.record.kind == frameshelf_core::models::MediaKind::Video;

    let mut content = col()
        .key("preview-content")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0);

    if let Some(message) = &s.preview.message {
        content = content.child(
            text(message.clone())
                .key("preview-message")
                .font(type_::BODY)
                .color(crate::theme::danger(dark))
                .wrap(),
        );
    }

    if is_video {
        if s.preview.show_video {
            content = content.child(if let Some(slot) = s.preview.native_view.as_ref() {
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
        } else if s.preview.is_missing {
            content = content.child(
                col()
                    .key("preview-cover")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .center()
                    .radius(radius::SM)
                    .fill(crate::theme::missing_fill(dark))
                    .border(1.0, crate::theme::missing_border(dark))
                    .child(
                        text("原文件丢失")
                            .font(type_::TITLE)
                            .color(crate::theme::missing_border(dark)),
                    ),
            );
        } else {
            let cover = match s.thumbs.get(id) {
                Some(pixels) => el()
                    .key("preview-cover")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .pixels_fit(pixels, SurfaceFit::Fit),
                None => col()
                    .key("preview-cover")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .center()
                    .radius(radius::SM)
                    .fill(t.control_track)
                    .child(
                        text(if s.thumbs.is_failed(id) {
                            "无法生成封面"
                        } else {
                            "封面加载中…（点击播放）"
                        })
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                    ),
            };
            content = content.child(cover);
        }
        content = content
            .child(build_playback_controls(s, t, accent))
            .child(build_marker_strip(s, t, accent, dark));
    } else if s.preview.is_loading {
        content = content.child(
            col()
                .key("preview-image-placeholder")
                .w_full()
                .grow(1.0)
                .center()
                .child(text("加载中…").font(type_::BODY).color(t.text_secondary)),
        );
    } else if let Some(pixels) = s.preview.display_pixels() {
        content = content.child(build_image_surface(s, pixels, t, dark));
    } else {
        content = content.child(
            col()
                .key("preview-image-placeholder")
                .w_full()
                .grow(1.0)
                .center()
                .child(
                    text(if let Some(message) = &s.preview.message {
                        message.clone()
                    } else {
                        "暂无图片预览".to_string()
                    })
                    .font(type_::BODY)
                    .color(t.text_secondary),
                ),
        );
    }
    panel = panel.child(content);
    panel
}

fn build_image_surface(s: &AppState, pixels: &rune::Pixels, t: Theme, dark: bool) -> El {
    let _ = (t, dark);
    col()
        .key("preview-image")
        .role("img")
        .label("图片预览")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .clip_rounded(radius::SM)
        .fill(crate::theme::rgba(0.04, 0.04, 0.05, 1.0))
        .cursor(Cursor::Pointer)
        .on_wheel(|s: &mut AppState, ev: rune::WheelEvent, tx: &mut Tx| {
            if s.preview.is_thumbnail {
                return false;
            }
            let factor = if ev.dy < 0.0 { 1.25 } else { 0.8 };
            s.preview_zoom_by(factor);
            tx.live_only();
            true
        })
        .on_double_press(|s: &mut AppState, _tx: &mut Tx| {
            s.preview_toggle_fit();
        })
        .on_drag(
            |s: &mut AppState, drag: &mut Drag, tx: &mut Tx| match drag.phase {
                Phase::Down => {
                    let offset = s.preview.offset.get();
                    drag.set_data_rect([offset[0], offset[1], 0.0, 0.0]);
                }
                Phase::Move => {
                    let start = drag.data_rect();
                    s.preview_set_offset([start[0] + drag.dx, start[1] + drag.dy]);
                    tx.live_only();
                }
                Phase::Up => {
                    tx.live_only();
                }
            },
        )
        .child(
            el().key("preview-image-surface")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .pixels_fit(pixels, SurfaceFit::Fit)
                .live_scale(&s.preview.zoom)
                .live_offset(&s.preview.offset),
        )
}

fn build_playback_controls(s: &AppState, t: Theme, accent: Color) -> El {
    let duration = s.preview.duration_ms.max(0);
    let fraction = if duration > 0 {
        (s.preview.position_ms as f32 / duration as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let play_caption = if s.preview.show_video && s.preview.is_playing {
        "暂停"
    } else {
        "播放"
    };
    let play_label = if s.preview.show_video && s.preview.is_playing {
        "暂停播放"
    } else {
        "播放视频"
    };
    let play_button = components::button(
        "play-toggle",
        play_label,
        play_caption,
        true,
        s.preview.is_video && !s.preview.is_missing,
        t,
        accent,
    )
    .h(26.0)
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.preview_play_pause());
    let stop_button = components::button(
        "stop-button",
        "停止播放",
        "停止",
        false,
        s.preview.show_video,
        t,
        accent,
    )
    .h(26.0)
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.preview_stop());

    let seek_slider = el()
        .key("seek-slider")
        .role("slider")
        .label("播放进度")
        .focusable(true)
        .w(150.0)
        .h(20.0)
        .range_value(fraction as f64 * 1000.0, 0.0, 1000.0)
        .range_step(10.0)
        .on_step(|s: &mut AppState, delta: i32, _tx: &mut Tx| {
            s.preview_seek_relative(i64::from(delta) * 500);
        })
        .child(
            el().w(150.0)
                .h(8.0)
                .radius(4.0)
                .fill(t.control_track)
                .child(el().w(150.0 * fraction).h(8.0).radius(4.0).fill(accent)),
        );

    let volume_slider = el()
        .key("volume-slider")
        .role("slider")
        .label("音量")
        .focusable(true)
        .w(70.0)
        .h(20.0)
        .range_value(s.preview.volume as f64, 0.0, 100.0)
        .range_step(5.0)
        .on_step(|s: &mut AppState, delta: i32, _tx: &mut Tx| s.preview_adjust_volume(delta * 5))
        .child(
            el().w(70.0).h(8.0).radius(4.0).fill(t.control_track).child(
                el().w(70.0 * s.preview.volume as f32 / 100.0)
                    .h(8.0)
                    .radius(4.0)
                    .fill(accent),
            ),
        );

    let mute_button = components::button(
        "mute-toggle",
        "静音开关",
        if s.preview.is_muted {
            "取消静音"
        } else {
            "静音"
        },
        s.preview.is_muted,
        true,
        t,
        accent,
    )
    .h(26.0)
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.toggle_preview_mute());

    let time_text = text("")
        .key("time-text")
        .font(type_::LABEL)
        .color(t.text)
        .w(96.0)
        .live_text(&s.preview.time_live);

    col()
        .key("preview-controls")
        .w_full()
        .gap(6.0)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .items_center()
                .child(play_button)
                .child(stop_button)
                .child(seek_slider)
                .child(time_text),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .child(volume_slider)
                .child(mute_button)
                .child(
                    text(format!("音量 {}%", s.preview.volume))
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                )
                .child(
                    text(format!("时长 {}", format_rules::format_time(duration)))
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                ),
        )
}

fn build_marker_strip(s: &AppState, t: Theme, accent: Color, dark: bool) -> El {
    if !s.preview.marker_editing_enabled {
        return row().h(0.0);
    }
    let mut strip = col()
        .key("marker-strip")
        .w_full()
        .gap(4.0)
        .child(components::section_heading("进度标记", t));

    let markers = s.preview.markers.clone();
    let mut dots = row().w_full().gap(6.0).items_center();
    if markers.is_empty() {
        dots = dots.child(text("暂无标记").font(type_::LABEL).color(t.text_secondary));
    }
    for marker in &markers {
        let marker_id = marker.id;
        let position_text = format_rules::format_time(marker.position_ms);
        dots = dots.child(
            el().key(format!("marker-dot-{marker_id}"))
                .role("button")
                .label(format!("标记 {position_text}"))
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .size(12.0, 12.0)
                .radius(6.0)
                .fill(accent)
                .on_press(move |s: &mut AppState, _tx: &mut Tx| s.jump_to_marker(marker_id)),
        );
    }

    let mut blocks = row().w_full().flex_wrap().gap(6.0);
    for marker in &markers {
        let marker_id = marker.id;
        let label = if marker.note.is_empty() {
            format_rules::format_time(marker.position_ms)
        } else {
            format!(
                "{} {}",
                format_rules::format_time(marker.position_ms),
                marker.note
            )
        };
        blocks = blocks.child(
            row()
                .key(format!("marker-{marker_id}"))
                .role("button")
                .label(label.clone())
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .h(24.0)
                .px(6.0)
                .gap(4.0)
                .items_center()
                .radius(radius::SM)
                .fill(t.control_off)
                .hover_fill(t.hover)
                .on_press(move |s: &mut AppState, _tx: &mut Tx| s.jump_to_marker(marker_id))
                .child(text(label).font(type_::LABEL).color(t.text).truncate())
                .child(
                    components::button("edit-marker", "编辑标记备注", "✎", false, true, t, accent)
                        .key(format!("edit-marker-{marker_id}"))
                        .h(18.0)
                        .px(4.0)
                        .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                            s.request_edit_marker(marker_id)
                        }),
                )
                .child(
                    components::button("delete-marker", "删除标记", "×", false, true, t, accent)
                        .key(format!("delete-marker-{marker_id}"))
                        .h(18.0)
                        .px(4.0)
                        .on_press(move |s: &mut AppState, _tx: &mut Tx| s.delete_marker(marker_id)),
                ),
        );
    }

    strip = strip.child(dots).child(blocks);
    if !s.preview.show_video || s.preview.is_missing {
        strip = strip.child(
            text("点击播放后可在当前进度添加标记")
                .font(type_::LABEL)
                .color(crate::theme::warning(dark)),
        );
    }
    strip
}

fn build_detail(s: &AppState, height: f32, t: Theme, accent: Color, dark: bool) -> El {
    let panel = components::panel("pane-detail", "详情", t)
        .w_full()
        .h(height)
        .min_h(0.0)
        .padding(10.0)
        .child(components::section_heading("详情", t));

    let Some(item) = s.primary_item() else {
        return panel.child(
            text("未选择媒体")
                .key("detail-empty")
                .font(type_::BODY)
                .color(t.text_secondary),
        );
    };
    let record = item.record.clone();
    let selected_count = s.browse.selection.selected_count();
    let multi = selected_count > 1;
    let metadata_loading = s.browse.metadata_loading == Some(record.id);
    let metadata = item.metadata.clone();

    let mut content = col()
        .key("detail-content")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0);

    if multi {
        content = content.child(
            text(format!("已选择 {selected_count} 个媒体"))
                .key("detail-selection-count")
                .font(type_::TITLE)
                .color(accent),
        );
    }

    if !multi {
        let file_fields: Vec<(&'static str, String)> = vec![
            ("文件名", record.file_name.clone()),
            (
                "类型",
                format!(
                    "{}（{}）",
                    AppState::format_media_kind(record.kind),
                    record
                        .file_name
                        .rsplit_once('.')
                        .map(|(_, ext)| ext.to_uppercase())
                        .unwrap_or_default()
                ),
            ),
            ("大小", format_rules::format_size(record.size_bytes)),
            ("修改时间", short_timestamp(&record.last_write_time)),
            (
                "位置",
                if record.location_kind == frameshelf_core::models::MediaLocationKind::Library {
                    "库内文件".to_string()
                } else {
                    "外部引用".to_string()
                },
            ),
            ("路径", record.stored_path.clone()),
        ];

        let mut info_grid = col().key("detail-file-info").w_full().gap(3.0);
        for (label, value) in file_fields {
            info_grid = info_grid.child(
                row()
                    .w_full()
                    .gap(6.0)
                    .items_center()
                    .child(components::field_label(label, t))
                    .child(
                        text(value)
                            .font(type_::BODY)
                            .color(t.text)
                            .truncate()
                            .grow(1.0)
                            .help(label),
                    ),
            );
        }
        info_grid = info_grid.child(
            row()
                .w_full()
                .gap(6.0)
                .items_center()
                .child(components::field_label("文件夹", t))
                .child(
                    text(AppState::record_folder_label(&record).to_string())
                        .key("detail-folder-label")
                        .font(type_::BODY)
                        .color(t.text)
                        .truncate()
                        .grow(1.0),
                ),
        );
        if AppState::record_can_reveal(&record) {
            let record_for_reveal = record.clone();
            info_grid = info_grid.child(
                components::button(
                    "reveal-folder-button",
                    "定位到文件夹",
                    "定位到文件夹",
                    false,
                    true,
                    t,
                    accent,
                )
                .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                    s.reveal_in_browser(record_for_reveal.id);
                }),
            );
        }

        let (resolution, duration, video_codec, audio_codec, bitrate, frame_rate) =
            if metadata_loading {
                (
                    "读取中…".to_string(),
                    "读取中…".to_string(),
                    "读取中…".to_string(),
                    "读取中…".to_string(),
                    "读取中…".to_string(),
                    "读取中…".to_string(),
                )
            } else if let Some(meta) = &metadata {
                (
                    format_rules::format_resolution(meta.width, meta.height),
                    meta.duration_ms
                        .map(format_rules::format_duration_millis)
                        .unwrap_or_else(|| "—".to_string()),
                    meta.video_codec
                        .clone()
                        .filter(|v| !v.trim().is_empty())
                        .unwrap_or_else(|| "—".to_string()),
                    meta.audio_codec
                        .clone()
                        .filter(|v| !v.trim().is_empty())
                        .unwrap_or_else(|| "—".to_string()),
                    format_rules::format_bitrate(meta.bitrate),
                    format_rules::format_frame_rate(meta.frame_rate),
                )
            } else {
                (
                    "—".to_string(),
                    "—".to_string(),
                    "—".to_string(),
                    "—".to_string(),
                    "—".to_string(),
                    "—".to_string(),
                )
            };
        let media_fields = vec![
            ("宽 / 高", resolution),
            ("时长", duration),
            ("视频编码", video_codec),
            ("音频编码", audio_codec),
            ("码率", bitrate),
            ("帧率", frame_rate),
        ];
        let mut media_grid = col().key("detail-media-info").w_full().gap(3.0);
        for (label, value) in media_fields {
            media_grid = media_grid.child(
                row()
                    .w_full()
                    .gap(6.0)
                    .items_center()
                    .child(components::field_label(label, t))
                    .child(
                        text(value)
                            .key(format!("detail-field-{label}"))
                            .font(type_::BODY)
                            .color(t.text)
                            .truncate()
                            .grow(1.0),
                    ),
            );
        }
        let media_col = col()
            .key("detail-media-col")
            .w_full()
            .gap(3.0)
            .child(components::section_heading("媒体信息", t))
            .child(media_grid);
        content = content
            .child(
                row()
                    .key("detail-info-columns")
                    .w_full()
                    .gap(8.0)
                    .equal_columns(2)
                    .child(info_grid)
                    .child(media_col),
            )
            .child(components::divider(t));
    }

    let rating = s.primary_rating();
    let mut stars = row().key("detail-rating-row").gap(2.0).items_center();
    for star in 1..=5 {
        let filled = star <= rating;
        stars = stars.child(
            el().key(format!("rating-star-{star}"))
                .role("button")
                .label(format!("{star} 星"))
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .size(24.0, 24.0)
                .center()
                .radius(4.0)
                .hover_fill(t.hover)
                .on_press(move |s: &mut AppState, _tx: &mut Tx| s.click_rating_star(star))
                .child(
                    text(if filled { "★" } else { "☆" })
                        .font(type_::TITLE)
                        .color(if filled {
                            crate::theme::warning(dark)
                        } else {
                            t.text_secondary
                        }),
                ),
        );
    }
    let has_note = !s.settings.rating_note.trim().is_empty();
    let note_button = components::button(
        "rating-note-button",
        "评分备注",
        if has_note {
            "评分备注 ●"
        } else {
            "评分备注"
        },
        false,
        true,
        t,
        accent,
    )
    .help(s.rating_note_hint())
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.open_rating_note_dialog());
    content = content.child(components::divider(t)).child(
        row()
            .key("detail-rating")
            .w_full()
            .gap(6.0)
            .items_center()
            .child(components::section_heading("评分", t))
            .child(stars)
            .child(
                text(s.rating_summary())
                    .key("rating-summary")
                    .font(type_::LABEL)
                    .color(t.text_secondary),
            )
            .child(el().grow(1.0))
            .child(note_button),
    );

    let assigned = s.assigned_tags();
    let mut tags_row = row().w_full().flex_wrap().gap(6.0);
    if !s.browse.selection.selected.is_empty() {
        for (tag, is_partial) in assigned.clone() {
            let tag_id = tag.id;
            let caption = if is_partial {
                format!("{}（部分）", tag.name)
            } else {
                tag.name.clone()
            };
            tags_row = tags_row.child(
                row()
                    .key(format!("tag-chip-{tag_id}"))
                    .role("listitem")
                    .label(format!("标签 {}", tag.name))
                    .h(24.0)
                    .px(8.0)
                    .gap(4.0)
                    .items_center()
                    .radius(12.0)
                    .fill(t.control_off)
                    .child(text(caption).font(type_::LABEL).color(t.text))
                    .child(
                        el().key(format!("tag-chip-remove-{tag_id}"))
                            .role("button")
                            .label(format!("移除标签 {}", tag.name))
                            .focusable(true)
                            .press_on_return()
                            .cursor(Cursor::Pointer)
                            .size(16.0, 16.0)
                            .center()
                            .radius(8.0)
                            .hover_fill(t.hover)
                            .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                                s.remove_tag_from_selected(tag_id)
                            })
                            .child(text("×").font(type_::LABEL).color(t.text_secondary)),
                    ),
            );
        }
    }
    let add_tags_enabled = !s.browse.selection.selected.is_empty() && !s.catalog.tags.is_empty();
    content = content
        .child(components::divider(t))
        .child(
            row()
                .w_full()
                .items_center()
                .gap(6.0)
                .child(components::section_heading("标签", t))
                .child(el().grow(1.0))
                .child(
                    components::button(
                        "add-tags-button",
                        "添加标签",
                        "＋ 添加标签",
                        false,
                        add_tags_enabled,
                        t,
                        accent,
                    )
                    .h(24.0)
                    .on_press(|s: &mut AppState, _tx: &mut Tx| s.open_add_tags_dialog()),
                ),
        )
        .child(tags_row);
    if s.browse.selection.selected.is_empty() {
        content = content.child(
            text("未选择媒体")
                .key("detail-tags-empty")
                .font(type_::LABEL)
                .color(t.text_secondary),
        );
    } else if s.catalog.tags.is_empty() {
        content = content.child(
            text("请先在标签管理中添加标签")
                .key("detail-tags-empty")
                .font(type_::LABEL)
                .color(t.text_secondary),
        );
    } else if assigned.is_empty() {
        content = content.child(
            text("还没有标签，点击「添加标签」标记当前媒体")
                .key("detail-tags-empty")
                .font(type_::LABEL)
                .color(t.text_secondary),
        );
    }

    panel.child(
        col()
            .key("detail-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(rune::ScrollSpec {
                stick_bottom: false,
            })
            .child(content),
    )
}

fn short_timestamp(value: &str) -> String {
    if value.len() >= 16 && value.as_bytes().get(10) == Some(&b'T') {
        format!("{} {}", &value[..10], &value[11..16])
    } else {
        value.to_string()
    }
}

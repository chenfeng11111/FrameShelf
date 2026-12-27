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
        .unwrap_or_else(|| "未选择媒体".to_string());
    let is_video = item.is_some() && s.preview.is_video;

    let animation_button = s.preview.animation.as_ref().map(|animation| {
        components::button(
            "animation-toggle",
            "播放 / 暂停动图",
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

    // Speed selector only applies to videos (legacy IsVideo visibility).
    let speed_controls = if is_video {
        let speed_combo = components::dropdown_trigger(
            "speed-combo",
            "combobox",
            "播放速度",
            playback_rates::format(s.preview.playback_rate),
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
        });
        let mut controls = row().gap(6.0).items_center().child(
            text("倍速")
                .font(type_::LABEL)
                .color(crate::theme::muted(dark)),
        );
        controls = controls.child(speed_combo);
        Some(controls)
    } else {
        None
    };

    let header = row()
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
        .children(animation_button)
        .children(speed_controls);

    let mut panel = components::panel("pane-preview", "预览", t)
        .w_full()
        .h(height)
        .min_h(0.0)
        .padding(10.0)
        .gap(6.0)
        .focusable(true)
        .on_key(|s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| s.handle_preview_key(ev, tx))
        .child(header);

    let Some(item) = item else {
        return panel.child(
            text("在中间选择一个图片或视频以预览。")
                .key("preview-hint")
                .font(type_::BODY)
                .color(crate::theme::muted(dark))
                .wrap(),
        );
    };
    let id = item.record.id;

    let mut content = col()
        .key("preview-content")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0);

    if is_video {
        let surface_fill = crate::theme::tile(dark);
        let surface_border = t.card_border;
        if s.preview.show_video {
            content = content.child(if let Some(slot) = s.preview.native_view.as_ref() {
                el().key("preview-native-view")
                    .role("region")
                    .label("视频画面")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .radius(radius::MD)
                    .clip_rounded(radius::MD)
                    .border(1.0, surface_border)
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
        } else if s.preview.is_missing {
            content = content.child(
                col()
                    .key("preview-cover")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .center()
                    .gap(6.0)
                    .radius(radius::MD)
                    .clip_rounded(radius::MD)
                    .fill(crate::theme::missing_fill(dark))
                    .border(1.0, crate::theme::missing_border(dark))
                    .child(
                        text("原文件丢失")
                            .font(type_::TITLE)
                            .color(crate::theme::danger(dark)),
                    ),
            );
        } else {
            let cover = match s.thumbs.get(id) {
                Some(pixels) => col()
                    .key("preview-cover")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .radius(radius::MD)
                    .clip_rounded(radius::MD)
                    .fill(surface_fill)
                    .border(1.0, surface_border)
                    .child(el().w_full().h_full().pixels_fit(pixels, SurfaceFit::Fit)),
                None => col()
                    .key("preview-cover")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .center()
                    .radius(radius::MD)
                    .fill(surface_fill)
                    .border(1.0, surface_border)
                    .child(
                        text(if s.thumbs.is_failed(id) {
                            "无法生成封面"
                        } else {
                            "封面加载中…"
                        })
                        .font(type_::LABEL)
                        .color(crate::theme::muted(dark)),
                    ),
            };
            content = content.child(cover);
        }
        if let Some(message) = &s.preview.message {
            content = content.child(
                text(message.clone())
                    .key("preview-message")
                    .font(type_::BODY)
                    .color(crate::theme::danger(dark))
                    .wrap(),
            );
        }
        content = content
            .child(build_playback_controls(s, t, accent, dark))
            .child(build_marker_strip(s, t, accent, dark));
    } else if s.preview.is_loading {
        content = content.child(
            col()
                .key("preview-image-placeholder")
                .w_full()
                .grow(1.0)
                .center()
                .child(
                    text("加载中…")
                        .font(type_::BODY)
                        .color(crate::theme::muted(dark)),
                ),
        );
    } else if let Some(pixels) = s.preview.display_pixels() {
        if let Some(message) = &s.preview.message {
            content = content.child(
                text(message.clone())
                    .key("preview-message")
                    .font(type_::BODY)
                    .color(crate::theme::danger(dark))
                    .wrap(),
            );
        }
        content = content.child(build_image_surface(s, pixels, t, dark));
    } else {
        content = content.child(
            col()
                .key("preview-image-placeholder")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .center()
                .gap(6.0)
                .radius(radius::MD)
                .fill(crate::theme::tile(dark))
                .border(1.0, t.card_border)
                .child(
                    text(if let Some(message) = &s.preview.message {
                        message.clone()
                    } else {
                        "暂无图片预览".to_string()
                    })
                    .font(type_::BODY)
                    .color(if s.preview.message.is_some() {
                        t.text_secondary
                    } else {
                        crate::theme::muted(dark)
                    })
                    .wrap(),
                ),
        );
    }
    panel = panel.child(content);
    panel
}

fn build_image_surface(s: &AppState, pixels: &rune::Pixels, t: Theme, dark: bool) -> El {
    col()
        .key("preview-image")
        .role("img")
        .label("图片预览")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .clip_rounded(radius::MD)
        .border(1.0, t.card_border)
        .fill(crate::theme::tile(dark))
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

fn build_playback_controls(s: &AppState, t: Theme, accent: Color, dark: bool) -> El {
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
        false,
        s.preview.is_video && !s.preview.is_missing,
        t,
        accent,
    )
    .w(52.0)
    .h(26.0)
    .px(0.0)
    .help("播放 / 暂停")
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
    .w(52.0)
    .h(26.0)
    .px(0.0)
    .help("停止播放")
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.preview_stop());

    let mut seek_slider = el()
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
        .help("播放进度（← / → 快退 / 快进 5 秒）")
        .on_step(|s: &mut AppState, delta: i32, _tx: &mut Tx| {
            s.preview_seek_relative(i64::from(delta) * 500);
        })
        .on_drag(|s: &mut AppState, d: &mut Drag, tx: &mut Tx| {
            let fraction = if d.w > 0.0 {
                (d.x / d.w).clamp(0.0, 1.0)
            } else {
                0.0
            };
            match d.phase {
                Phase::Down => {
                    if !s.preview.show_video || s.preview.duration_ms <= 0 {
                        return;
                    }
                    d.data = s.preview.position_ms as f32;
                    s.preview_drag_seek_to_fraction(fraction);
                    tx.live_only();
                }
                Phase::Move => {
                    if !s.preview.show_video || !s.preview.is_seeking || s.preview.duration_ms <= 0
                    {
                        return;
                    }
                    s.preview_drag_seek_to_fraction(fraction);
                    tx.live_only();
                }
                Phase::Up => {
                    if !s.preview.is_seeking {
                        return;
                    }
                    let original = d.data.round() as i64;
                    s.preview_end_drag_seek(d.cancelled(), original);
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
                        .live_w_frac(&s.preview.seek_live),
                ),
        );
    // Marker dots sit on the seek track; only dots are clickable.
    for marker in &s.preview.markers {
        let marker_id = marker.id;
        let position_text = format_rules::format_time(marker.position_ms);
        let dot_fraction = if duration > 0 {
            (marker.position_ms as f32 / duration as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        seek_slider = seek_slider.child(
            el().key(format!("marker-dot-{marker_id}"))
                .role("button")
                .label(format!("标记 {position_text}"))
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .size(10.0, 10.0)
                .radius(5.0)
                .fill(crate::theme::star(dark))
                .pin_frac(Some(dot_fraction), Some(0.25), None, None)
                .ml(-5.0)
                .help(format!("跳转到 {position_text}"))
                .on_press(move |s: &mut AppState, _tx: &mut Tx| s.jump_to_marker(marker_id)),
        );
    }

    let volume_slider = el()
        .key("volume-slider")
        .role("slider")
        .label("音量")
        .focusable(true)
        .preserve_focus_on_press(true)
        .w(76.0)
        .h(20.0)
        .items_center()
        .range_value(s.preview.volume as f64, 0.0, 100.0)
        .range_step(5.0)
        .help("音量（播放时 ↑ / ↓ 调节）")
        .on_step(|s: &mut AppState, delta: i32, _tx: &mut Tx| s.preview_adjust_volume(delta * 5))
        .on_drag(|s: &mut AppState, d: &mut Drag, tx: &mut Tx| {
            let fraction = if d.w > 0.0 {
                (d.x / d.w).clamp(0.0, 1.0)
            } else {
                0.0
            };
            match d.phase {
                Phase::Down => {
                    d.data = s.preview.volume as f32;
                    d.set_data_xy([if s.preview.is_muted { 1.0 } else { 0.0 }, 0.0]);
                    let muted_before = s.preview.is_muted;
                    s.preview_drag_set_volume(fraction);
                    if muted_before == s.preview.is_muted {
                        tx.live_only();
                    }
                }
                Phase::Move => {
                    let muted_before = s.preview.is_muted;
                    s.preview_drag_set_volume(fraction);
                    if muted_before == s.preview.is_muted {
                        tx.live_only();
                    }
                }
                Phase::Up => {
                    if d.cancelled() {
                        let original = d.data.round() as i32;
                        let muted = d.data_xy()[0] > 0.5;
                        s.preview_restore_volume(original, muted);
                        tx.live_only();
                    } else {
                        let muted_before = s.preview.is_muted;
                        s.preview_drag_set_volume(fraction);
                        s.preview_commit_volume();
                        if muted_before == s.preview.is_muted {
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
                    .live_w_frac(&s.preview.volume_live),
            ),
        );

    let mute_button = components::button(
        "mute-toggle",
        "静音",
        "静音",
        s.preview.is_muted,
        true,
        t,
        accent,
    )
    .h(26.0)
    .px(8.0)
    .help("静音")
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.toggle_preview_mute());

    let time_text = text("00:00 / 00:00")
        .key("time-text")
        .font(crate::theme::CAPTION_MEDIUM)
        .color(t.text_secondary)
        .ml(2.0)
        .mr(4.0)
        .live_text(&s.preview.time_live);

    row()
        .key("preview-controls")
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
        .child(volume_slider)
}

fn build_marker_strip(s: &AppState, t: Theme, accent: Color, dark: bool) -> El {
    if !s.preview.marker_editing_enabled || !s.preview.is_video {
        return row().h(0.0);
    }
    let can_add_marker = s.preview.is_video
        && s.preview.show_video
        && !s.preview.is_missing
        && s.preview.marker_editing_enabled;
    let add_marker = components::button(
        "add-marker",
        "添加标记",
        "＋ 添加标记",
        false,
        can_add_marker,
        t,
        accent,
    )
    .h(24.0)
    .px(9.0)
    .fill(accent.alpha(0.16))
    .border(
        1.0,
        if can_add_marker {
            accent
        } else {
            t.card_border
        },
    )
    .help("在当前播放进度添加标记，可填写备注；一个视频可以添加多个标记")
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.request_add_marker());

    let can_set_cover = s.preview.is_video
        && s.preview.show_video
        && !s.preview.is_missing
        && !s.preview.cover_capture_in_progress;
    let set_cover_caption = if s.preview.cover_capture_in_progress {
        "生成中…"
    } else {
        "设为封面"
    };
    let set_cover = components::button(
        "set-cover",
        "将当前播放画面设为视频封面",
        set_cover_caption,
        false,
        can_set_cover,
        t,
        accent,
    )
    .h(24.0)
    .px(9.0)
    .fill(accent.alpha(0.10))
    .border(1.0, t.card_border)
    .help("基于视频当前播放帧生成一张图片作为视频封面；单独存放，不会随缩略图缓存自动回收")
    .on_press(|s: &mut AppState, _tx: &mut Tx| s.request_set_video_cover());

    let mut strip = col().key("marker-strip").w_full().gap(6.0).child(
        row()
            .w_full()
            .items_center()
            .gap(6.0)
            .child(components::section_heading("进度标记", t).grow(1.0))
            .child(set_cover)
            .child(add_marker),
    );

    let markers = s.preview.markers.clone();
    if markers.is_empty() {
        strip = strip.child(
            text("播放或点击进度条定位到需要的位置，再点「＋ 添加标记」记录当前进度并填写备注；点击标记即可跳转。")
                .key("marker-hint")
                .font(crate::theme::MICRO)
                .color(crate::theme::muted(dark))
                .wrap(),
        );
        return strip;
    }

    let mut blocks = row().w_full().flex_wrap().gap(0.0);
    for marker in &markers {
        let marker_id = marker.id;
        let time_text = format_rules::format_time(marker.position_ms);
        let label = if marker.note.is_empty() {
            time_text.clone()
        } else {
            format!("{} {}", time_text, marker.note)
        };
        let mut chip = row()
            .key(format!("marker-{marker_id}"))
            .role("button")
            .label(label.clone())
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .h(26.0)
            .mr(6.0)
            .mb(6.0)
            .px(1.0)
            .gap(1.0)
            .items_center()
            .radius(radius::SM)
            .fill(accent.alpha(0.12))
            .border(1.0, t.card_border)
            .hover(t.hover)
            .press(t.press)
            .help(format!("点击跳转到 {time_text}"))
            .on_press(move |s: &mut AppState, _tx: &mut Tx| s.jump_to_marker(marker_id))
            .child(
                row().h(24.0).px(8.0).gap(6.0).items_center().child(
                    text(time_text)
                        .font(crate::theme::CAPTION_STRONG)
                        .color(t.text),
                ),
            );
        if !marker.note.is_empty() {
            chip = chip.child(
                text(marker.note.clone())
                    .font(crate::theme::CAPTION)
                    .color(t.text_secondary)
                    .max_w(150.0)
                    .truncate()
                    .mr(4.0),
            );
        }
        chip = chip
            .child(
                components::flat_button(
                    format!("edit-marker-{marker_id}"),
                    "编辑标记备注",
                    "✎",
                    false,
                    t,
                    t.text_secondary,
                    dark,
                )
                .help("编辑这个标记的备注")
                .on_press(move |s: &mut AppState, _tx: &mut Tx| s.request_edit_marker(marker_id)),
            )
            .child(
                components::flat_button(
                    format!("delete-marker-{marker_id}"),
                    "删除进度标记",
                    "×",
                    false,
                    t,
                    t.text_secondary,
                    dark,
                )
                .help("删除这个标记")
                .on_press(move |s: &mut AppState, _tx: &mut Tx| s.delete_marker(marker_id)),
            );
        blocks = blocks.child(chip);
    }
    strip = strip.child(components::with_scrollbar(
        col()
            .key("marker-list-scroll")
            .w_full()
            .max_h(76.0)
            .scroll(rune::ScrollSpec {
                stick_bottom: false,
            })
            .child(blocks),
        dark,
    ));
    strip
}

fn detail_row(label: &str, value: El, t: Theme) -> El {
    row()
        .w_full()
        .gap(6.0)
        .items_center()
        .child(components::compact_field_label(label, t))
        .child(value.grow(1.0))
}

fn build_detail(s: &AppState, height: f32, t: Theme, accent: Color, dark: bool) -> El {
    let panel = components::panel("pane-detail", "详情", t)
        .w_full()
        .h(height)
        .min_h(0.0)
        .padding(10.0);

    let selected_count = s.browse.selection.selected_count();
    let summary = match (selected_count, s.primary_item()) {
        (0, _) => "未选择媒体".to_string(),
        (1, Some(item)) => item.record.file_name.clone(),
        (count, _) => format!("已选择 {count} 项"),
    };
    let summary_el = text(summary.clone())
        .key("detail-selection-summary")
        .font(type_::LABEL)
        .color(t.text_secondary)
        .truncate()
        .help(summary);

    let Some(item) = s.primary_item() else {
        return panel.child(summary_el).child(
            col().w_full().grow(1.0).center().pt(16.0).child(
                text("选择一个媒体文件以查看详细信息")
                    .key("detail-empty")
                    .font(type_::LABEL)
                    .color(crate::theme::muted(dark))
                    .wrap(),
            ),
        );
    };
    let record = item.record.clone();
    let is_video = record.kind == frameshelf_core::models::MediaKind::Video;
    let multi = selected_count > 1;
    let metadata_loading = s.browse.metadata_loading == Some(record.id);
    let metadata = item.metadata.clone();
    let metadata_error = s
        .browse
        .metadata_error
        .as_ref()
        .filter(|(media_id, _)| *media_id == record.id)
        .map(|(_, text)| text.clone());

    let mut content = col().key("detail-content").w_full().gap(2.0);

    if !multi {
        let extension = record
            .file_name
            .rsplit_once('.')
            .map(|(_, ext)| ext.to_uppercase())
            .unwrap_or_default();
        let folder_label = AppState::record_folder_label(&record).to_string();
        let can_reveal = AppState::record_can_reveal(&record);
        let mut info_grid = col()
            .key("detail-file-info")
            .w_full()
            .gap(0.0)
            .child(components::section_heading("文件信息", t))
            .child(detail_row(
                "文件名",
                text(record.file_name.clone())
                    .font(type_::LABEL)
                    .color(t.text)
                    .truncate(),
                t,
            ))
            .child(detail_row(
                "类型",
                text(AppState::format_media_kind(record.kind))
                    .font(type_::LABEL)
                    .color(t.text),
                t,
            ))
            .child(detail_row(
                "大小",
                text(format_rules::format_size(record.size_bytes))
                    .font(type_::LABEL)
                    .color(t.text),
                t,
            ))
            .child(detail_row(
                "修改时间",
                text(short_timestamp(&record.last_write_time))
                    .font(type_::LABEL)
                    .color(t.text),
                t,
            ))
            .child(detail_row(
                "格式",
                text(extension).font(type_::LABEL).color(t.text),
                t,
            ));
        let folder_value = if can_reveal {
            let record_for_reveal = record.clone();
            text(folder_label.clone())
                .key("reveal-folder-button")
                .role("link")
                .label("在文件夹中定位")
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .font(type_::LABEL)
                .color(accent)
                .truncate()
                .help("点击在左侧文件夹树中定位到这个文件所在的文件夹")
                .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                    s.reveal_in_browser(record_for_reveal.id);
                })
        } else {
            text(folder_label.clone())
                .key("detail-folder-label")
                .font(type_::LABEL)
                .color(t.text)
                .truncate()
        };
        info_grid = info_grid
            .child(detail_row("文件夹", folder_value, t))
            .child(detail_row(
                "位置",
                text(
                    if record.location_kind == frameshelf_core::models::MediaLocationKind::Library {
                        "库内文件"
                    } else {
                        "外部引用"
                    },
                )
                .font(type_::LABEL)
                .color(t.text),
                t,
            ))
            .child(detail_row(
                "路径",
                text(record.stored_path.clone())
                    .font(crate::theme::MICRO)
                    .color(t.text_secondary)
                    .truncate()
                    .help(record.stored_path.clone()),
                t,
            ));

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
        let mut media_grid = col()
            .key("detail-media-info")
            .w_full()
            .gap(0.0)
            .child(components::section_heading(
                if is_video {
                    "视频信息"
                } else {
                    "图片信息"
                },
                t,
            ))
            .child(detail_row(
                "分辨率",
                text(resolution)
                    .key("detail-field-宽 / 高")
                    .font(type_::LABEL)
                    .color(t.text)
                    .truncate(),
                t,
            ));
        if is_video {
            for (label, value) in [
                ("时长", duration),
                ("视频编码", video_codec),
                ("音频编码", audio_codec),
                ("码率", bitrate),
                ("帧率", frame_rate),
            ] {
                media_grid = media_grid.child(detail_row(
                    label,
                    text(value)
                        .key(format!("detail-field-{label}"))
                        .font(type_::LABEL)
                        .color(t.text)
                        .truncate(),
                    t,
                ));
            }
        }
        let mut media_col = col()
            .key("detail-media-col")
            .w_full()
            .gap(0.0)
            .child(media_grid);
        if let Some(error) = metadata_error {
            media_col = media_col.child(
                text(error)
                    .key("detail-media-error")
                    .font(crate::theme::MICRO)
                    .color(crate::theme::danger(dark))
                    .wrap(),
            );
        }
        content = content
            .child(
                row()
                    .key("detail-info-columns")
                    .w_full()
                    .gap(6.0)
                    .items_start()
                    .child(info_grid.grow(1.0).min_w(0.0))
                    .child(el().w(1.0).h_full().min_h(120.0).fill(t.separator))
                    .child(media_col.grow(1.0).min_w(0.0)),
            )
            .child(components::divider(t));
    }

    if selected_count > 0 {
        let rating = s.primary_rating();
        let mut stars = row().key("detail-stars").gap(0.0).items_center();
        for star in 1..=5 {
            let filled = star <= rating;
            stars = stars.child(
                el().key(format!("rating-star-{star}"))
                    .role("button")
                    .label(format!("{star} 星"))
                    .focusable(true)
                    .press_on_return()
                    .cursor(Cursor::Pointer)
                    .size(22.0, 22.0)
                    .center()
                    .radius(4.0)
                    .hover(t.hover)
                    .help("点击设置评分，再次点击当前星级可清除评分")
                    .on_press(move |s: &mut AppState, _tx: &mut Tx| s.click_rating_star(star))
                    .child(
                        text(if filled { "★" } else { "☆" })
                            .font(crate::theme::STAR_FONT)
                            .color(crate::theme::star(dark)),
                    ),
            );
        }
        let has_note = !s.library.rating_note.trim().is_empty();
        let mut note_button = el()
            .key("rating-note-button")
            .role("button")
            .label("评分备注")
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .h(22.0)
            .px(9.0)
            .gap(6.0)
            .items_center()
            .radius(radius::SM)
            .fill(accent.alpha(0.12))
            .border(1.0, t.card_border)
            .hover(t.hover)
            .press(t.press)
            .help(s.rating_note_hint())
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.open_rating_note_dialog())
            .child(
                text("评分备注")
                    .font(crate::theme::CAPTION_MEDIUM)
                    .color(t.text),
            );
        if has_note {
            note_button = note_button.child(
                el().size(5.0, 5.0)
                    .radius(2.5)
                    .fill(crate::theme::star(dark)),
            );
        }
        content = content.child(components::divider(t)).child(
            row()
                .key("detail-rating")
                .w_full()
                .items_center()
                .gap(4.0)
                .child(components::section_heading("评分", t))
                .child(stars)
                .child(
                    text(s.rating_summary())
                        .key("rating-summary")
                        .font(crate::theme::CAPTION_MEDIUM)
                        .color(crate::theme::muted(dark))
                        .ml(4.0),
                )
                .child(el().grow(1.0))
                .child(note_button),
        );

        let assigned = s.assigned_tags();
        let mut tags_row = row().w_full().flex_wrap().gap(0.0);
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
                    .h(22.0)
                    .mr(6.0)
                    .mb(4.0)
                    .pl(8.0)
                    .pr(2.0)
                    .gap(2.0)
                    .items_center()
                    .radius(radius::SM)
                    .fill(accent.alpha(0.12))
                    .border(1.0, t.card_border)
                    .help(if is_partial {
                        format!("部分选中项带有标签 {}", tag.name)
                    } else {
                        format!("标签 {}", tag.name)
                    })
                    .child(
                        text(caption)
                            .font(crate::theme::CAPTION_MEDIUM)
                            .color(t.text),
                    )
                    .child(
                        components::flat_button(
                            format!("tag-chip-remove-{tag_id}"),
                            format!("移除标签 {}", tag.name),
                            "×",
                            false,
                            t,
                            t.text,
                            dark,
                        )
                        .help("从所有选中项移除该标签")
                        .on_press(move |s: &mut AppState, _tx: &mut Tx| {
                            s.remove_tag_from_selected(tag_id)
                        }),
                    ),
            );
        }
        let add_tags_enabled =
            !s.browse.selection.selected.is_empty() && !s.catalog.tags.is_empty();
        content = content
            .child(components::divider(t))
            .child(
                row()
                    .w_full()
                    .items_center()
                    .gap(6.0)
                    .mt(2.0)
                    .mb(0.0)
                    .child(components::section_heading("标签", t))
                    .child(el().grow(1.0))
                    .child(
                        components::button(
                            "add-tags-button",
                            "添加标签",
                            "+ 添加标签",
                            false,
                            add_tags_enabled,
                            t,
                            accent,
                        )
                        .h(22.0)
                        .px(9.0)
                        .fill(accent.alpha(0.14))
                        .border(1.0, accent)
                        .help("从资源库的标签中选择要添加到所选媒体的标签")
                        .on_press(|s: &mut AppState, _tx: &mut Tx| s.open_add_tags_dialog()),
                    ),
            )
            .child(tags_row);
        if s.catalog.tags.is_empty() {
            content = content.child(
                el().w_full()
                    .padding(10.0)
                    .radius(radius::SM)
                    .fill(t.control_track)
                    .border(1.0, t.card_border)
                    .child(
                        text("请先在标签管理中添加标签。")
                            .key("detail-tags-empty")
                            .font(type_::LABEL)
                            .color(crate::theme::muted(dark))
                            .wrap(),
                    ),
            );
        } else if assigned.is_empty() {
            content = content.child(
                text("还没有标签，点击“+ 添加标签”从资源库的标签中选择。")
                    .key("detail-tags-empty")
                    .font(type_::LABEL)
                    .color(crate::theme::muted(dark))
                    .wrap(),
            );
        }
    }

    panel.child(summary_el).child(components::with_scrollbar(
        col()
            .key("detail-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(rune::ScrollSpec {
                stick_bottom: false,
            })
            .child(content.mt(6.0)),
        dark,
    ))
}

pub(crate) fn short_timestamp(value: &str) -> String {
    if value.as_bytes().get(10) == Some(&b'T')
        && let (Some(date), Some(time)) = (value.get(..10), value.get(11..16))
    {
        format!("{date} {time}")
    } else {
        value.to_string()
    }
}

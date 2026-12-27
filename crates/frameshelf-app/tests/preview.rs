//! 详情与预览：视频预览状态机与标记、详情面板滚动、动图播放与图片缩放。

mod common;
use common::*;

use std::sync::Arc;

use frameshelf_core::models::MediaKind;
use frameshelf_core::traits::LibraryBackend;
use frameshelf_ui::app_state::AppState;
use rune::{Env, Key, KeyEvent, TextEdit};

#[test]
fn video_preview_state_machine_speed_volume_and_markers() {
    let mut fx = Fixture::new("预览库");
    let clip_id = fx.add_file("clip.mp4", MediaKind::Video, b"video");
    let mut rt = runtime_with(fx.state());
    rt.click(&format!("card-{clip_id}"));
    wait_until(&mut rt, "video metadata", |s| {
        s.item_by_id(clip_id)
            .and_then(|item| item.metadata.clone())
            .is_some()
    });
    rt.frame(0.0);
    assert_eq!(rt.state.preview.media_id, Some(clip_id));
    assert!(!rt.state.preview.show_video, "cover only before play");
    assert!(rt.find("preview-cover").is_some());
    assert!(rt.find("preview-native-view").is_none());

    // Play -> paused -> stop transitions and playback lease ownership.
    rt.click("play-toggle");
    frame(&mut rt);
    assert!(rt.state.preview.show_video);
    assert!(rt.state.preview.is_playing);
    assert!(rt.state.preview.playback_lease.is_some());
    assert!(rt.find("preview-native-view").is_some());
    rt.click("play-toggle");
    frame(&mut rt);
    assert!(!rt.state.preview.is_playing);
    assert!(rt.state.preview.show_video);
    assert!(
        rt.state.preview.playback_lease.is_some(),
        "pause keeps the playback lease"
    );
    rt.click("stop-button");
    frame(&mut rt);
    assert!(!rt.state.preview.show_video);
    assert!(rt.state.preview.playback_lease.is_none());
    assert!(rt.find("preview-cover").is_some());

    // Dragging the progress slider while stopped is ignored.
    let stopped_seek_rect = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("seek-slider"))
        .map(|e| e.rect)
        .expect("seek slider while stopped");
    let stopped_seek_y = stopped_seek_rect[1] + stopped_seek_rect[3] * 0.5;
    rt.pointer_down(
        stopped_seek_rect[0] + stopped_seek_rect[2] * 0.2,
        stopped_seek_y,
    );
    rt.frame(DT);
    rt.pointer_move(
        stopped_seek_rect[0] + stopped_seek_rect[2] * 0.6,
        stopped_seek_y,
    );
    rt.frame(DT);
    rt.pointer_up(
        stopped_seek_rect[0] + stopped_seek_rect[2] * 0.6,
        stopped_seek_y,
    );
    rt.frame(DT);
    assert!(!rt.state.preview.is_seeking);
    assert_eq!(rt.state.preview.position_ms, 0);

    // Start again and test keyboard shortcuts on the focused preview pane.
    rt.click("play-toggle");
    frame(&mut rt);
    rt.update(|_, tx| tx.focus("pane-preview", true));
    rt.frame(0.0);
    rt.state.seek_preview_to(3_000);
    rt.frame(0.0);
    key(&mut rt, Key::Left);
    assert_eq!(rt.state.preview.position_ms, 0);
    key(&mut rt, Key::Right);
    assert_eq!(rt.state.preview.position_ms, 5_000);
    let volume = rt.state.preview.volume;
    key(&mut rt, Key::Up);
    assert_eq!(rt.state.preview.volume, volume + 5);
    key(&mut rt, Key::Down);
    assert_eq!(rt.state.preview.volume, volume);

    // Drag the seek slider: visual position follows the pointer and commits on release.
    let seek_rect = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("seek-slider"))
        .map(|e| e.rect)
        .expect("seek slider");
    let seek_y = seek_rect[1] + seek_rect[3] * 0.5;
    rt.pointer_down(seek_rect[0] + seek_rect[2] * 0.2, seek_y);
    rt.frame(DT);
    rt.pointer_move(seek_rect[0] + seek_rect[2] * 0.6, seek_y);
    rt.frame(DT);
    assert!(
        (rt.state.preview.position_ms - 3_000).abs() <= 100,
        "dragging seek slider position={}",
        rt.state.preview.position_ms
    );
    rt.pointer_up(seek_rect[0] + seek_rect[2] * 0.6, seek_y);
    rt.frame(DT);
    assert!((rt.state.preview.position_ms - 3_000).abs() <= 100);
    // Dragging a slider must not leave focus on it, otherwise arrow keys step
    // the slider instead of using the preview shortcuts (volume up/down).
    key(&mut rt, Key::Left);
    assert_eq!(rt.state.preview.position_ms, 0);
    let volume = rt.state.preview.volume;
    key(&mut rt, Key::Up);
    assert_eq!(rt.state.preview.volume, volume + 5);
    key(&mut rt, Key::Down);
    assert_eq!(rt.state.preview.volume, volume);

    // Drag the volume slider horizontally.
    let volume_rect = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("volume-slider"))
        .map(|e| e.rect)
        .expect("volume slider");
    let volume_y = volume_rect[1] + volume_rect[3] * 0.5;
    rt.pointer_down(volume_rect[0] + volume_rect[2] * 0.25, volume_y);
    rt.frame(DT);
    rt.pointer_move(volume_rect[0] + volume_rect[2] * 0.5, volume_y);
    rt.frame(DT);
    assert_eq!(rt.state.preview.volume, 50);
    rt.pointer_up(volume_rect[0] + volume_rect[2] * 0.5, volume_y);
    rt.frame(DT);
    assert_eq!(rt.state.preview.volume, 50);
    rt.state.seek_preview_to(3_000);
    rt.frame(0.0);
    let volume = rt.state.preview.volume;
    key(&mut rt, Key::Left);
    assert_eq!(rt.state.preview.position_ms, 0);
    key(&mut rt, Key::Up);
    assert_eq!(rt.state.preview.volume, volume + 5);
    key(&mut rt, Key::Down);

    rt.state.seek_preview_to(2_000);
    rt.frame(0.0);

    // Speed combo popup changes rate, persists in settings, and [ / ] steps.
    rt.click("speed-combo");
    frame(&mut rt);
    rt.resolve_popup(Some("1.5")).unwrap();
    frame(&mut rt);
    assert!((rt.state.preview.playback_rate - 1.5).abs() < 1e-9);
    assert!((rt.state.settings.playback_rate - 1.5).abs() < 1e-9);
    rt.update(|_, tx| tx.focus("pane-preview", true));
    rt.frame(0.0);
    key(&mut rt, Key::Text("[".to_string()));
    assert!((rt.state.preview.playback_rate - 1.25).abs() < 1e-9);
    key(&mut rt, Key::Text("]".to_string()));
    assert!((rt.state.preview.playback_rate - 1.5).abs() < 1e-9);

    // Marker add/edit/jump/delete flow.
    rt.click("add-marker");
    frame(&mut rt);
    assert!(rt.find("dialog-text-prompt").is_some());
    rt.key(KeyEvent::from(Key::Text("开场".to_string())));
    rt.frame(DT);
    rt.click("dialog-ok");
    wait_until(&mut rt, "marker added", |s| s.preview.markers.len() == 1);
    rt.frame(0.0);
    let marker_id = rt.state.preview.markers[0].id;
    assert_eq!(rt.state.preview.markers[0].position_ms, 2_000);
    assert_eq!(rt.state.preview.markers[0].note, "开场");
    assert!(rt.find(&format!("marker-{marker_id}")).is_some());
    assert!(rt.find(&format!("marker-dot-{marker_id}")).is_some());

    // Jump to marker clamps/positions playback.
    rt.state.seek_preview_to(0);
    rt.frame(0.0);
    rt.click(&format!("marker-{marker_id}"));
    frame(&mut rt);
    assert_eq!(rt.state.preview.position_ms, 2_000);

    // Edit marker note through the dialog.
    rt.click(&format!("edit-marker-{marker_id}"));
    frame(&mut rt);
    rt.update(|s, _| {
        if let Some(frameshelf_ui::app_state::DialogState::TextPrompt(prompt)) = s.dialog.as_mut() {
            prompt.edit = TextEdit::new("片头");
        }
    });
    rt.frame(0.0);
    rt.click("dialog-ok");
    wait_until(&mut rt, "marker edited", |s| {
        s.preview
            .markers
            .iter()
            .any(|m| m.id == marker_id && m.note == "片头")
    });

    // Delete marker.
    rt.click(&format!("delete-marker-{marker_id}"));
    wait_until(&mut rt, "marker deleted", |s| s.preview.markers.is_empty());
    assert!(
        rt.state
            .services()
            .unwrap()
            .backend
            .get_markers(clip_id)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn detail_panel_scrolls_when_height_is_limited() {
    let mut fx = Fixture::new("详情滚动");
    let a_id = fx.add_file("a.jpg", MediaKind::Image, b"a");
    let group = fx.store.create_tag_group("场景").unwrap();
    let tag = fx.store.create_tag("海边", Some(group.id)).unwrap();
    fx.store.add_tag_to_media(&[a_id], tag.id).unwrap();
    let state = fx.state();
    let spec = frameshelf_ui::app_spec(
        "FrameShelf",
        (1280.0, 420.0),
        AppState::default,
        Some((900.0, 480.0)),
    );
    let mut rt = spec
        .with_state(state)
        .headless_runtime((1280.0, 420.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.click(&format!("card-{a_id}"));
    frame(&mut rt);
    wait_until(&mut rt, "tag chip", |s| {
        s.assigned_tags().iter().any(|(tag, _)| tag.name == "海边")
    });
    rt.frame(0.0);
    let scroll_rect = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("detail-scroll"))
        .map(|e| e.rect)
        .expect("detail scroll viewport");
    assert_eq!(rt.scroll_offset_f64("detail-scroll"), Some((0.0, 0.0)));
    let x = scroll_rect[0] + scroll_rect[2] * 0.5;
    let y = scroll_rect[1] + scroll_rect[3] * 0.5;
    for _ in 0..10 {
        rt.wheel_event(
            rune::WheelEvent::new(0.0, -120.0)
                .at(x, y)
                .phase(rune::GesturePhase::Moved)
                .notch(true)
                .ticks(Some(-1.0)),
        );
        rt.frame(DT);
    }
    let (_, offset_y) = rt
        .scroll_offset_f64("detail-scroll")
        .expect("detail scroll offset");
    assert!(
        offset_y > 20.0,
        "detail panel should scroll when height is limited, offset_y={offset_y}"
    );
}

#[test]
fn animated_image_playback_pause_resume_and_release() {
    let mut fx = Fixture::new("动图");
    let gif = fx.add_file("anim.gif", MediaKind::Image, b"gif");
    let clip = fx.add_file("clip.mp4", MediaKind::Video, b"v");
    let backend = Arc::new(FakeBackend::new());
    let mut rt = runtime_with(fx.state_with_backend(Arc::clone(&backend)));
    rt.click(&format!("card-{gif}"));
    wait_until(&mut rt, "animation decoded", |s| {
        s.preview.animation.is_some()
    });
    assert!(!rt.state.preview.is_loading);
    assert!(rt.state.preview.display_pixels().is_some());
    assert!(rt.find("animation-toggle").is_some());

    // Advance the virtual clock: frame index follows durations 100/100/200.
    rt.frame(0.0);
    let initial = rt.state.preview.animation.as_ref().unwrap().frame_index;
    assert_eq!(initial, 0);
    rt.frame(0.11);
    assert_eq!(rt.state.preview.animation.as_ref().unwrap().frame_index, 1);
    rt.frame(0.11);
    assert_eq!(rt.state.preview.animation.as_ref().unwrap().frame_index, 2);
    rt.frame(0.21);
    assert_eq!(rt.state.preview.animation.as_ref().unwrap().frame_index, 0);

    // Pause keeps the current frame; resume continues from the same frame.
    rt.click("animation-toggle");
    rt.frame(DT);
    assert!(!rt.state.preview.animation.as_ref().unwrap().is_playing);
    let paused_frame = rt.state.preview.animation.as_ref().unwrap().frame_index;
    rt.frame(0.5);
    assert_eq!(
        rt.state.preview.animation.as_ref().unwrap().frame_index,
        paused_frame
    );
    rt.click("animation-toggle");
    rt.frame(DT);
    assert!(rt.state.preview.animation.as_ref().unwrap().is_playing);
    rt.frame(0.5);
    assert_ne!(
        rt.state.preview.animation.as_ref().unwrap().frame_index,
        paused_frame
    );

    // Switching selection drops the animation frames.
    rt.click(&format!("card-{clip}"));
    wait_until(&mut rt, "switch to video", |s| {
        s.preview.media_id == Some(clip)
    });
    assert!(rt.state.preview.animation.is_none());
}

#[test]
fn image_zoom_pan_double_click_and_clamping() {
    let mut fx = Fixture::new("缩放");
    let img = fx.add_file("big.jpg", MediaKind::Image, b"img");
    let backend = Arc::new(FakeBackend::new());
    let mut rt = runtime_with(fx.state_with_backend(Arc::clone(&backend)));
    rt.click(&format!("card-{img}"));
    wait_until(&mut rt, "image loaded", |s| s.preview.image.is_some());
    assert_eq!(rt.state.preview.image_size, (1000, 500));
    rt.frame(0.0);
    // Preview image area for a 1280x800 window; use a known viewport.
    rt.state.layout_probe.preview_image_size.set((400.0, 200.0));
    // fit = 0.4; toggle-fit goes to 1:1 (zoom = 2.5).
    assert_eq!(rt.state.preview.zoom.get(), 1.0);
    rt.state.preview_toggle_fit();
    assert!((rt.state.preview.zoom.get() - 2.5).abs() < 1e-4);

    // Pan is clamped to half the overflow: rendered 1000 - 400 = 600 -> 300.
    rt.state.preview_pan_by(10_000.0, 10_000.0);
    let offset = rt.state.preview.offset.get();
    assert!((offset[0] - 300.0).abs() < 1e-3);
    assert!((offset[1] - 150.0).abs() < 1e-3);
    rt.state.preview_pan_by(-10_000.0, -10_000.0);
    let offset = rt.state.preview.offset.get();
    assert!((offset[0] + 300.0).abs() < 1e-3);
    assert!((offset[1] + 150.0).abs() < 1e-3);

    // Zoom out clamps offsets back to zero.
    rt.state.preview_zoom_by(0.01);
    assert_eq!(rt.state.preview.zoom.get(), 1.0);
    assert_eq!(rt.state.preview.offset.get(), [0.0, 0.0]);
    rt.state.preview_zoom_by(100.0);
    assert_eq!(rt.state.preview.zoom.get(), 8.0);
    // Double click toggles back to fit.
    rt.state.preview_toggle_fit();
    assert_eq!(rt.state.preview.zoom.get(), 1.0);
    assert_eq!(rt.state.preview.offset.get(), [0.0, 0.0]);
}

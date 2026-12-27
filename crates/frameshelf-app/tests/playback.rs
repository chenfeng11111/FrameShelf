//! 播放后端集成：mpv 状态机、播放租约释放与切换选中停止播放。

mod common;
use common::*;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use frameshelf_core::models::MediaKind;
use frameshelf_ui::services::PlayerEvent;

#[test]
fn real_mpv_integration_uses_backend_and_keeps_state_machine() {
    let mut fx = Fixture::with_fixed_metadata_duration("播放", 10_000);
    let clip = fx.add_file("clip.mp4", MediaKind::Video, b"video");
    let backend = Arc::new(FakeBackend::new());
    backend.pending_failures.store(1, Ordering::Release);
    let mut rt = runtime_with(fx.state_with_backend(Arc::clone(&backend)));
    rt.click(&format!("card-{clip}"));
    wait_until(&mut rt, "video metadata", |s| {
        s.item_by_id(clip)
            .and_then(|item| item.metadata.clone())
            .is_some()
    });
    assert!(!rt.state.preview.show_video);
    assert!(rt.state.preview.player.is_none());

    // First click: container not ready -> pending retry creates the player on poll.
    rt.click("play-toggle");
    rt.frame(DT);
    assert!(rt.state.preview.show_video);
    assert!(rt.state.preview.playback_lease.is_some());
    wait_until(&mut rt, "player created", |s| s.preview.player.is_some());
    let player = backend.last().expect("fake player");
    assert!(player.loaded_path().is_some());
    wait_until(&mut rt, "file loaded", |s| s.preview.file_loaded);

    let state = player.state_snapshot();
    assert_eq!(state.speed, 1.0);
    assert_eq!(state.volume, 80);
    assert!(!state.mute);
    assert_eq!(state.paused, Some(false));

    // Observed time-pos drives progress/time and seek commands.
    player.set_time(2.5);
    rt.frame(0.06);
    assert!((rt.state.preview.position_ms - 2500).abs() <= 60);
    assert_eq!(rt.state.preview.duration_ms, 10_000);
    rt.state.seek_preview_to(4_000);
    assert_eq!(player.state_snapshot().seeks.last().copied(), Some(4.0));

    // Speed / volume / mute propagate to the player immediately.
    rt.state.preview_set_speed(1.5);
    rt.state.preview_set_volume(60);
    rt.state.toggle_preview_mute();
    let state = player.state_snapshot();
    assert_eq!(state.speed, 1.5);
    assert_eq!(state.volume, 60);
    assert!(state.mute);

    // Pause keeps the lease and pauses only the player.
    rt.click("play-toggle");
    rt.frame(DT);
    assert!(!rt.state.preview.is_playing);
    assert!(rt.state.preview.playback_lease.is_some());
    assert_eq!(player.state_snapshot().paused, Some(true));
    rt.click("play-toggle");
    rt.frame(DT);
    assert_eq!(player.state_snapshot().paused, Some(false));

    // End-of-file releases the lease and restores the cover.
    player
        .events
        .lock()
        .unwrap()
        .push_back(PlayerEvent::EndFile {
            reason: 0,
            eof: true,
            error: None,
        });
    rt.frame(DT);
    assert!(!rt.state.preview.show_video);
    assert!(rt.state.preview.playback_lease.is_none());
    assert!(rt.find("preview-cover").is_some());

    // Explicit stop unloads the current file.
    rt.click("play-toggle");
    rt.frame(DT);
    wait_until(&mut rt, "file loaded again", |s| s.preview.file_loaded);
    rt.click("stop-button");
    rt.frame(DT);
    assert!(
        rt.state.preview.player.is_some(),
        "main player handle is reused"
    );
    assert!(player.state_snapshot().stopped >= 1);
    assert!(rt.state.preview.playback_lease.is_none());

    // Error from mpv surfaces as a message and releases occupancy.
    rt.click("play-toggle");
    rt.frame(DT);
    wait_until(&mut rt, "file loaded third time", |s| s.preview.file_loaded);
    player
        .events
        .lock()
        .unwrap()
        .push_back(PlayerEvent::EndFile {
            reason: 4,
            eof: false,
            error: Some("failed".to_string()),
        });
    rt.frame(DT);
    assert!(rt.state.preview.message.is_some());
    assert!(rt.state.preview.playback_lease.is_none());

    // Dropping the state destroys the main player.
    drop(rt);
    assert!(player.destroyed.load(Ordering::Acquire));
}

#[test]
fn switching_selection_stops_playback_and_releases_lease() {
    let mut fx = Fixture::new("切换");
    let a = fx.add_file("a.mp4", MediaKind::Video, b"a");
    let b = fx.add_file("b.jpg", MediaKind::Image, b"b");
    let backend = Arc::new(FakeBackend::new());
    let mut rt = runtime_with(fx.state_with_backend(Arc::clone(&backend)));
    rt.click(&format!("card-{a}"));
    wait_until(&mut rt, "select a", |s| s.preview.media_id == Some(a));
    rt.click("play-toggle");
    wait_until(&mut rt, "player loaded", |s| s.preview.file_loaded);
    let player = backend.last().unwrap();
    rt.click(&format!("card-{b}"));
    wait_until(&mut rt, "select b", |s| s.preview.media_id == Some(b));
    assert!(rt.state.preview.playback_lease.is_none());
    assert!(!rt.state.preview.show_video);
    assert!(player.state_snapshot().stopped >= 1);
    assert!(player.loaded_path().is_none());
}

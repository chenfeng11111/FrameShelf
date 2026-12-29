use crate::services::PlaybackController;
use frameshelf_core::cancel::CancelToken;
use frameshelf_core::models::MediaMarker;
use rune::{Live, LiveText};
use std::sync::Arc;

use super::AppState;
use super::browse_state::AnimationPlayback;
use super::mailbox::{UiMessage, UiPoster};

/// 把只能在 UI 线程上释放的 `NativeView` 交给后台销毁流程带回 UI 线程。
///
/// `rune::NativeView` 不是 `Send`；这里只做所有权转移（创建与释放都在 UI 线程），
/// 用来在 mpv 销毁期间保住容器槽位。
struct SendNativeView(rune::NativeView);

impl SendNativeView {
    fn into_inner(self) -> rune::NativeView {
        self.0
    }
}

// SAFETY: 值只在 UI 线程上创建与释放；跨线程期间只被移动，从不被访问或丢弃
// （收件端关闭时由调用方显式泄漏，见 `PreviewState::shutdown_player`）。
unsafe impl Send for SendNativeView {}

pub struct PreviewState {
    pub media_id: Option<i64>,
    pub stored_path: Option<String>,
    pub is_video: bool,
    pub is_missing: bool,
    pub show_video: bool,
    pub is_playing: bool,
    pub is_muted: bool,
    pub volume: i32,
    pub playback_rate: f64,
    pub is_seeking: bool,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub pending_seek_ms: Option<i64>,
    pub applied_playback_rate: Option<f64>,
    pub image: Option<rune::Pixels>,
    pub image_size: (u32, u32),
    pub animation: Option<AnimationPlayback>,
    pub is_thumbnail: bool,
    pub is_loading: bool,
    pub message: Option<String>,
    pub load_token: u64,
    /// 正在进行的预览图片解码任务的取消令牌；切换选择时取消上一个任务。
    pub image_cancel: Option<CancelToken>,
    pub markers: Vec<MediaMarker>,
    pub marker_editing_enabled: bool,
    pub marker_load_token: u64,
    pub cover_capture_in_progress: bool,
    pub playback_lease: Option<frameshelf_core::services::playback::PlaybackLease>,
    /// libmpv player and its Rune NativeView slot. Field order is deliberate:
    /// the player (which owns the mpv core and child HWND) must be destroyed
    /// before the NativeView container slot is released.
    pub player: Option<Arc<dyn PlaybackController>>,
    pub native_view: Option<rune::NativeView>,
    pub file_loaded: bool,
    pub playback_started: bool,
    /// Last poll clock value, used by pause/resume handlers.
    pub last_now: f64,
    /// High-frequency values bound with Live/LiveText.
    pub zoom: Live<f32>,
    pub offset: Live<[f32; 2]>,
    pub seek_live: Live<f32>,
    pub time_live: LiveText,
    pub volume_live: Live<f32>,
}

impl PreviewState {
    pub fn new(marker_editing_enabled: bool) -> Self {
        Self {
            media_id: None,
            stored_path: None,
            is_video: false,
            is_missing: false,
            show_video: false,
            is_playing: false,
            is_muted: false,
            volume: 80,
            playback_rate: 1.0,
            is_seeking: false,
            position_ms: 0,
            duration_ms: 0,
            pending_seek_ms: None,
            applied_playback_rate: None,
            image: None,
            image_size: (0, 0),
            animation: None,
            is_thumbnail: false,
            is_loading: false,
            message: None,
            load_token: 0,
            image_cancel: None,
            markers: Vec::new(),
            marker_editing_enabled,
            marker_load_token: 0,
            cover_capture_in_progress: false,
            playback_lease: None,
            player: None,
            native_view: None,
            file_loaded: false,
            playback_started: false,
            last_now: 0.0,
            zoom: Live::new(1.0),
            offset: Live::new([0.0, 0.0]),
            seek_live: Live::new(0.0),
            time_live: LiveText::new("00:00 / 00:00"),
            volume_live: Live::new(0.8),
        }
    }

    pub fn sync_time_text(&mut self) {
        self.time_live.set(format!(
            "{} / {}",
            frameshelf_core::rules::format::format_time(self.position_ms),
            frameshelf_core::rules::format::format_time(self.duration_ms)
        ));
    }

    pub fn reset_for_media(&mut self) {
        self.show_video = false;
        self.is_playing = false;
        self.position_ms = 0;
        self.duration_ms = 0;
        self.pending_seek_ms = None;
        self.applied_playback_rate = None;
        self.image = None;
        self.image_size = (0, 0);
        self.animation = None;
        self.is_thumbnail = false;
        self.is_loading = false;
        self.message = None;
        self.markers.clear();
        self.cover_capture_in_progress = false;
        self.playback_lease = None;
        self.file_loaded = false;
        self.playback_started = false;
        self.zoom.snap(1.0);
        self.offset.snap([0.0, 0.0]);
        self.seek_live.snap(0.0);
        self.sync_time_text();
    }

    pub fn reset_playback_visuals(&mut self) {
        self.show_video = false;
        self.is_playing = false;
        self.position_ms = 0;
        self.pending_seek_ms = None;
        self.applied_playback_rate = None;
        self.file_loaded = false;
        self.playback_started = false;
        self.seek_live.snap(0.0);
        self.sync_time_text();
    }

    /// Unload the current file (keeping the mpv handle/slot for reuse) and
    /// release the playback lease.
    pub fn stop_playback(&mut self) {
        if let Some(player) = &self.player {
            let _ = player.stop();
        }
        self.playback_lease = None;
        self.reset_playback_visuals();
    }

    /// Tear down the player and release its child HWND + NativeView slot.
    ///
    /// With a `poster`, the blocking mpv teardown runs on a background thread;
    /// the controller (which owns the child HWND) and the NativeView slot are
    /// released back on the UI thread afterwards. Without one (application
    /// teardown) everything is destroyed synchronously.
    pub fn shutdown_player(&mut self, poster: Option<&UiPoster>) {
        let player = self.player.take();
        let native_view = self.native_view.take().map(SendNativeView);
        self.playback_lease = None;
        self.file_loaded = false;
        self.playback_started = false;

        match (player, poster) {
            (Some(player), Some(poster)) => {
                let poster = poster.clone();
                // 闭包持有一份引用，保证控制器（及其子窗口）在 mpv 销毁完成之前不被释放。
                let held = player.clone();
                player.destroy_in_background(Box::new(move || {
                    let message = UiMessage::Apply(Box::new(move |_s: &mut AppState| {
                        // 子窗口句柄与容器槽位都必须在 UI 线程上释放，且在 mpv 销毁之后。
                        drop(held);
                        drop(native_view.map(SendNativeView::into_inner));
                    }));
                    if let Err(error) = poster.send(message) {
                        // 收件端已关闭（应用正在退出）：NativeView 只能在 UI 线程上释放，这里不释放。
                        let UiMessage::Apply(action) = error.0;
                        std::mem::forget(action);
                    }
                }));
            }
            (player, _) => {
                if let Some(player) = player {
                    player.destroy();
                }
                drop(native_view.map(SendNativeView::into_inner));
            }
        }
    }

    /// Pixels currently shown in the preview image area.
    pub fn display_pixels(&self) -> Option<&rune::Pixels> {
        if let Some(animation) = &self.animation {
            animation.current_pixels()
        } else {
            self.image.as_ref()
        }
    }
}

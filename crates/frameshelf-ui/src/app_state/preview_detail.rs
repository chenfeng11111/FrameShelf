//! Preview, detail metadata, rating, rating note, tags and markers.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use frameshelf_core::cancel::CancelToken;
use frameshelf_core::models::{MediaKind, MediaMetadata, MediaRecord, Tag};
use frameshelf_core::rules::{format as format_rules, media_formats, playback_rates, rating_note};
use rune::{Key, KeyEvent, TextEdit, Tx};

use super::{
    AnimationPlayback, AppState, BrowseItem, DialogState, PreviewState, RatingNoteDialogState,
    TagPickerDialogState, TextPromptDialogState, TextPromptPurpose, UiMessage,
};
use crate::services::{AnimatedBitmap, PlaybackBackend, PlaybackController, PlayerEvent};

pub(super) fn ensure_preview_player(
    preview: &mut PreviewState,
    backend: &Option<Arc<dyn PlaybackBackend>>,
) -> Result<bool, String> {
    if preview.player.is_some() {
        return Ok(false);
    }
    let Some(backend) = backend else {
        return Ok(false);
    };
    if preview.native_view.is_none() {
        preview.native_view = Some(rune::NativeView::new());
    }
    let slot = preview
        .native_view
        .as_ref()
        .expect("native view just created");
    match backend.create_player(slot) {
        Ok(player) => {
            preview.player = Some(player);
            Ok(true)
        }
        Err(error) => Err(error),
    }
}

pub(super) fn start_preview_file(preview: &mut PreviewState, path: &Path) -> Result<(), String> {
    let Some(player) = preview.player.clone() else {
        preview.playback_started = false;
        return Ok(());
    };
    player.stop()?;
    player.set_speed(preview.playback_rate)?;
    player.set_volume(preview.volume)?;
    player.set_mute(preview.is_muted)?;
    player.set_paused(!preview.is_playing)?;
    preview.playback_started = true;
    preview.file_loaded = false;
    preview.applied_playback_rate = Some(preview.playback_rate);
    player.load(path)?;
    Ok(())
}

fn apply_loaded_player_state(preview: &mut PreviewState) -> Result<(), String> {
    let Some(player) = preview.player.clone() else {
        return Ok(());
    };
    player.set_speed(preview.playback_rate)?;
    player.set_volume(preview.volume)?;
    player.set_mute(preview.is_muted)?;
    player.set_paused(!preview.is_playing)?;
    preview.applied_playback_rate = Some(preview.playback_rate);
    if let Some(pending) = preview.pending_seek_ms.take() {
        let seconds = (pending.max(0) as f64) / 1000.0;
        player.seek_exact(seconds)?;
    }
    Ok(())
}

/// Drain libmpv events and observed properties for one preview. Returns true
/// when visible state changed and schedules the next poll wake when needed.
pub(super) fn poll_preview_player(
    preview: &mut PreviewState,
    backend: &Option<Arc<dyn PlaybackBackend>>,
    now: f64,
    path_for_media: Option<&Path>,
    wake: &mut Option<f64>,
) -> bool {
    let mut changed = false;
    preview.last_now = now;

    if preview.show_video
        && preview.is_video
        && preview.player.is_none()
        && backend.is_some()
        && let Some(path) = path_for_media
    {
        match ensure_preview_player(preview, backend) {
            Ok(true) => {
                preview.message = None;
                if let Err(error) = start_preview_file(preview, path) {
                    preview.message = Some(format!("无法播放：{error}"));
                    preview.show_video = false;
                    preview.is_playing = false;
                    preview.playback_lease = None;
                    changed = true;
                } else {
                    changed = true;
                }
            }
            Ok(false) => {}
            Err(error) if error.starts_with("pending") => {
                // NativeView container not mounted yet; retry shortly.
                *wake = Some(now + 0.016);
            }
            Err(error) => {
                preview.message = Some(format!("无法播放：{error}"));
                preview.show_video = false;
                preview.is_playing = false;
                preview.playback_lease = None;
                changed = true;
            }
        }
    }

    let Some(player) = preview.player.clone() else {
        if preview.show_video {
            *wake = Some(now + 0.05);
        }
        return changed;
    };

    for event in player.take_events() {
        match event {
            PlayerEvent::FileLoaded => {
                preview.file_loaded = true;
                if let Err(error) = apply_loaded_player_state(preview) {
                    preview.message = Some(format!("无法应用播放设置：{error}"));
                }
                changed = true;
            }
            PlayerEvent::EndFile { eof, error, .. } => {
                if preview.show_video {
                    preview.playback_lease = None;
                    if error.is_some() {
                        preview.reset_playback_visuals();
                        preview.message = Some("播放出错，无法显示此视频。".to_string());
                    } else if eof {
                        preview.reset_playback_visuals();
                    }
                    changed = true;
                }
            }
            PlayerEvent::Shutdown => {}
        }
    }

    if preview.show_video {
        let snapshot = player.snapshot();
        let duration_ms = snapshot
            .duration
            .filter(|value| value.is_finite() && *value > 0.0)
            .map(|seconds| (seconds * 1000.0).round() as i64)
            .unwrap_or(0);
        if duration_ms > 0 && duration_ms != preview.duration_ms {
            preview.duration_ms = duration_ms;
            changed = true;
        }
        if !preview.is_seeking
            && let Some(seconds) = snapshot.time_pos.filter(|value| value.is_finite())
        {
            let position = (seconds.max(0.0) * 1000.0).round() as i64;
            if position != preview.position_ms {
                preview.position_ms = position;
                let fraction = if preview.duration_ms > 0 {
                    (position as f32 / preview.duration_ms as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                preview.seek_live.snap(fraction);
                preview.sync_time_text();
                changed = true;
            }
        }
        if let Some(error) = snapshot.error {
            preview.reset_playback_visuals();
            preview.message = Some(format!("播放出错，无法显示此视频。({error})"));
            preview.playback_lease = None;
            changed = true;
        }
        if preview.show_video && (preview.is_playing || !preview.file_loaded) {
            *wake = Some(now + 0.05);
        }
    }
    changed
}

pub(super) fn poll_preview_animation(
    preview: &mut PreviewState,
    now: f64,
    wake: &mut Option<f64>,
) -> bool {
    let Some(animation) = preview.animation.as_mut() else {
        return false;
    };
    let (changed, delay) = animation.tick(now);
    if let Some(delay_ms) = delay {
        let due = now + delay_ms / 1000.0;
        *wake = Some(wake.map_or(due, |current| current.min(due)));
    }
    changed
}

fn metadata_is_empty(metadata: &MediaMetadata) -> bool {
    metadata.width.is_none()
        && metadata.height.is_none()
        && metadata.duration_ms.is_none()
        && metadata.video_codec.is_none()
        && metadata.audio_codec.is_none()
        && metadata.bitrate.is_none()
        && metadata.frame_rate.is_none()
}

fn metadata_unavailable_message(kind: MediaKind) -> String {
    if kind == MediaKind::Video {
        "无法读取此视频的信息（文件可能损坏、格式不受支持，或无访问权限）。".to_string()
    } else {
        "无法读取此图片的信息（文件可能损坏、格式不受支持，或无访问权限）。".to_string()
    }
}

impl AppState {
    // ── Preview identity / loading ───────────────────────────────────────────

    pub fn sync_preview_to_selection(&mut self, selection_changed: bool) {
        let primary = self.primary_item().cloned();
        let Some(item) = primary else {
            if selection_changed || self.preview.media_id.is_some() {
                self.stop_preview_internal();
                self.preview.media_id = None;
                self.preview.stored_path = None;
                self.preview.is_video = false;
                self.preview.is_missing = false;
                self.preview.reset_for_media();
            }
            return;
        };
        let stored_path = item.record.stored_path.clone();
        let same_media = self.preview.media_id == Some(item.record.id)
            && self.preview.stored_path.as_deref() == Some(stored_path.as_str());
        if same_media && !selection_changed {
            return;
        }
        if same_media {
            // Same media rebuilt (rename/refresh); keep playback state but refresh flags.
            self.preview.is_missing = item.is_missing;
            return;
        }
        // Stop any current playback/lease before switching.
        self.stop_preview_internal();
        self.preview.media_id = Some(item.record.id);
        self.preview.stored_path = Some(stored_path);
        self.preview.is_video = item.record.kind == MediaKind::Video;
        self.preview.is_missing = item.is_missing;
        self.preview.reset_for_media();
        self.preview.load_token = self.preview.load_token.wrapping_add(1);
        self.preview.marker_load_token = self.preview.marker_load_token.wrapping_add(1);
        self.preview.playback_rate = playback_rates::normalize(self.settings.playback_rate);
        self.preview.volume = self.settings.playback_volume.clamp(0, 100);
        self.preview
            .volume_live
            .snap(self.preview.volume as f32 / 100.0);
        self.preview.is_muted = self.settings.playback_muted;

        if item.record.kind == MediaKind::Image {
            if item.is_missing {
                self.preview.message = Some("文件不存在。".to_string());
                return;
            }
            self.load_preview_image(item.record.clone());
        } else {
            // Markers are loaded even for missing files so users can see them.
            self.load_markers_for_preview(item.record.id);
            if item.is_missing {
                self.preview.message = Some("文件不存在。".to_string());
                return;
            }
            if let Some(metadata) = &item.metadata {
                self.preview.duration_ms = metadata.duration_ms.unwrap_or(0);
                self.preview.sync_time_text();
            }
        }
    }

    fn load_preview_image(&mut self, record: MediaRecord) {
        let Some(services) = self.services() else {
            return;
        };
        let Some(path) = self.current_record_path(&record) else {
            return;
        };
        let image_loader = services.image_loader.clone();
        let thumbnail_provider = services.thumbnails.clone();
        let thumbnail_loader = services.thumbnail_loader.clone();
        let library = services.library.clone();
        let session = self.library_session;
        let token = self.preview.load_token;
        let media_id = record.id;
        // 内置解码器只覆盖部分格式；其余格式（WebP / AVIF / HEIC / TIFF）回退到缩略图。
        let decodable =
            image_loader.is_some() && media_formats::supports_preview_decode(&record.file_name);
        let supports_animation = decodable && media_formats::supports_animation(&record.file_name);
        self.preview.is_loading = true;
        self.preview.is_thumbnail = false;
        self.preview.animation = None;
        let tx = self.make_poster();
        // 切换选择时取消上一个仍在进行的解码，避免多个全尺寸解码并发占用内存。
        if let Some(previous) = self.preview.image_cancel.take() {
            previous.cancel();
        }
        let cancel = CancelToken::new();
        self.preview.image_cancel = Some(cancel.clone());
        self.spawn_task("frameshelf-preview-image", move || {
            let exists = path.is_file();
            let animation: Option<AnimatedBitmap> = if exists && supports_animation {
                image_loader
                    .as_ref()
                    .and_then(|loader| loader.load_animation(&path, 2048, &cancel))
                    .filter(|animation| animation.frames.len() > 1)
            } else {
                None
            };
            let result = if animation.is_some() {
                None
            } else if exists && decodable {
                image_loader
                    .as_ref()
                    .and_then(|loader| loader.load_image(&path, 4096, &cancel))
            } else {
                None
            };

            // 无法直接解码时回退到缓存缩略图（必要时生成）。
            let thumbnail = if animation.is_none() && result.is_none() && exists {
                thumbnail_provider
                    .as_ref()
                    .and_then(|provider| provider.thumbnail_path(&library, &record, &cancel))
                    .and_then(|thumbnail_path| {
                        thumbnail_loader
                            .as_ref()
                            .and_then(|loader| loader.load_thumbnail(&thumbnail_path, &cancel))
                    })
            } else {
                None
            };

            let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                if s.library_session != session
                    || s.preview.media_id != Some(media_id)
                    || s.preview.load_token != token
                {
                    return;
                }
                s.preview.is_loading = false;
                if let Some(animation) = animation
                    && exists
                    && animation.frames.len() > 1
                {
                    if let Some(first) = animation.frames.first() {
                        s.preview.image_size = (first.width, first.height);
                    }
                    let frames: Vec<rune::Pixels> = animation
                        .frames
                        .into_iter()
                        .map(|frame| frame.into_pixels())
                        .collect();
                    s.preview.image = None;
                    s.preview.animation = Some(AnimationPlayback::new(
                        frames,
                        animation.durations_ms,
                        animation.cycle_ms,
                        animation.play_count,
                    ));
                    s.preview.message = None;
                    return;
                }
                match result {
                    Some(bitmap) if exists => {
                        s.preview.image_size = (bitmap.width, bitmap.height);
                        s.preview.image = Some(bitmap.into_pixels());
                        s.preview.is_thumbnail = false;
                        s.preview.message = None;
                    }
                    _ => {
                        if let Some(bitmap) = thumbnail {
                            s.preview.image_size = (bitmap.width, bitmap.height);
                            s.preview.image = Some(bitmap.into_pixels());
                            s.preview.is_thumbnail = true;
                            s.preview.message =
                                Some("此格式无法直接预览，显示的是缩略图。".to_string());
                        } else {
                            s.preview.image = None;
                            s.preview.is_thumbnail = false;
                            s.preview.message = Some(if exists {
                                "无法解码此图片。".to_string()
                            } else {
                                "文件不存在。".to_string()
                            });
                        }
                    }
                }
            })));
        });
    }

    fn load_markers_for_preview(&mut self, media_id: i64) {
        if !self.preview.marker_editing_enabled {
            self.preview.markers.clear();
            return;
        }
        let Some(services) = self.services() else {
            return;
        };
        self.preview.marker_load_token = self.preview.marker_load_token.wrapping_add(1);
        let token = self.preview.marker_load_token;
        let session = self.library_session;
        let backend = services.backend.clone();
        let tx = self.make_poster();
        self.spawn_task("frameshelf-load-markers", move || {
            let markers = backend.get_markers(media_id).unwrap_or_default();
            let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                if s.library_session == session
                    && s.preview.media_id == Some(media_id)
                    && s.preview.marker_load_token == token
                    && s.preview.marker_editing_enabled
                {
                    s.preview.markers = markers;
                }
            })));
        });
    }

    pub fn schedule_primary_metadata(&mut self) {
        // 切换选择时取消上一个仍在进行的元数据读取：按住方向键移动时不再有几十个后台
        // 线程各自打开文件并排队写库。
        if let Some(previous) = self.browse.metadata_cancel.take() {
            previous.cancel();
        }
        self.browse.metadata_error = None;
        let Some(primary_id) = self.browse.selection.primary else {
            self.browse.metadata_loading = None;
            return;
        };
        let Some(item) = self.item_by_id(primary_id).cloned() else {
            self.browse.metadata_loading = None;
            return;
        };
        if let Some(metadata) = &item.metadata {
            if item.record.kind == MediaKind::Video {
                self.preview.duration_ms = metadata.duration_ms.unwrap_or(0);
                self.preview.sync_time_text();
            }
            self.browse.metadata_loading = None;
            if metadata_is_empty(metadata) {
                let message = metadata_unavailable_message(item.record.kind);
                self.browse.metadata_error = Some((primary_id, message));
            }
            return;
        }
        let Some(services) = self.services() else {
            self.browse.metadata_loading = None;
            return;
        };
        let Some(reader) = services.metadata_reader.clone() else {
            self.browse.metadata_loading = None;
            let reason = services
                .metadata_reader_error
                .clone()
                .unwrap_or_else(|| "未找到 libmediainfo.dll".to_string());
            self.browse.metadata_error = Some((primary_id, format!("无法读取媒体信息：{reason}")));
            return;
        };
        let backend = services.backend.clone();
        let library = services.library.clone();
        let playback = services.playback.clone();
        let kind = item.record.kind;
        self.browse.metadata_generation = self.browse.metadata_generation.wrapping_add(1);
        let token = self.browse.metadata_generation;
        let session = self.library_session;
        self.browse.metadata_loading = Some(primary_id);
        let cancel = CancelToken::new();
        self.browse.metadata_cancel = Some(cancel.clone());
        let tx = self.make_poster();
        self.spawn_task("frameshelf-detail-metadata", move || {
            if cancel.is_cancelled() {
                return;
            }
            let existing = backend.get_metadata(primary_id).ok().flatten();
            let (metadata, error_text) = match existing {
                Some(metadata) if !metadata_is_empty(&metadata) => (Some(metadata), None),
                _ => {
                    // 缺失或之前分析失败留下的空行：用户主动选中时重新读取一次。
                    let result = frameshelf_core::services::metadata::ensure_video_metadata(
                        &item.record,
                        &library,
                        backend.as_ref(),
                        reader.as_ref(),
                        &cancel,
                        Some(playback.as_ref()),
                    );
                    if cancel.is_cancelled() {
                        return;
                    }
                    let metadata = backend.get_metadata(primary_id).ok().flatten();
                    let error_text = if metadata
                        .as_ref()
                        .is_some_and(|metadata| !metadata_is_empty(metadata))
                    {
                        None
                    } else {
                        Some(match result {
                            Err(frameshelf_core::Error::Cancelled) => return,
                            Err(error) => format!("无法读取媒体信息：{error}"),
                            Ok(_) => metadata_unavailable_message(kind),
                        })
                    };
                    (metadata, error_text)
                }
            };
            let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                if s.library_session != session || s.browse.metadata_generation != token {
                    return;
                }
                s.browse.metadata_loading = None;
                if let Some(metadata) = metadata
                    && !metadata_is_empty(&metadata)
                {
                    s.apply_metadata_to_item(primary_id, metadata, backend.as_ref());
                }
                s.browse.metadata_error = error_text.map(|text| (primary_id, text));
            })));
        });
    }

    pub fn apply_metadata_to_item(
        &mut self,
        media_id: i64,
        metadata: MediaMetadata,
        _backend: &dyn frameshelf_core::traits::LibraryBackend,
    ) {
        if let Some(item) = self
            .browse
            .items
            .iter_mut()
            .find(|i| i.record.id == media_id)
        {
            item.metadata = Some(metadata.clone());
        }
        if self.preview.media_id == Some(media_id) {
            self.preview.duration_ms = metadata.duration_ms.unwrap_or(0);
            self.preview.sync_time_text();
        }
    }

    pub fn load_metadata_sync(&mut self, media_id: i64) -> bool {
        let Some(services) = self.services() else {
            return false;
        };
        let Ok(Some(metadata)) = services.backend.get_metadata(media_id) else {
            return false;
        };
        self.apply_metadata_to_item(media_id, metadata, services.backend.as_ref());
        true
    }

    // ── Playback state machine (libmpv via PlaybackBackend) ────────────────

    pub(super) fn stop_preview_internal(&mut self) {
        self.preview.stop_playback();
    }

    pub fn preview_play_pause(&mut self) {
        if !self.preview.is_video || self.preview.media_id.is_none() {
            return;
        }
        if self.preview.is_missing {
            self.preview.message = Some("文件不存在。".to_string());
            return;
        }
        if !self.preview.show_video {
            // First play: enter video mode and acquire playback lease.
            let Some(services) = self.services() else {
                return;
            };
            let item = self
                .preview
                .media_id
                .and_then(|id| self.item_by_id(id))
                .cloned();
            let Some(item) = item else {
                return;
            };
            let Some(path) = self.current_record_path(&item.record) else {
                return;
            };
            // 用加载时在后台算好的“丢失”标记，不在 UI 线程上访问文件系统（网络盘会卡住数秒）；
            // 文件若在之后消失，mpv 会在加载时报告错误。
            if item.is_missing {
                self.preview.is_missing = true;
                self.preview.message = Some("文件不存在。".to_string());
                return;
            }
            if self.preview.playback_lease.is_none() {
                self.preview.playback_lease = services
                    .playback
                    .begin_playback(path.to_string_lossy().as_ref())
                    .ok();
            }
            self.preview.show_video = true;
            self.preview.is_playing = true;
            self.preview.position_ms = 0;
            self.preview.file_loaded = false;
            self.preview.playback_started = false;
            self.preview.applied_playback_rate = Some(self.preview.playback_rate);
            self.preview.message = None;
            self.preview.seek_live.snap(0.0);
            self.preview.sync_time_text();

            if self.app_services.playback_backend.is_some() {
                if self.preview.native_view.is_none() {
                    self.preview.native_view = Some(rune::NativeView::new());
                }
                match ensure_preview_player(&mut self.preview, &self.app_services.playback_backend)
                {
                    Ok(_) => {
                        if let Err(error) = start_preview_file(&mut self.preview, &path) {
                            self.preview.message = Some(format!("无法播放：{error}"));
                            self.preview.show_video = false;
                            self.preview.is_playing = false;
                            self.preview.playback_lease = None;
                        }
                    }
                    Err(error) if error.starts_with("pending") => {}
                    Err(error) => {
                        self.preview.message = Some(format!("无法播放：{error}"));
                        self.preview.show_video = false;
                        self.preview.is_playing = false;
                        self.preview.playback_lease = None;
                    }
                }
            }
            if let Some(pending) = self.preview.pending_seek_ms.take() {
                self.seek_preview_to(pending);
            }
            self.sync_playback_status_text();
        } else {
            let playing = !self.preview.is_playing;
            self.preview.is_playing = playing;
            if let Some(player) = &self.preview.player {
                let _ = player.set_paused(!playing);
            }
            self.sync_playback_status_text();
        }
    }

    fn sync_playback_status_text(&mut self) {
        let state = if self.preview.is_playing {
            "播放中"
        } else {
            "已暂停"
        };
        self.set_status(format!(
            "{state}（{}）",
            playback_rates::format(self.preview.playback_rate)
        ));
    }

    pub fn preview_stop(&mut self) {
        if self.preview.show_video || self.preview.is_playing {
            self.stop_preview_internal();
            self.preview.message = None;
            self.set_status("已停止播放");
        }
    }

    pub fn preview_seek_fraction(&mut self, fraction: f32) {
        if self.preview.duration_ms <= 0 {
            return;
        }
        let ms = (fraction.clamp(0.0, 1.0) as f64 * self.preview.duration_ms as f64) as i64;
        self.seek_preview_to(ms);
    }

    pub fn seek_preview_to(&mut self, position_ms: i64) {
        let duration = self.preview.duration_ms.max(0);
        let position = if duration > 0 {
            position_ms.clamp(0, duration)
        } else {
            position_ms.max(0)
        };
        self.preview.position_ms = position;
        let fraction = if duration > 0 {
            position as f32 / duration as f32
        } else {
            0.0
        };
        self.preview.seek_live.snap(fraction.clamp(0.0, 1.0));
        self.preview.sync_time_text();
        if self.preview.show_video
            && let Some(player) = &self.preview.player
        {
            if self.preview.file_loaded {
                let _ = player.seek_exact(position.max(0) as f64 / 1000.0);
                self.preview.pending_seek_ms = None;
            } else {
                self.preview.pending_seek_ms = Some(position);
            }
        }
    }

    pub fn preview_seek_relative(&mut self, delta_ms: i64) {
        if !self.preview.show_video {
            return;
        }
        let target =
            (self.preview.position_ms + delta_ms).clamp(0, self.preview.duration_ms.max(0));
        self.seek_preview_to(target);
    }

    /// Update the visual seek position while the user drags the progress slider.
    /// The player is only seeked once on release. Ignored while playback is stopped.
    pub fn preview_drag_seek_to_fraction(&mut self, fraction: f32) {
        if !self.preview.show_video || self.preview.duration_ms <= 0 {
            return;
        }
        self.preview.is_seeking = true;
        let fraction = fraction.clamp(0.0, 1.0);
        let position = (f64::from(fraction) * self.preview.duration_ms as f64).round() as i64;
        self.preview.position_ms = position;
        self.preview.seek_live.set(fraction);
        self.preview.sync_time_text();
    }

    pub fn preview_end_drag_seek(&mut self, cancelled: bool, original_ms: i64) {
        if !self.preview.is_seeking {
            return;
        }
        self.preview.is_seeking = false;
        if cancelled {
            let duration = self.preview.duration_ms.max(0);
            let position = if duration > 0 {
                original_ms.clamp(0, duration)
            } else {
                original_ms.max(0)
            };
            self.preview.position_ms = position;
            self.preview.seek_live.snap(if duration > 0 {
                position as f32 / duration as f32
            } else {
                0.0
            });
            self.preview.sync_time_text();
        } else {
            let position = self.preview.position_ms;
            self.seek_preview_to(position);
        }
    }

    /// Update volume while dragging the volume slider.
    pub fn preview_drag_set_volume(&mut self, fraction: f32) {
        let volume = (fraction.clamp(0.0, 1.0) * 100.0).round() as i32;
        self.preview_apply_volume(volume);
    }

    pub fn preview_restore_volume(&mut self, volume: i32, muted: bool) {
        let volume = volume.clamp(0, 100);
        self.preview.volume = volume;
        self.preview.volume_live.snap(volume as f32 / 100.0);
        self.preview.is_muted = muted;
        if let Some(player) = &self.preview.player {
            let _ = player.set_volume(volume);
            let _ = player.set_mute(muted);
        }
    }

    /// Persist the current preview volume/mute into settings.
    pub fn preview_commit_volume(&mut self) {
        let changed = self.settings.playback_volume != self.preview.volume
            || self.settings.playback_muted != self.preview.is_muted;
        if changed {
            self.settings.playback_volume = self.preview.volume;
            self.settings.playback_muted = self.preview.is_muted;
            self.persist_settings();
        }
    }

    pub fn preview_set_speed(&mut self, rate: f64) {
        let normalized = playback_rates::normalize(rate);
        self.preview.playback_rate = normalized;
        self.settings.playback_rate = normalized;
        if self.preview.show_video {
            self.preview.applied_playback_rate = Some(normalized);
        }
        if let Some(player) = &self.preview.player {
            let _ = player.set_speed(normalized);
        }
        self.persist_settings();
        self.set_status(format!("播放速度 {}", playback_rates::format(normalized)));
    }

    pub fn preview_step_speed(&mut self, delta: i32) {
        let current = playback_rates::normalize(self.preview.playback_rate);
        let index = playback_rates::SUPPORTED
            .iter()
            .position(|rate| (*rate - current).abs() < 1e-9)
            .unwrap_or(2) as i32;
        let next = (index + delta).clamp(0, playback_rates::SUPPORTED.len() as i32 - 1) as usize;
        self.preview_set_speed(playback_rates::SUPPORTED[next]);
    }

    fn preview_apply_volume(&mut self, volume: i32) {
        let volume = volume.clamp(0, 100);
        let previous = self.preview.volume;
        self.preview.volume = volume;
        self.preview.volume_live.set(volume as f32 / 100.0);
        if volume > previous && self.preview.is_muted {
            self.preview.is_muted = false;
        }
        if let Some(player) = &self.preview.player {
            let _ = player.set_volume(volume);
            if volume > previous {
                let _ = player.set_mute(self.preview.is_muted);
            }
        }
    }

    pub fn preview_set_volume(&mut self, volume: i32) {
        self.preview_apply_volume(volume);
        self.preview_commit_volume();
    }

    pub fn preview_adjust_volume(&mut self, delta: i32) {
        self.preview_set_volume(self.preview.volume + delta);
    }

    pub fn toggle_preview_mute(&mut self) {
        self.preview.is_muted = !self.preview.is_muted;
        if let Some(player) = &self.preview.player {
            let _ = player.set_mute(self.preview.is_muted);
        }
        self.preview_commit_volume();
    }

    // ── Animated images ─────────────────────────────────────────────────────

    pub fn preview_toggle_animation(&mut self) {
        let now = self.preview.last_now;
        if let Some(animation) = self.preview.animation.as_mut() {
            animation.toggle(now);
        }
    }

    // ── Static image zoom / pan ─────────────────────────────────────────────

    fn preview_clamp_offsets(&self, zoom: f32, offset: [f32; 2]) -> [f32; 2] {
        let (viewport_w, viewport_h) = self.layout_probe.preview_image_size.get();
        let (display_w, display_h) = (
            self.preview.image_size.0 as f32,
            self.preview.image_size.1 as f32,
        );
        if viewport_w <= 0.0 || viewport_h <= 0.0 || display_w <= 0.0 || display_h <= 0.0 {
            return [0.0, 0.0];
        }
        let fit = (viewport_w / display_w).min(viewport_h / display_h);
        if fit <= 0.0 {
            return [0.0, 0.0];
        }
        let max_x = ((display_w * fit * zoom) - viewport_w).max(0.0) / 2.0;
        let max_y = ((display_h * fit * zoom) - viewport_h).max(0.0) / 2.0;
        [
            offset[0].clamp(-max_x, max_x),
            offset[1].clamp(-max_y, max_y),
        ]
    }

    pub fn preview_zoom_by(&mut self, factor: f32) {
        if self.preview.is_thumbnail || factor <= 0.0 || self.preview.display_pixels().is_none() {
            return;
        }
        let zoom = (self.preview.zoom.get() * factor).clamp(1.0, 8.0);
        let offset = self.preview_clamp_offsets(zoom, self.preview.offset.get());
        self.preview.zoom.set(zoom);
        self.preview.offset.set(offset);
    }

    pub fn preview_pan_by(&mut self, dx: f32, dy: f32) {
        if self.preview.is_thumbnail || self.preview.display_pixels().is_none() {
            return;
        }
        let offset = self.preview.offset.get();
        self.preview_set_offset([offset[0] + dx, offset[1] + dy]);
    }

    pub fn preview_set_offset(&mut self, offset: [f32; 2]) {
        if self.preview.is_thumbnail || self.preview.display_pixels().is_none() {
            return;
        }
        let next = self.preview_clamp_offsets(self.preview.zoom.get(), offset);
        self.preview.offset.set(next);
    }

    pub fn preview_toggle_fit(&mut self) {
        if self.preview.is_thumbnail || self.preview.display_pixels().is_none() {
            return;
        }
        let current = self.preview.zoom.get();
        if current > 1.0 + 1e-4 {
            self.preview.zoom.set(1.0);
            self.preview.offset.set([0.0, 0.0]);
        } else {
            let (viewport_w, viewport_h) = self.layout_probe.preview_image_size.get();
            let (display_w, display_h) = (
                self.preview.image_size.0 as f32,
                self.preview.image_size.1 as f32,
            );
            if viewport_w > 0.0 && viewport_h > 0.0 && display_w > 0.0 && display_h > 0.0 {
                let fit = (viewport_w / display_w).min(viewport_h / display_h);
                if fit > 0.0 {
                    self.preview.zoom.set((1.0 / fit).clamp(1.0, 8.0));
                }
            }
            self.preview.offset.set([0.0, 0.0]);
        }
    }

    /// Poll hook for playback and animation clocks. Returns true when visible
    /// state changed.
    pub fn poll_preview_ui(&mut self, now: f64, wake: &mut Option<f64>) -> bool {
        let mut changed = false;
        let path = self
            .preview
            .media_id
            .and_then(|id| self.item_by_id(id))
            .map(|item| item.record.clone())
            .and_then(|record| self.current_record_path(&record));
        if poll_preview_player(
            &mut self.preview,
            &self.app_services.playback_backend,
            now,
            path.as_deref(),
            wake,
        ) {
            changed = true;
        }
        if poll_preview_animation(&mut self.preview, now, wake) {
            changed = true;
        }
        if self.poll_duplicate_preview(now, wake) {
            changed = true;
        }
        changed
    }

    pub fn handle_preview_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if tx.text_focused() {
            return false;
        }
        if matches!(
            tx.focused(),
            Some("volume-slider") | Some("seek-slider") | Some("speed-combo")
        ) {
            return false;
        }
        if !self.preview.show_video || !self.preview.is_video {
            return false;
        }
        match &ev.key {
            Key::Left => {
                self.preview_seek_relative(-5000);
                true
            }
            Key::Right => {
                self.preview_seek_relative(5000);
                true
            }
            Key::Up => {
                self.preview_adjust_volume(5);
                true
            }
            Key::Down => {
                self.preview_adjust_volume(-5);
                true
            }
            Key::Text(t) if t == "[" => {
                self.preview_step_speed(-1);
                true
            }
            Key::Text(t) if t == "]" => {
                self.preview_step_speed(1);
                true
            }
            _ => false,
        }
    }

    // ── Video cover ─────────────────────────────────────────────────────────

    /// Capture the currently displayed video frame and store it as this media's
    /// custom cover under `<library>/.frameshelf/covers/<id>.jpg`.
    pub fn request_set_video_cover(&mut self) {
        if !self.preview.is_video || !self.preview.show_video || self.preview.is_missing {
            self.set_status("视频尚未准备好，无法生成封面。");
            return;
        }
        if self.preview.cover_capture_in_progress {
            return;
        }
        let Some(media_id) = self.preview.media_id else {
            return;
        };
        let Some(record) = self.item_by_id(media_id).map(|item| item.record.clone()) else {
            return;
        };
        let Some(services) = self.services() else {
            return;
        };
        let player = self.preview.player.clone();
        let provider = services.thumbnails.clone();
        if player.is_none() && provider.is_none() {
            self.show_error("设置视频封面失败", "播放器尚未准备好。");
            return;
        }

        let library = services.library.clone();
        let position_ms = self.preview.position_ms;
        let temp_path = unique_capture_path(media_id);
        self.preview.cover_capture_in_progress = true;
        self.set_status("正在生成视频封面…");

        let tx = self.make_poster();
        let file_op = self.begin_file_op();
        self.spawn_task("frameshelf-set-video-cover", move || {
            let _file_op = file_op;
            let result = capture_and_save_cover(
                player.as_ref(),
                provider.as_deref(),
                &library,
                &record,
                position_ms,
                &temp_path,
            );
            let _ = fs::remove_file(&temp_path);
            let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                if s.preview.media_id == Some(media_id) {
                    s.preview.cover_capture_in_progress = false;
                }
                match result {
                    Ok(_) => {
                        s.set_status("已设置视频封面");
                        s.thumbs.invalidate(media_id);
                        if let Some(record) = s.item_by_id(media_id).map(|item| item.record.clone())
                        {
                            s.request_thumbs_for_records(vec![record]);
                        }
                    }
                    Err(error) => {
                        s.set_status("设置视频封面失败");
                        s.show_error("设置视频封面失败", error);
                    }
                }
            })));
        });
    }

    // ── Markers ─────────────────────────────────────────────────────────────

    pub fn request_add_marker(&mut self) {
        if !self.preview.is_video || !self.preview.show_video || self.preview.is_missing {
            self.set_status("视频尚未准备好，无法添加标记。");
            return;
        }
        let Some(media_id) = self.preview.media_id else {
            return;
        };
        let position_ms = self.preview.position_ms;
        let time_text = format_rules::format_time(position_ms);
        self.dialog = Some(DialogState::TextPrompt(TextPromptDialogState {
            title: "添加进度标记".to_string(),
            label: format!("当前进度 {time_text}。可以为这个标记添加备注（留空则只记录时间点）："),
            edit: TextEdit::default(),
            error_text: None,
            purpose: TextPromptPurpose::AddMarker {
                media_id,
                position_ms,
            },
        }));
    }

    pub fn request_edit_marker(&mut self, marker_id: i64) {
        let Some(marker) = self
            .preview
            .markers
            .iter()
            .find(|marker| marker.id == marker_id)
            .cloned()
        else {
            return;
        };
        let Some(media_id) = self.preview.media_id else {
            return;
        };
        let time_text = format_rules::format_time(marker.position_ms);
        self.dialog = Some(DialogState::TextPrompt(TextPromptDialogState {
            title: "编辑标记备注".to_string(),
            label: format!("编辑 {time_text} 的标记备注（留空则只保留时间点）："),
            edit: TextEdit::new(marker.note),
            error_text: None,
            purpose: TextPromptPurpose::EditMarker {
                marker_id,
                media_id,
            },
        }));
    }

    pub fn delete_marker(&mut self, marker_id: i64) {
        let Some(services) = self.services() else {
            return;
        };
        let backend = services.backend.clone();
        let media_id = self.preview.media_id;
        let tx = self.make_poster();
        self.preview.markers.retain(|marker| marker.id != marker_id);
        self.spawn_task("frameshelf-delete-marker", move || {
            let result = backend.remove_marker(marker_id).map_err(|e| e.to_string());
            let _ = tx.send(UiMessage::Apply(Box::new(
                move |s: &mut AppState| match result {
                    Ok(()) => s.set_status("已删除标记"),
                    Err(error) => {
                        s.show_error("删除标记失败", error);
                        if s.preview.media_id == media_id {
                            s.load_markers_for_preview(media_id.unwrap_or(0));
                        }
                    }
                },
            )));
        });
    }

    pub fn jump_to_marker(&mut self, marker_id: i64) {
        let Some(marker) = self
            .preview
            .markers
            .iter()
            .find(|marker| marker.id == marker_id)
            .cloned()
        else {
            return;
        };
        if self.preview.is_missing {
            self.set_status("视频尚未准备好，无法跳转。");
            return;
        }
        if !self.preview.show_video {
            self.preview_play_pause();
        }
        if self.preview.show_video {
            self.seek_preview_to(marker.position_ms);
            if !self.preview.is_playing {
                self.preview.is_playing = true;
                if let Some(player) = &self.preview.player {
                    let _ = player.set_paused(false);
                }
            }
        } else {
            self.preview.pending_seek_ms = Some(marker.position_ms);
        }
    }

    pub fn add_marker_sync(
        &mut self,
        media_id: i64,
        position_ms: i64,
        note: Option<&str>,
    ) -> Result<(), String> {
        let Some(services) = self.services() else {
            return Err("未打开资源库。".to_string());
        };
        let marker = services
            .backend
            .add_marker(media_id, position_ms, note)
            .map_err(|e| e.to_string())?;
        if self.preview.media_id == Some(media_id) {
            self.preview.markers.push(marker);
            self.preview
                .markers
                .sort_by_key(|marker| (marker.position_ms, marker.id));
        }
        Ok(())
    }

    pub fn update_marker_note_sync(&mut self, marker_id: i64, note: &str) -> Result<(), String> {
        let Some(services) = self.services() else {
            return Err("未打开资源库。".to_string());
        };
        let normalized = frameshelf_core::models::MediaMarker::normalize_note(Some(note));
        services
            .backend
            .update_marker_note(
                marker_id,
                if normalized.is_empty() {
                    None
                } else {
                    Some(normalized.as_str())
                },
            )
            .map_err(|e| e.to_string())?;
        if let Some(marker) = self
            .preview
            .markers
            .iter_mut()
            .find(|marker| marker.id == marker_id)
        {
            marker.note = normalized;
        }
        Ok(())
    }

    // ── Rating, tags, rating note ───────────────────────────────────────────

    pub fn primary_rating(&self) -> i32 {
        self.primary_item()
            .map(|item| item.record.rating)
            .unwrap_or(0)
    }

    pub fn rating_summary(&self) -> String {
        if self.browse.selection.selected.is_empty() {
            "未评分".to_string()
        } else {
            let rating = self.primary_rating();
            if rating <= 0 {
                "未评分".to_string()
            } else {
                format!("{rating} 星")
            }
        }
    }

    pub fn click_rating_star(&mut self, star: i32) {
        let ids = self.selected_ids_in_display_order();
        if ids.is_empty() {
            return;
        }
        let star = star.clamp(0, 5);
        let current = self.primary_rating();
        let new_rating = if current == star { 0 } else { star };
        let id_set: std::collections::HashSet<i64> = ids.iter().copied().collect();
        // 乐观更新：先记下旧值，写库失败时恢复。
        let mut previous: std::collections::HashMap<i64, i32> =
            std::collections::HashMap::with_capacity(ids.len());
        for item in &mut self.browse.items {
            if id_set.contains(&item.record.id) {
                previous.insert(item.record.id, item.record.rating);
                item.record.rating = new_rating;
            }
        }
        let Some(services) = self.services() else {
            return;
        };
        let backend = services.backend.clone();
        let tx = self.make_poster();
        let resort = self.browse.sort_field == frameshelf_core::models::MediaSortField::Rating;
        self.spawn_task("frameshelf-set-rating", move || {
            let result = backend
                .set_rating(&ids, new_rating)
                .map_err(|e| e.to_string());
            let _ = tx.send(UiMessage::Apply(Box::new(
                move |s: &mut AppState| match result {
                    Ok(()) => {
                        s.set_status(if new_rating == 0 {
                            "已清除评分".to_string()
                        } else {
                            format!("已设置为 {new_rating} 星")
                        });
                        // 按评分排序时新评分会改变顺序：重新查询而不是留着过期的顺序。
                        if resort {
                            s.reload_browse_async(true);
                        }
                    }
                    Err(error) => {
                        // 写库失败：撤销乐观更新，避免界面与数据库不一致。
                        for item in &mut s.browse.items {
                            if let Some(rating) = previous.get(&item.record.id) {
                                item.record.rating = *rating;
                            }
                        }
                        s.show_error("设置评分失败", error);
                    }
                },
            )));
        });
    }

    pub fn assigned_tags(&self) -> Vec<(Tag, bool)> {
        let selected: Vec<&BrowseItem> = self
            .browse
            .items
            .iter()
            .filter(|item| self.browse.selection.selected.contains(&item.record.id))
            .collect();
        if selected.is_empty() {
            return Vec::new();
        }
        let mut map: std::collections::BTreeMap<i64, (Tag, usize)> = Default::default();
        for item in &selected {
            for tag in &item.tags {
                let entry = map.entry(tag.id).or_insert_with(|| (tag.clone(), 0));
                entry.1 += 1;
            }
        }
        let total = selected.len();
        let mut result: Vec<(Tag, bool)> = map
            .into_values()
            .map(|(mut tag, count)| {
                tag.media_count = count as i32;
                (tag, count < total)
            })
            .collect();
        result.sort_by(|a, b| {
            a.0.name
                .to_lowercase()
                .cmp(&b.0.name.to_lowercase())
                .then_with(|| a.0.name.cmp(&b.0.name))
        });
        result
    }

    pub fn open_add_tags_dialog(&mut self) {
        let ids = self.selected_ids_in_display_order();
        if ids.is_empty() {
            return;
        }
        self.dialog = Some(DialogState::TagPicker(TagPickerDialogState {
            media_ids: ids,
            search_edit: TextEdit::default(),
            show_assigned: false,
            collapsed_sections: Default::default(),
            checked_new: Default::default(),
            error_text: None,
        }));
    }

    pub fn confirm_tag_picker(&mut self) {
        let Some(DialogState::TagPicker(picker)) = self.dialog.take() else {
            return;
        };
        if picker.checked_new.is_empty() {
            self.show_error("添加标签", "请至少选择一个要添加的标签。");
            return;
        }
        let Some(services) = self.services() else {
            return;
        };
        let backend = services.backend.clone();
        let ids = picker.media_ids.clone();
        let tag_ids: Vec<i64> = picker.checked_new.iter().copied().collect();
        let tx = self.make_poster();
        self.spawn_task("frameshelf-add-tags", move || {
            let mut result: Result<(), String> = Ok(());
            for tag_id in tag_ids {
                if let Err(error) = backend.add_tag_to_media(&ids, tag_id) {
                    result = Err(error.to_string());
                    break;
                }
            }
            let _ = tx.send(UiMessage::Apply(Box::new(
                move |s: &mut AppState| match result {
                    Ok(()) => {
                        s.set_status(format!("已为 {} 个媒体添加标签", ids.len()));
                        s.reload_browse_async(true);
                    }
                    Err(error) => s.show_error("添加标签失败", error),
                },
            )));
        });
    }

    pub fn remove_tag_from_selected(&mut self, tag_id: i64) {
        let ids = self.selected_ids_in_display_order();
        if ids.is_empty() {
            return;
        }
        let Some(services) = self.services() else {
            return;
        };
        let backend = services.backend.clone();
        let tx = self.make_poster();
        self.spawn_task("frameshelf-remove-tag", move || {
            let result = backend
                .remove_tag_from_media(&ids, tag_id)
                .map_err(|e| e.to_string());
            let _ = tx.send(UiMessage::Apply(Box::new(
                move |s: &mut AppState| match result {
                    Ok(()) => {
                        s.set_status("已移除标签");
                        s.reload_browse_async(true);
                    }
                    Err(error) => s.show_error("移除标签失败", error),
                },
            )));
        });
    }

    pub fn open_rating_note_dialog(&mut self) {
        self.dialog = Some(DialogState::RatingNote(RatingNoteDialogState {
            edit: TextEdit::new(self.library.rating_note.clone()),
        }));
    }

    pub fn confirm_rating_note(&mut self) {
        let Some(DialogState::RatingNote(dialog)) = self.dialog.as_ref() else {
            return;
        };
        let normalized = rating_note::normalize(Some(&dialog.edit.text));
        let Some(services) = self.services() else {
            self.show_error("保存评分备注失败", "未打开资源库");
            return;
        };
        // 写库是阻塞调用（网络盘或繁忙的磁盘上可能很慢），放到后台任务里。
        let backend = services.backend.clone();
        let tx = self.make_poster();
        self.spawn_task("frameshelf-save-rating-note", move || {
            let result = backend
                .save_rating_note(&normalized)
                .map_err(|error| error.to_string());
            let _ = tx.send(UiMessage::Apply(Box::new(
                move |s: &mut AppState| match result {
                    Ok(()) => {
                        if matches!(s.dialog, Some(DialogState::RatingNote(_))) {
                            s.dialog = None;
                        }
                        s.library.rating_note = normalized.clone();
                        s.set_status(if normalized.is_empty() {
                            "已清除评分备注".to_string()
                        } else {
                            "已保存评分备注".to_string()
                        });
                    }
                    Err(error) => s.show_error("保存评分备注失败", error),
                },
            )));
        });
    }

    pub fn rating_note_hint(&self) -> String {
        let note = self.library.rating_note.trim();
        if note.is_empty() {
            "暂无评分备注，点击添加".to_string()
        } else {
            note.to_string()
        }
    }

    pub fn format_media_kind(kind: MediaKind) -> &'static str {
        match kind {
            MediaKind::Image => "图片",
            MediaKind::Video => "视频",
        }
    }
}

static CAPTURE_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_capture_path(media_id: i64) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let sequence = CAPTURE_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "frameshelf-cover-{media_id}-{}-{nanos}-{sequence}.jpg",
        std::process::id()
    ))
}

fn capture_and_save_cover(
    player: Option<&Arc<dyn PlaybackController>>,
    provider: Option<&dyn frameshelf_core::traits::ThumbnailProvider>,
    library: &frameshelf_core::models::Library,
    record: &MediaRecord,
    position_ms: i64,
    temp_path: &Path,
) -> Result<PathBuf, String> {
    if let Some(parent) = temp_path.parent() {
        fs::create_dir_all(parent).map_err(|error| format!("无法创建临时目录：{error}"))?;
    }
    let _ = fs::remove_file(temp_path);

    let mut capture_error = "播放器尚未准备好".to_string();
    if let Some(player) = player {
        capture_error = match player.capture_frame(temp_path) {
            Ok(()) if is_non_empty_file(temp_path) => {
                return frameshelf_core::services::covers::save_cover(
                    library, record.id, temp_path,
                )
                .map_err(|error| error.to_string());
            }
            Ok(()) => "播放器未生成封面图像".to_string(),
            Err(error) => error,
        };
    }

    // 当前播放画面无法直接截取时，回退到按当前播放位置独立截帧。
    let _ = fs::remove_file(temp_path);
    if let Some(provider) = provider {
        let cancel = CancelToken::new();
        match provider.capture_cover_frame(library, record, position_ms, temp_path, &cancel) {
            Ok(true) if is_non_empty_file(temp_path) => {
                return frameshelf_core::services::covers::save_cover(
                    library, record.id, temp_path,
                )
                .map_err(|error| error.to_string());
            }
            Ok(true) => {
                capture_error = "未生成封面图像".to_string();
            }
            Ok(false) => {}
            Err(frameshelf_core::Error::Cancelled) => {
                return Err("已取消生成封面。".to_string());
            }
            Err(error) => {
                capture_error = format!("{capture_error}；{error}");
            }
        }
    }
    Err(format!("无法截取当前画面：{capture_error}"))
}

fn is_non_empty_file(path: &Path) -> bool {
    fs::metadata(path)
        .map(|metadata| metadata.is_file() && metadata.len() > 0)
        .unwrap_or(false)
}

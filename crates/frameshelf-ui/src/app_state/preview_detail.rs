//! Preview, detail metadata, rating, rating note, tags and markers.

use frameshelf_core::cancel::CancelToken;
use frameshelf_core::models::{MediaKind, MediaMetadata, MediaRecord, Tag};
use frameshelf_core::rules::{format as format_rules, playback_rates, rating_note};
use rune::{Key, KeyEvent, TextEdit, Tx};

use super::{
    AppState, BrowseItem, DialogState, PreviewState, RatingNoteDialogState, TagPickerDialogState,
    TextPromptDialogState, TextPromptPurpose, UiMessage,
};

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
        self.preview.volume = 80;
        self.preview.is_muted = false;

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
                self.preview.time_live.set(format_rules::format_time(0));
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
        let loader = services.image_loader.clone();
        let token = self.preview.load_token;
        let media_id = record.id;
        self.preview.is_loading = true;
        self.preview.is_thumbnail = false;
        let Some(loader) = loader else {
            // Fall back to cached thumbnail when no image decoder is configured.
            self.preview.is_loading = false;
            self.preview.message = Some("无法解码此图片。".to_string());
            return;
        };
        let tx = self.make_poster();
        self.spawn_task("frameshelf-preview-image", move || {
            let result = if path.is_file() {
                loader.load_image(&path, 4096)
            } else {
                None
            };
            let exists = path.is_file();
            let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                if s.preview.media_id != Some(media_id) || s.preview.load_token != token {
                    return;
                }
                s.preview.is_loading = false;
                match result {
                    Some(bitmap) if exists => {
                        s.preview.image_size = (bitmap.width, bitmap.height);
                        s.preview.image = Some(bitmap.into_pixels());
                        s.preview.message = None;
                    }
                    _ => {
                        s.preview.image = None;
                        s.preview.message = Some(if exists {
                            "无法解码此图片。".to_string()
                        } else {
                            "文件不存在。".to_string()
                        });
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
        let backend = services.backend.clone();
        let tx = self.make_poster();
        self.spawn_task("frameshelf-load-markers", move || {
            let markers = backend.get_markers(media_id).unwrap_or_default();
            let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                if s.preview.media_id == Some(media_id)
                    && s.preview.marker_load_token == token
                    && s.preview.marker_editing_enabled
                {
                    s.preview.markers = markers;
                }
            })));
        });
    }

    pub fn schedule_primary_metadata(&mut self) {
        let Some(primary_id) = self.browse.selection.primary else {
            self.browse.metadata_loading = None;
            return;
        };
        let Some(item) = self.item_by_id(primary_id).cloned() else {
            return;
        };
        if item.metadata.is_some() {
            if let Some(metadata) = &item.metadata
                && item.record.kind == MediaKind::Video
            {
                self.preview.duration_ms = metadata.duration_ms.unwrap_or(0);
            }
            self.browse.metadata_loading = None;
            return;
        }
        let Some(services) = self.services() else {
            return;
        };
        let backend = services.backend.clone();
        let reader = services.metadata_reader.clone();
        let library = services.library.clone();
        let playback = services.playback.clone();
        self.browse.metadata_generation = self.browse.metadata_generation.wrapping_add(1);
        let token = self.browse.metadata_generation;
        self.browse.metadata_loading = Some(primary_id);
        let tx = self.make_poster();
        self.spawn_task("frameshelf-detail-metadata", move || {
            let existing = backend.get_metadata(primary_id).ok().flatten();
            let metadata = match existing {
                Some(metadata) => Some(metadata),
                None => {
                    if let Some(reader) = reader {
                        let cancel = CancelToken::new();
                        let _ = frameshelf_core::services::metadata::ensure_video_metadata(
                            &item.record,
                            &library,
                            backend.as_ref(),
                            reader.as_ref(),
                            &cancel,
                            Some(playback.as_ref()),
                        );
                        backend.get_metadata(primary_id).ok().flatten()
                    } else {
                        None
                    }
                }
            };
            let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                if s.browse.metadata_generation != token {
                    return;
                }
                s.browse.metadata_loading = None;
                if let Some(metadata) = metadata {
                    s.apply_metadata_to_item(primary_id, metadata, backend.as_ref());
                }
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

    // ── Playback state machine (Phase 3; actual libmpv wired in Phase 4) ────

    fn stop_preview_internal(&mut self) {
        self.preview.playback_lease = None;
        self.preview.reset_playback_visuals();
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
            if self.preview.playback_lease.is_none()
                && let Some(record) = self
                    .preview
                    .media_id
                    .and_then(|id| self.item_by_id(id))
                    .map(|item| item.record.clone())
                && let Some(path) = self.current_record_path(&record)
            {
                self.preview.playback_lease = services
                    .playback
                    .begin_playback(path.to_string_lossy().as_ref())
                    .ok();
            }
            self.preview.show_video = true;
            self.preview.is_playing = true;
            self.preview.position_ms = 0;
            self.preview.applied_playback_rate = Some(self.preview.playback_rate);
            self.preview.message = None;
            self.preview.seek_live.snap(0.0);
            self.preview.time_live.set("00:00");
            if let Some(pending) = self.preview.pending_seek_ms.take() {
                self.seek_preview_to(pending);
            }
            self.sync_playback_status_text();
        } else {
            self.preview.is_playing = !self.preview.is_playing;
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
        let position = position_ms.clamp(0, duration);
        self.preview.position_ms = position;
        let fraction = if duration > 0 {
            position as f32 / duration as f32
        } else {
            0.0
        };
        self.preview.seek_live.snap(fraction.clamp(0.0, 1.0));
        self.preview
            .time_live
            .set(format_rules::format_time(position));
    }

    pub fn preview_seek_relative(&mut self, delta_ms: i64) {
        if !self.preview.show_video {
            return;
        }
        let target =
            (self.preview.position_ms + delta_ms).clamp(0, self.preview.duration_ms.max(0));
        self.seek_preview_to(target);
    }

    pub fn preview_set_speed(&mut self, rate: f64) {
        let normalized = playback_rates::normalize(rate);
        self.preview.playback_rate = normalized;
        self.settings.playback_rate = normalized;
        if self.preview.show_video {
            self.preview.applied_playback_rate = Some(normalized);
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

    pub fn preview_set_volume(&mut self, volume: i32) {
        let volume = volume.clamp(0, 100);
        let previous = self.preview.volume;
        self.preview.volume = volume;
        if volume > previous && self.preview.is_muted {
            self.preview.is_muted = false;
        }
    }

    pub fn preview_adjust_volume(&mut self, delta: i32) {
        self.preview_set_volume(self.preview.volume + delta);
    }

    pub fn toggle_preview_mute(&mut self) {
        self.preview.is_muted = !self.preview.is_muted;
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
        self.dialog = Some(DialogState::TextPrompt(TextPromptDialogState {
            title: "添加标记备注".to_string(),
            label: "备注（可留空）".to_string(),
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
        self.dialog = Some(DialogState::TextPrompt(TextPromptDialogState {
            title: "编辑标记备注".to_string(),
            label: "备注".to_string(),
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
            "—".to_string()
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
        for item in &mut self.browse.items {
            if ids.contains(&item.record.id) {
                item.record.rating = new_rating;
            }
        }
        let Some(services) = self.services() else {
            return;
        };
        let backend = services.backend.clone();
        let tx = self.make_poster();
        self.spawn_task("frameshelf-set-rating", move || {
            let result = backend
                .set_rating(&ids, new_rating)
                .map_err(|e| e.to_string());
            let _ = tx.send(UiMessage::Apply(Box::new(
                move |s: &mut AppState| match result {
                    Ok(()) => s.set_status(if new_rating == 0 {
                        "已清除评分".to_string()
                    } else {
                        format!("已设置为 {new_rating} 星")
                    }),
                    Err(error) => s.show_error("设置评分失败", error),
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
            edit: TextEdit::new(self.settings.rating_note.clone()),
        }));
    }

    pub fn confirm_rating_note(&mut self) {
        let Some(DialogState::RatingNote(dialog)) = self.dialog.take() else {
            return;
        };
        let normalized = rating_note::normalize(Some(&dialog.edit.text));
        self.settings.rating_note = normalized.clone();
        self.persist_settings();
        self.set_status(if normalized.is_empty() {
            "已清除评分备注".to_string()
        } else {
            "已保存评分备注".to_string()
        });
    }

    pub fn rating_note_hint(&self) -> String {
        let note = self.settings.rating_note.trim();
        if note.is_empty() {
            "点击添加评分备注".to_string()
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

    #[allow(dead_code)]
    pub(crate) fn _preview_marker_state_marker(&self) -> Option<&PreviewState> {
        Some(&self.preview)
    }
}

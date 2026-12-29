//! Duplicate-videos second window state, scanning, grouping and manual merge.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use frameshelf_core::cancel::CancelToken;
use frameshelf_core::models::{
    DuplicateCandidate, DuplicateGroup, DuplicateGroupVisualKind, DuplicateScanOptions,
    DuplicateScanProgress, DuplicateScanResult, DuplicateScanStage, MediaKind, MediaLocationKind,
    MediaQuery, VideoDurationEntry,
};
use frameshelf_core::rules::duplicate_grouping as duplicate_rules;
use frameshelf_core::services::duplicate_scan::{self, ManualGroups};
use rune::{Key, KeyEvent, SharedWindowSpec, Tx};

use super::preview_detail::{ensure_preview_player, poll_preview_player, start_preview_file};
use super::{
    AppState, DuplicateGroupState, DuplicateRow, DuplicateWindowState, MessageAction, PreviewState,
    UiMessage,
};
use crate::thumbs::ThumbStore;

pub const DUPLICATE_WINDOW_KEY: &str = "duplicates";

/// 查重窗口缩略图缓存的固定上限。解码后的 RGBA 常驻内存因此与候选数无关；
/// 只有可见行（及少量预留）会请求缩略图，滚出视口的会被 LRU 回收。
const DUPLICATE_THUMB_CAP: usize = 256;

/// 可见行范围上下各多请求的行数。
const DUPLICATE_THUMB_OVERSCAN_ROWS: usize = 8;

/// 窗口尚未报告可见行时，只为列表最前面的这么多行请求缩略图。
const DUPLICATE_THUMB_INITIAL_ROWS: usize = 64;

pub fn matching_group_for(state: &DuplicateWindowState, media_id: i64) -> Option<&DuplicateGroup> {
    state
        .groups
        .iter()
        .map(|group| &group.group)
        .find(|group| group.items.iter().any(|item| item.record.id == media_id))
}

impl DuplicateWindowState {
    pub fn new(scope_folder: String, tolerance_ms: i64, preview_ratio: f64) -> Self {
        Self {
            is_open: true,
            scope_folder,
            include_subfolders: false,
            compare_thumbnails: true,
            tolerance_ms,
            picture_tolerance_percent: duplicate_rules::default_picture_tolerance_percent(),
            is_scanning: false,
            scan_text: String::new(),
            scan_percent: 0.0,
            cancel: None,
            result: None,
            groups: Vec::new(),
            rows: Vec::new(),
            visible_rows: 0..0,
            manual: ManualGroups::new(),
            checked: HashMap::new(),
            selected_ids: HashSet::new(),
            selection_anchor: None,
            current_item: None,
            preview: PreviewState::new(false),
            preview_ratio: preview_ratio.clamp(0.15, 0.75),
            scan_error: None,
            scan_cancelled: false,
            pending_remove_ids: Vec::new(),
            pending_reveal_id: None,
            thumbs: ThumbStore::new(DUPLICATE_THUMB_CAP),
        }
    }

    /// 重建展平后的行列表；改动 `groups` 或展开状态之后必须调用。
    pub fn refresh_rows(&mut self) {
        let mut rows = Vec::with_capacity(self.groups.len());
        for (group_index, group) in self.groups.iter().enumerate() {
            rows.push(DuplicateRow::Group(group_index));
            if group.is_expanded {
                for item in 0..group.group.items.len() {
                    rows.push(DuplicateRow::Item {
                        group: group_index,
                        item,
                    });
                }
            }
        }
        self.rows = rows;
    }

    /// 行号对应的成员记录。
    pub fn row_record(&self, row: usize) -> Option<&frameshelf_core::models::MediaRecord> {
        match self.rows.get(row)? {
            DuplicateRow::Group(_) => None,
            DuplicateRow::Item { group, item } => self
                .groups
                .get(*group)?
                .group
                .items
                .get(*item)
                .map(|candidate| &candidate.record),
        }
    }

    /// 需要缩略图的行范围：可见行加少量预留；可见范围未知时取列表最前面的一段。
    fn thumbnail_row_range(&self) -> std::ops::Range<usize> {
        let total = self.rows.len();
        if self.visible_rows.start < self.visible_rows.end && self.visible_rows.start < total {
            let start = self
                .visible_rows
                .start
                .saturating_sub(DUPLICATE_THUMB_OVERSCAN_ROWS);
            let end = (self.visible_rows.end + DUPLICATE_THUMB_OVERSCAN_ROWS).min(total);
            return start..end;
        }
        0..total.min(DUPLICATE_THUMB_INITIAL_ROWS)
    }

    fn records_in_rows(
        &self,
        range: std::ops::Range<usize>,
        only_missing: bool,
    ) -> Vec<frameshelf_core::models::MediaRecord> {
        let end = range.end.min(self.rows.len());
        let start = range.start.min(end);
        (start..end)
            .filter_map(|row| self.row_record(row))
            .filter(|record| !only_missing || self.thumbs.needs_load(record.id))
            .cloned()
            .collect()
    }

    pub fn checked_for(&self, group: &DuplicateGroup, candidate: &DuplicateCandidate) -> bool {
        let id = candidate.record.id;
        if let Some(checked) = self.checked.get(&id) {
            return *checked;
        }
        self.default_checked(group, candidate)
    }

    fn default_checked(&self, group: &DuplicateGroup, candidate: &DuplicateCandidate) -> bool {
        let alone = group.visual_kind == DuplicateGroupVisualKind::SinglePicture;
        if alone || candidate.is_suggested_keep {
            return false;
        }
        if group.visual_kind == DuplicateGroupVisualKind::Manual {
            return true;
        }
        !duplicate_scan::is_visually_different_with_tolerance(
            group,
            candidate,
            self.picture_tolerance_percent,
        )
    }

    pub fn rebuild_groups(&mut self, tolerance_ms: i64, compare_thumbnails: bool) {
        self.tolerance_ms = tolerance_ms;
        let Some(result) = &self.result else {
            self.groups.clear();
            self.refresh_rows();
            return;
        };
        let entries: Vec<VideoDurationEntry> = result
            .candidates
            .iter()
            .map(|candidate| VideoDurationEntry {
                record: candidate.record.clone(),
                duration_ms: candidate.duration_ms,
                width: candidate.width,
                height: candidate.height,
                visual_hash: if compare_thumbnails {
                    candidate.visual_hash
                } else {
                    None
                },
            })
            .collect();
        let (automatic, candidates) = duplicate_rules::regroup_with_picture_tolerance(
            &entries,
            tolerance_ms,
            compare_thumbnails,
            self.picture_tolerance_percent,
        );
        let merged = self.manual.apply_to(&automatic, &candidates);
        let old_expanded: HashMap<(i64, Vec<i64>), bool> = self
            .groups
            .iter()
            .map(|group| {
                (
                    (
                        group.group.anchor_ms(),
                        group
                            .group
                            .items
                            .iter()
                            .map(|item| item.record.id)
                            .collect::<Vec<_>>(),
                    ),
                    group.is_expanded,
                )
            })
            .collect();
        self.groups = merged
            .into_iter()
            .map(|group| {
                let key = (
                    group.anchor_ms(),
                    group
                        .items
                        .iter()
                        .map(|item| item.record.id)
                        .collect::<Vec<_>>(),
                );
                let is_expanded = old_expanded.get(&key).copied().unwrap_or(true);
                DuplicateGroupState { group, is_expanded }
            })
            .collect();
        let valid_ids: HashSet<i64> = self
            .groups
            .iter()
            .flat_map(|group| group.group.items.iter().map(|item| item.record.id))
            .collect();
        self.checked.retain(|id, _| valid_ids.contains(id));
        self.selected_ids.retain(|id| valid_ids.contains(id));
        if let Some(current) = self.current_item
            && !valid_ids.contains(&current)
        {
            self.current_item = None;
        }
        if let Some(result) = self.result.as_mut() {
            result.candidates = candidates;
            result.tolerance_ms = tolerance_ms;
            result.picture_tolerance_percent = self.picture_tolerance_percent;
            result.compared_thumbnails = compare_thumbnails;
        }
        self.refresh_rows();
        self.sync_preview();
    }

    pub fn flattened_ids(&self) -> Vec<i64> {
        let mut ids = Vec::new();
        for group in &self.groups {
            if !group.is_expanded {
                continue;
            }
            for item in &group.group.items {
                ids.push(item.record.id);
            }
        }
        ids
    }

    pub fn candidate(&self, media_id: i64) -> Option<&DuplicateCandidate> {
        self.groups
            .iter()
            .flat_map(|group| group.group.items.iter())
            .find(|item| item.record.id == media_id)
    }

    pub fn current_candidate(&self) -> Option<&DuplicateCandidate> {
        self.current_item.and_then(|id| self.candidate(id))
    }

    pub fn checked_ids(&self) -> Vec<i64> {
        let mut ids = Vec::new();
        for group in &self.groups {
            for item in &group.group.items {
                if self.checked_for(&group.group, item) {
                    ids.push(item.record.id);
                }
            }
        }
        ids
    }

    /// 已勾选的数量与总大小；单次遍历，避免每个勾选项再线性查找一次。
    fn checked_summary(&self) -> (usize, i64) {
        let mut count = 0usize;
        let mut bytes = 0i64;
        for group_state in &self.groups {
            for item in &group_state.group.items {
                if self.checked_for(&group_state.group, item) {
                    count += 1;
                    bytes += item.record.size_bytes;
                }
            }
        }
        (count, bytes)
    }

    pub fn checked_size(&self) -> i64 {
        self.checked_summary().1
    }

    pub fn selection_text(&self) -> String {
        let (count, bytes) = self.checked_summary();
        if count == 0 {
            "勾选要移出资源库的副本".to_string()
        } else {
            format!(
                "已选 {count} 项 · 可释放约 {}",
                frameshelf_core::rules::format::format_size(bytes)
            )
        }
    }

    pub fn selected_row_count(&self) -> usize {
        self.groups
            .iter()
            .flat_map(|group| group.group.items.iter())
            .filter(|item| self.selected_ids.contains(&item.record.id))
            .count()
    }

    pub fn merge_hint_text(&self) -> String {
        let count = self.selected_row_count();
        if count == 0 {
            "Ctrl / Shift 点击可多选行，再点「合并所选」；合并后可用「设为保留」指定保留项"
                .to_string()
        } else {
            format!("已选 {count} 行")
        }
    }

    pub fn summary_text(&self) -> String {
        let Some(result) = &self.result else {
            return "正在查找疑似重复的视频…".to_string();
        };
        if result.video_count == 0 {
            return "这个文件夹里没有视频。".to_string();
        }
        let duplicate_groups = self
            .groups
            .iter()
            .filter(|group| group.group.items.len() >= 2)
            .count();
        let duplicated: usize = self
            .groups
            .iter()
            .filter(|group| group.group.items.len() >= 2)
            .map(|group| group.group.items.len())
            .sum();
        let alone = self.groups.len().saturating_sub(duplicate_groups);
        let visual = if result.compared_thumbnails {
            if result.fingerprint_missing_count > 0 {
                format!(
                    " · 画面比对 {} 个（{} 个无缩略图）",
                    result.fingerprinted_count, result.fingerprint_missing_count
                )
            } else {
                format!(" · 画面比对 {} 个", result.fingerprinted_count)
            }
        } else {
            String::new()
        };
        let alone_text = if alone > 0 {
            format!(" · 画面不同 {alone} 个")
        } else {
            String::new()
        };
        format!(
            "视频 {} 个 · 已比对 {} 个 · 疑似重复 {duplicate_groups} 组（{duplicated} 个视频）{alone_text}{visual}",
            result.video_count, result.compared_count
        )
    }

    pub fn detail_text(&self) -> String {
        let Some(result) = &self.result else {
            return String::new();
        };
        let mut skipped = Vec::new();
        if result.unreadable_count > 0 {
            skipped.push(format!("{} 个视频读不出时长", result.unreadable_count));
        }
        if result.missing_count > 0 {
            skipped.push(format!("{} 个视频已丢失", result.missing_count));
        }
        let hint = if result.compared_thumbnails && result.fingerprinted_count > 0 {
            let picture_tolerance =
                duplicate_rules::resolve_picture_tolerance(self.picture_tolerance_percent);
            if picture_tolerance.percent >= 100 {
                "已同时比对缩略图画面（容差：完全相同）；结果仍是“疑似”，请人工确认。".to_string()
            } else {
                format!(
                    "已同时比对缩略图画面（相似度容差 {}）；结果仍是“疑似”，请人工确认。",
                    picture_tolerance.label
                )
            }
        } else {
            "仅按时长判断，请人工确认。".to_string()
        };
        if skipped.is_empty() {
            hint
        } else {
            format!("未参与比对：{}。{hint}", skipped.join("，"))
        }
    }

    pub fn empty_text(&self) -> String {
        if !self.groups.is_empty() || self.is_scanning {
            return String::new();
        }
        if let Some(error) = &self.scan_error {
            return format!("查重失败：{error}");
        }
        if self.scan_cancelled {
            return "扫描已取消。".to_string();
        }
        let Some(result) = &self.result else {
            return String::new();
        };
        if result.video_count == 0 {
            return "这个文件夹里没有视频，无法按时长比对。".to_string();
        }
        if result.compared_count <= 1 {
            return if result.compared_count == 0 {
                "没有读到任何视频的时长，无法按时长比对。".to_string()
            } else {
                "只有 1 个视频有可用时长，没有可比对的对象。".to_string()
            };
        }
        let tolerance = if self.tolerance_ms <= 0 {
            "完全相同".to_string()
        } else {
            format!("不到 {} 秒", self.tolerance_ms as f64 / 1000.0)
        };
        format!(
            "没有发现疑似重复的视频（{} 个视频的时长都相差 {tolerance} 以上）。",
            result.compared_count
        )
    }

    pub fn sync_preview(&mut self) {
        self.preview.stop_playback();
        let Some(id) = self.current_item else {
            self.preview.media_id = None;
            self.preview.reset_for_media();
            return;
        };
        let Some(candidate) = self.candidate(id).cloned() else {
            self.current_item = None;
            self.preview.media_id = None;
            self.preview.reset_for_media();
            return;
        };
        self.preview.reset_for_media();
        self.preview.media_id = Some(id);
        self.preview.stored_path = Some(candidate.record.stored_path.clone());
        self.preview.is_video = candidate.record.kind == MediaKind::Video;
        self.preview.duration_ms = candidate.duration_ms;
        self.preview.sync_time_text();
        self.preview.is_seeking = false;
        self.preview.markers.clear();
        self.preview.marker_editing_enabled = false;
        self.preview.message = None;
    }
}

impl AppState {
    pub fn can_find_duplicates(&self) -> bool {
        let selected = &self.folder_tree.selected;
        self.has_library()
            && !self.is_busy()
            && selected.location_kind == Some(MediaLocationKind::Library)
            && selected
                .folder
                .as_deref()
                .is_some_and(|folder| !folder.is_empty())
    }

    pub fn open_duplicates_window(&mut self, tx: &mut Tx) {
        if !self.can_find_duplicates() {
            self.set_status("查重只对左侧选中的库内文件夹生效。");
            return;
        }
        if self.duplicate.is_some() {
            return;
        }
        let folder = self.folder_tree.selected.folder.clone().unwrap_or_default();
        let tolerance =
            duplicate_rules::resolve_tolerance(self.settings.duplicate_tolerance_ms).tolerance_ms;
        let picture_tolerance = duplicate_rules::resolve_picture_tolerance(
            self.settings.duplicate_picture_tolerance_percent,
        )
        .percent;
        let ratio = self.settings.duplicate_preview_ratio.clamp(0.15, 0.75);
        let mut state = DuplicateWindowState::new(folder, tolerance, ratio);
        state.picture_tolerance_percent = picture_tolerance;
        state.preview.volume = self.settings.playback_volume.clamp(0, 100);
        state
            .preview
            .volume_live
            .snap(state.preview.volume as f32 / 100.0);
        state.preview.is_muted = self.settings.playback_muted;
        let (w, h) = crate::layout::clamp_dialog_size(
            self.settings
                .dialog_size(frameshelf_core::models::AppSettings::DIALOG_SIZE_DUPLICATE_VIDEOS)
                .map(|size| (size.width as f32, size.height as f32)),
            (1000.0, 640.0),
            self.work_area,
            (1360.0, 900.0),
        );
        state.is_scanning = true;
        state.scan_text = "正在准备扫描…".to_string();
        self.duplicate_thumb_generation = self.duplicate_thumb_generation.wrapping_add(1);
        self.duplicate = Some(state);
        let mut spec = SharedWindowSpec::new(
            DUPLICATE_WINDOW_KEY,
            "FrameShelf · 查重",
            (w, h),
            crate::views::duplicates_window,
        )
        .min_size((1000.0, 640.0))
        .color_scheme(crate::theme::color_scheme(self.settings.theme))
        .poll(crate::poll_duplicates_window)
        .on_close(|s: &mut AppState, _| {
            s.on_duplicate_window_closed();
        });
        spec = match self.centered_popup_position((w, h)) {
            Some(position) => spec.logical_position(position),
            None => spec.centered(),
        };
        let handle = tx.open_shared_window(spec);
        if handle.is_closed() || handle.failure().is_some() {
            self.duplicate = None;
            self.duplicate_handle.handle = None;
            self.set_status("查重窗口打开失败，请关闭后重试");
            return;
        }
        self.duplicate_handle.handle = Some(handle);
        self.start_duplicate_scan();
    }

    /// 切换或关闭资源库时彻底停止查重状态、取消扫描并关闭共享窗口。
    pub(super) fn close_duplicate_for_library_change(&mut self) {
        self.duplicate_thumb_generation = self.duplicate_thumb_generation.wrapping_add(1);
        self.duplicate_scan_generation = self.duplicate_scan_generation.wrapping_add(1);
        if let Some(mut duplicate) = self.duplicate.take() {
            if let Some(cancel) = duplicate.cancel.take() {
                cancel.cancel();
            }
            let poster = self.make_poster();
            duplicate.preview.shutdown_player(Some(&poster));
        }
        if let Some(handle) = self.duplicate_handle.handle.take() {
            handle.close();
        }
    }

    pub fn on_duplicate_window_closed(&mut self) {
        let Some(mut duplicate) = self.duplicate.take() else {
            return;
        };
        self.duplicate_thumb_generation = self.duplicate_thumb_generation.wrapping_add(1);
        self.duplicate_scan_generation = self.duplicate_scan_generation.wrapping_add(1);
        if let Some(cancel) = duplicate.cancel.take() {
            cancel.cancel();
        }
        // Destroy the second mpv instance and release its file handle before
        // any pending remove/reveal action runs. The blocking teardown runs in
        // the background; the child window is released back on the UI thread.
        let poster = self.make_poster();
        duplicate.preview.shutdown_player(Some(&poster));
        self.settings.duplicate_preview_ratio = duplicate.preview_ratio.clamp(0.15, 0.75);
        self.persist_settings();
        self.duplicate_handle.handle = None;
        if !duplicate.pending_remove_ids.is_empty() {
            let ids = duplicate.pending_remove_ids.clone();
            self.confirm(
                "移出资源库",
                format!(
                    "要将勾选的 {} 个副本移出资源库吗？库内文件会送入回收站，外部引用只移除记录。",
                    ids.len()
                ),
                "移出",
                MessageAction::RemoveMedia { ids },
            );
        } else if let Some(id) = duplicate.pending_reveal_id {
            self.reveal_in_browser(id);
        }
    }

    pub fn start_duplicate_scan(&mut self) {
        let Some(services) = self.services() else {
            return;
        };
        let Some(duplicate) = self.duplicate.as_mut() else {
            return;
        };
        if let Some(cancel) = duplicate.cancel.take() {
            cancel.cancel();
        }
        // 全局代数：窗口关闭再打开后（窗口状态里的计数会从 0 重新开始），旧扫描的结果不会
        // 写进新窗口，也不会把新扫描的取消令牌清空。
        self.duplicate_scan_generation = self.duplicate_scan_generation.wrapping_add(1);
        let generation = self.duplicate_scan_generation;
        let scope_folder = duplicate.scope_folder.clone();
        let include_subfolders = duplicate.include_subfolders;
        let compare_thumbnails = duplicate.compare_thumbnails;
        let tolerance_ms = duplicate.tolerance_ms;
        let picture_tolerance_percent = duplicate.picture_tolerance_percent;
        duplicate.is_scanning = true;
        duplicate.scan_error = None;
        duplicate.scan_cancelled = false;
        duplicate.scan_text = "正在采集视频时长…".to_string();
        duplicate.scan_percent = 0.0;
        duplicate.result = None;
        duplicate.groups.clear();
        duplicate.refresh_rows();
        duplicate.visible_rows = 0..0;
        duplicate.checked.clear();
        duplicate.thumbs.clear();
        duplicate.selected_ids.clear();
        duplicate.current_item = None;
        duplicate.preview.stop_playback();
        duplicate.preview.reset_for_media();
        let cancel = CancelToken::new();
        duplicate.cancel = Some(cancel.clone());

        let library = services.library.clone();
        let backend = services.backend.clone();
        let (Some(thumbnails), Some(fingerprinter), Some(reader)) = (
            services.thumbnails.clone(),
            services.fingerprinter.clone(),
            services.metadata_reader.clone(),
        ) else {
            let error = if services.metadata_reader.is_none() {
                "未找到 MediaInfo（libmediainfo.dll），无法读取视频时长".to_string()
            } else {
                "媒体缩略图服务不可用，无法查重".to_string()
            };
            if let Some(duplicate) = self.duplicate.as_mut() {
                duplicate.is_scanning = false;
                duplicate.cancel = None;
                duplicate.scan_percent = 0.0;
                duplicate.scan_error = Some(error.clone());
                duplicate.scan_text = format!("扫描失败：{error}");
            }
            self.set_status(format!("查重失败：{error}"));
            return;
        };
        let playback = services.playback.clone();
        self.duplicate_counters.scans_started += 1;
        let tx = self.make_poster();
        let tx_progress = Arc::new(Mutex::new(tx.clone()));
        self.spawn_task("frameshelf-duplicate-scan", move || {
            let scope = MediaQuery {
                location_kind: Some(MediaLocationKind::Library),
                folder: Some(scope_folder),
                include_subfolders,
                ..MediaQuery::default()
            };
            let options = DuplicateScanOptions {
                tolerance_ms,
                picture_tolerance_percent,
                include_subfolders,
                compare_thumbnails,
            };
            let progress = {
                let tx_progress = tx_progress.clone();
                move |progress: DuplicateScanProgress| {
                    let tx = tx_progress
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .clone();
                    let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                        let Some(duplicate) = s.duplicate.as_mut() else {
                            return;
                        };
                        if s.duplicate_scan_generation != generation || !duplicate.is_scanning {
                            return;
                        }
                        duplicate.scan_percent = if progress.total > 0 {
                            f64::from(progress.completed) * 100.0 / f64::from(progress.total)
                        } else {
                            0.0
                        };
                        duplicate.scan_text = match progress.stage {
                            DuplicateScanStage::MeasuringDurations => format!(
                                "正在采集视频时长 {}/{}",
                                progress.completed, progress.total
                            ),
                            DuplicateScanStage::ComparingThumbnails => {
                                format!("正在比对画面 {}/{}", progress.completed, progress.total)
                            }
                            DuplicateScanStage::Grouping => "正在比对时长…".to_string(),
                        };
                    })));
                }
            };
            let options_clone = options.clone();
            let result = {
                let backend = backend.clone();
                let thumbnails = thumbnails.clone();
                let fingerprinter = fingerprinter.clone();
                let reader = reader.clone();
                let cancel = cancel.clone();
                let library = library.clone();
                let progress = Arc::new(progress);
                let progress_ref = progress.clone();
                let handle = std::thread::Builder::new()
                    .name("frameshelf-duplicate-scan-inner".to_string())
                    .spawn(move || {
                        let callback = move |p: DuplicateScanProgress| progress_ref(p);
                        duplicate_scan::scan(
                            &library,
                            backend.as_ref(),
                            &scope,
                            &options_clone,
                            thumbnails.as_ref(),
                            fingerprinter.as_ref(),
                            reader.as_ref(),
                            Some(playback.as_ref()),
                            Some(&callback),
                            &cancel,
                        )
                    });
                match handle {
                    Ok(join) => match join.join() {
                        Ok(result) => result,
                        Err(_) => Err(frameshelf_core::Error::Other(
                            "查重扫描线程异常".to_string(),
                        )),
                    },
                    Err(error) => Err(frameshelf_core::Error::Other(error.to_string())),
                }
            };
            let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                let Some(duplicate) = s.duplicate.as_mut() else {
                    return;
                };
                if s.duplicate_scan_generation != generation {
                    return;
                }
                duplicate.is_scanning = false;
                duplicate.cancel = None;
                match result {
                    Ok(result) => {
                        duplicate.scan_percent = 100.0;
                        duplicate.scan_text = "扫描完成".to_string();
                        duplicate.apply_result(result, tolerance_ms, compare_thumbnails);
                        let summary = duplicate.summary_text();
                        s.request_duplicate_thumbnails();
                        s.set_status(format!("查重完成：{summary}"));
                    }
                    Err(frameshelf_core::Error::Cancelled) => {
                        duplicate.scan_cancelled = true;
                        duplicate.scan_text = "已取消扫描".to_string();
                        duplicate.scan_percent = 0.0;
                        s.set_status("已取消查重扫描");
                    }
                    Err(error) => {
                        duplicate.scan_error = Some(error.to_string());
                        duplicate.scan_text = format!("扫描失败：{error}");
                        s.set_status(format!("查重失败：{error}"));
                    }
                }
            })));
        });
    }

    fn apply_duplicate_result_for_test(&mut self, result: DuplicateScanResult) {
        if let Some(duplicate) = self.duplicate.as_mut() {
            let tolerance = result.tolerance_ms;
            let compare = result.compared_thumbnails;
            duplicate.is_scanning = false;
            duplicate.scan_percent = 100.0;
            duplicate.scan_text = "扫描完成".to_string();
            duplicate.apply_result(result, tolerance, compare);
        }
        self.request_duplicate_thumbnails();
    }

    /// 扫描完成后为列表开头的可见行请求缩略图；其余行在滚入视口时再请求。
    pub fn request_duplicate_thumbnails(&mut self) {
        let Some(duplicate) = self.duplicate.as_mut() else {
            return;
        };
        if duplicate.is_scanning {
            return;
        }
        let range = duplicate.thumbnail_row_range();
        let records = duplicate.records_in_rows(range, false);
        if records.is_empty() {
            return;
        }
        let generation = self.duplicate_thumb_generation;
        self.request_duplicate_thumbs_for_records(records, generation);
    }

    /// 虚拟列表报告的可见行范围。
    pub fn on_duplicate_visible_rows(&mut self, rows: std::ops::Range<usize>) {
        let Some(duplicate) = self.duplicate.as_mut() else {
            return;
        };
        let end = rows.end.min(duplicate.rows.len());
        let start = rows.start.min(end);
        if duplicate.visible_rows == (start..end) {
            return;
        }
        duplicate.visible_rows = start..end;
        self.ensure_duplicate_thumbnails();
    }

    /// 重试可见行中尚未缓存、失败或被清除的缩略图。
    pub fn ensure_duplicate_thumbnails(&mut self) {
        let Some(duplicate) = self.duplicate.as_mut() else {
            return;
        };
        if duplicate.is_scanning {
            return;
        }
        let range = duplicate.thumbnail_row_range();
        let records = duplicate.records_in_rows(range, true);
        if records.is_empty() {
            return;
        }
        let generation = self.duplicate_thumb_generation;
        self.request_duplicate_thumbs_for_records(records, generation);
    }

    fn request_duplicate_thumbs_for_records(
        &mut self,
        records: Vec<frameshelf_core::models::MediaRecord>,
        generation: u64,
    ) {
        self.request_thumbs_into(
            records,
            crate::app_state::thumbs::ThumbSink::Duplicate { generation },
        );
    }

    pub fn apply_duplicate_result(&mut self, result: DuplicateScanResult) {
        self.apply_duplicate_result_for_test(result);
    }

    pub fn duplicate_change_tolerance(&mut self, tolerance_ms: i64) {
        let option = duplicate_rules::resolve_tolerance(tolerance_ms);
        self.settings.duplicate_tolerance_ms = option.tolerance_ms;
        self.persist_settings();
        let Some(duplicate) = self.duplicate.as_mut() else {
            return;
        };
        duplicate.tolerance_ms = option.tolerance_ms;
        if duplicate.result.is_some() {
            let compare = duplicate.compare_thumbnails;
            let tolerance = duplicate.tolerance_ms;
            duplicate.rebuild_groups(tolerance, compare);
        }
        self.set_status(format!("时长容差：{}", option.label));
    }

    /// 修改画面内容相似度容差，并基于缓存指纹重新分组（不重新扫描）。
    pub fn duplicate_change_picture_tolerance(&mut self, percent: i32) {
        let option = duplicate_rules::resolve_picture_tolerance(percent);
        self.settings.duplicate_picture_tolerance_percent = option.percent;
        self.persist_settings();
        let Some(duplicate) = self.duplicate.as_mut() else {
            return;
        };
        duplicate.picture_tolerance_percent = option.percent;
        if duplicate.result.is_some() {
            let compare = duplicate.compare_thumbnails;
            let tolerance = duplicate.tolerance_ms;
            duplicate.rebuild_groups(tolerance, compare);
        }
        self.set_status(format!("画面内容相似度容差：{}", option.label));
    }

    pub fn duplicate_toggle_include_subfolders(&mut self) {
        let Some(duplicate) = self.duplicate.as_mut() else {
            return;
        };
        if duplicate.is_scanning {
            return;
        }
        duplicate.include_subfolders = !duplicate.include_subfolders;
        self.start_duplicate_scan();
    }

    pub fn duplicate_set_include_subfolders(&mut self, value: bool) {
        let Some(duplicate) = self.duplicate.as_mut() else {
            return;
        };
        if duplicate.include_subfolders != value {
            duplicate.include_subfolders = value;
            self.start_duplicate_scan();
        }
    }

    pub fn duplicate_toggle_compare_thumbnails(&mut self) {
        let Some(duplicate) = self.duplicate.as_mut() else {
            return;
        };
        if duplicate.is_scanning {
            return;
        }
        duplicate.compare_thumbnails = !duplicate.compare_thumbnails;
        self.start_duplicate_scan();
    }

    pub fn duplicate_set_compare_thumbnails(&mut self, value: bool) {
        let Some(duplicate) = self.duplicate.as_mut() else {
            return;
        };
        if duplicate.compare_thumbnails != value {
            duplicate.compare_thumbnails = value;
            self.start_duplicate_scan();
        }
    }

    pub fn duplicate_cancel_scan(&mut self) {
        if let Some(duplicate) = self.duplicate.as_mut()
            && let Some(cancel) = duplicate.cancel.take()
        {
            cancel.cancel();
            duplicate.scan_text = "正在取消…".to_string();
        }
    }

    pub fn duplicate_toggle_group(&mut self, index: usize) {
        if let Some(duplicate) = self.duplicate.as_mut()
            && let Some(group) = duplicate.groups.get_mut(index)
        {
            group.is_expanded = !group.is_expanded;
            duplicate.refresh_rows();
        }
    }

    pub fn duplicate_row_click(&mut self, id: i64, ctrl: bool, shift: bool) {
        let Some(duplicate) = self.duplicate.as_mut() else {
            return;
        };
        let order = duplicate.flattened_ids();
        if shift
            && let Some(anchor) = duplicate.selection_anchor
            && let (Some(a), Some(b)) = (
                order.iter().position(|x| *x == anchor),
                order.iter().position(|x| *x == id),
            )
        {
            let start = a.min(b);
            let end = a.max(b);
            if !ctrl {
                duplicate.selected_ids.clear();
            }
            for value in &order[start..=end] {
                duplicate.selected_ids.insert(*value);
            }
        } else if ctrl {
            if !duplicate.selected_ids.remove(&id) {
                duplicate.selected_ids.insert(id);
            }
        } else {
            duplicate.selected_ids.clear();
            duplicate.selected_ids.insert(id);
        }
        duplicate.selection_anchor = Some(id);
        duplicate.current_item = Some(id);
        duplicate.sync_preview();
    }

    pub fn duplicate_toggle_checked(&mut self, id: i64) {
        let Some(duplicate) = self.duplicate.as_mut() else {
            return;
        };
        let Some(group) = matching_group_for(duplicate, id).cloned() else {
            return;
        };
        let Some(candidate) = group.items.iter().find(|item| item.record.id == id) else {
            return;
        };
        let current = duplicate.checked_for(&group, candidate);
        duplicate.checked.insert(id, !current);
    }

    pub fn duplicate_select_all_but_keep(&mut self) {
        let Some(duplicate) = self.duplicate.as_mut() else {
            return;
        };
        let mut updates = Vec::new();
        for group_state in &duplicate.groups {
            let alone = group_state.group.visual_kind == DuplicateGroupVisualKind::SinglePicture;
            for item in &group_state.group.items {
                updates.push((item.record.id, !alone && !item.is_suggested_keep));
            }
        }
        for (id, checked) in updates {
            duplicate.checked.insert(id, checked);
        }
    }

    pub fn duplicate_clear_checked(&mut self) {
        let Some(duplicate) = self.duplicate.as_mut() else {
            return;
        };
        let ids: Vec<i64> = duplicate
            .groups
            .iter()
            .flat_map(|group| group.group.items.iter().map(|item| item.record.id))
            .collect();
        for id in ids {
            duplicate.checked.insert(id, false);
        }
    }

    pub fn duplicate_merge_selected(&mut self) {
        let Some(duplicate) = self.duplicate.as_mut() else {
            return;
        };
        let order = duplicate.flattened_ids();
        let ids: Vec<i64> = order
            .into_iter()
            .filter(|id| duplicate.selected_ids.contains(id))
            .collect();
        if duplicate.manual.merge_selected(&ids) {
            let compare = duplicate.compare_thumbnails;
            let tolerance = duplicate.tolerance_ms;
            duplicate.rebuild_groups(tolerance, compare);
            self.set_status("已合并为手动分组");
        } else {
            self.set_status("请至少选择两个视频再合并。");
        }
    }

    pub fn duplicate_unmerge_selected(&mut self) {
        let Some(duplicate) = self.duplicate.as_mut() else {
            return;
        };
        let order = duplicate.flattened_ids();
        let ids: Vec<i64> = order
            .into_iter()
            .filter(|id| duplicate.selected_ids.contains(id))
            .collect();
        if duplicate.manual.unmerge(&ids) {
            let compare = duplicate.compare_thumbnails;
            let tolerance = duplicate.tolerance_ms;
            duplicate.rebuild_groups(tolerance, compare);
            self.set_status("已取消合并");
        }
    }

    pub fn duplicate_set_keep(&mut self, id: i64) {
        let Some(duplicate) = self.duplicate.as_mut() else {
            return;
        };
        if !duplicate.manual.set_keep(id) {
            return;
        }
        if let Some(group) = duplicate.manual.group_for(id).cloned() {
            for member in group.media_ids {
                duplicate.checked.remove(&member);
            }
        }
        let compare = duplicate.compare_thumbnails;
        let tolerance = duplicate.tolerance_ms;
        duplicate.rebuild_groups(tolerance, compare);
        self.set_status("已设为保留项");
    }

    pub fn duplicate_remove_checked(&mut self, tx: &mut Tx) {
        if self.is_busy() {
            self.set_status("有文件操作正在进行，请等待完成后再移出。");
            return;
        }
        let Some(duplicate) = self.duplicate.as_mut() else {
            return;
        };
        let ids = duplicate.checked_ids();
        if ids.is_empty() {
            self.set_status("请先勾选要移出的副本。");
            return;
        }
        duplicate.pending_remove_ids = ids;
        tx.close_window();
    }

    pub fn duplicate_reveal_current(&mut self, tx: &mut Tx) {
        let Some(duplicate) = self.duplicate.as_mut() else {
            return;
        };
        let Some(id) = duplicate.current_item else {
            self.set_status("请先选择一个视频。");
            return;
        };
        duplicate.pending_reveal_id = Some(id);
        tx.close_window();
    }

    pub fn duplicate_preview_play_pause(&mut self) {
        let Some(services) = self.services() else {
            return;
        };
        let playback_rate =
            frameshelf_core::rules::playback_rates::normalize(self.settings.playback_rate);
        let backend = self.app_services.playback_backend.clone();
        let Some(dup) = self.duplicate.as_mut() else {
            return;
        };
        let Some(id) = dup.current_item else {
            return;
        };
        let Some(candidate) = dup.candidate(id).cloned() else {
            return;
        };
        if candidate.record.kind != MediaKind::Video {
            return;
        }
        let Some(path) = frameshelf_core::services::path_guard::resolve_record_path(
            &services.library,
            &candidate.record,
        ) else {
            return;
        };
        // 不在 UI 线程上检查文件是否存在（网络盘会卡住数秒）；文件若已消失，
        // mpv 会在加载时报告错误并显示在预览区。
        if !dup.preview.show_video {
            if dup.preview.playback_lease.is_none() {
                dup.preview.playback_lease = services
                    .playback
                    .begin_playback(path.to_string_lossy().as_ref())
                    .ok();
            }
            dup.preview.playback_rate = playback_rate;
            dup.preview.show_video = true;
            dup.preview.is_playing = true;
            dup.preview.position_ms = 0;
            dup.preview.file_loaded = false;
            dup.preview.playback_started = false;
            dup.preview.applied_playback_rate = Some(playback_rate);
            dup.preview.message = None;
            dup.preview.seek_live.snap(0.0);
            dup.preview.sync_time_text();
            if backend.is_some() {
                if dup.preview.native_view.is_none() {
                    dup.preview.native_view = Some(rune::NativeView::new());
                }
                match ensure_preview_player(&mut dup.preview, &backend) {
                    Ok(_) => {
                        if let Err(error) = start_preview_file(&mut dup.preview, &path) {
                            dup.preview.message = Some(format!("无法播放：{error}"));
                            dup.preview.show_video = false;
                            dup.preview.is_playing = false;
                            dup.preview.playback_lease = None;
                        }
                    }
                    Err(error) if error.starts_with("pending") => {}
                    Err(error) => {
                        dup.preview.message = Some(format!("无法播放：{error}"));
                        dup.preview.show_video = false;
                        dup.preview.is_playing = false;
                        dup.preview.playback_lease = None;
                    }
                }
            }
            if let Some(pending) = dup.preview.pending_seek_ms.take() {
                let seconds = pending.max(0) as f64 / 1000.0;
                if let Some(player) = &dup.preview.player
                    && dup.preview.file_loaded
                {
                    let _ = player.seek_exact(seconds);
                } else {
                    dup.preview.pending_seek_ms = Some(pending);
                }
            }
        } else {
            let playing = !dup.preview.is_playing;
            dup.preview.is_playing = playing;
            if let Some(player) = &dup.preview.player {
                let _ = player.set_paused(!playing);
            }
        }
    }

    pub fn duplicate_preview_stop(&mut self) {
        if let Some(dup) = self.duplicate.as_mut() {
            dup.preview.stop_playback();
            dup.preview.message = None;
        }
    }

    pub fn duplicate_preview_seek_relative(&mut self, delta_ms: i64) {
        let Some(dup) = self.duplicate.as_mut() else {
            return;
        };
        if !dup.preview.show_video {
            return;
        }
        let target = dup.preview.position_ms + delta_ms;
        self.duplicate_preview_seek_to(target);
    }

    pub fn duplicate_preview_seek_to(&mut self, target_ms: i64) {
        let Some(dup) = self.duplicate.as_mut() else {
            return;
        };
        let duration = dup.preview.duration_ms.max(0);
        let position = target_ms.clamp(0, duration.max(0));
        dup.preview.position_ms = position;
        let fraction = if duration > 0 {
            position as f32 / duration as f32
        } else {
            0.0
        };
        dup.preview.seek_live.snap(fraction.clamp(0.0, 1.0));
        dup.preview.sync_time_text();
        if let Some(player) = &dup.preview.player {
            if dup.preview.file_loaded {
                let _ = player.seek_exact(position.max(0) as f64 / 1000.0);
                dup.preview.pending_seek_ms = None;
            } else {
                dup.preview.pending_seek_ms = Some(position);
            }
        }
    }

    pub fn duplicate_preview_drag_seek_to_fraction(&mut self, fraction: f32) {
        let Some(dup) = self.duplicate.as_mut() else {
            return;
        };
        if !dup.preview.show_video || dup.preview.duration_ms <= 0 {
            return;
        }
        dup.preview.is_seeking = true;
        let fraction = fraction.clamp(0.0, 1.0);
        let position = (f64::from(fraction) * dup.preview.duration_ms as f64).round() as i64;
        dup.preview.position_ms = position;
        dup.preview.seek_live.set(fraction);
        dup.preview.sync_time_text();
    }

    pub fn duplicate_preview_end_drag_seek(&mut self, cancelled: bool, original_ms: i64) {
        let Some(dup) = self.duplicate.as_mut() else {
            return;
        };
        if !dup.preview.is_seeking {
            return;
        }
        dup.preview.is_seeking = false;
        let duration = dup.preview.duration_ms.max(0);
        if cancelled {
            let position = if duration > 0 {
                original_ms.clamp(0, duration)
            } else {
                original_ms.max(0)
            };
            dup.preview.position_ms = position;
            dup.preview.seek_live.snap(if duration > 0 {
                position as f32 / duration as f32
            } else {
                0.0
            });
            dup.preview.sync_time_text();
        } else {
            let position = dup.preview.position_ms;
            self.duplicate_preview_seek_to(position);
        }
    }

    pub fn duplicate_preview_drag_set_volume(&mut self, fraction: f32) {
        let volume = (fraction.clamp(0.0, 1.0) * 100.0).round() as i32;
        self.duplicate_preview_apply_volume(volume);
    }

    pub fn duplicate_preview_commit_volume(&mut self) {
        let Some(dup) = self.duplicate.as_ref() else {
            return;
        };
        let volume = dup.preview.volume;
        let muted = dup.preview.is_muted;
        let changed =
            self.settings.playback_volume != volume || self.settings.playback_muted != muted;
        if changed {
            self.settings.playback_volume = volume;
            self.settings.playback_muted = muted;
            self.persist_settings();
        }
    }

    pub fn duplicate_preview_restore_volume(&mut self, volume: i32, muted: bool) {
        let Some(dup) = self.duplicate.as_mut() else {
            return;
        };
        let volume = volume.clamp(0, 100);
        dup.preview.volume = volume;
        dup.preview.volume_live.snap(volume as f32 / 100.0);
        dup.preview.is_muted = muted;
        if let Some(player) = &dup.preview.player {
            let _ = player.set_volume(volume);
            let _ = player.set_mute(muted);
        }
    }

    pub fn duplicate_preview_set_speed(&mut self, rate: f64) {
        let normalized = frameshelf_core::rules::playback_rates::normalize(rate);
        self.settings.playback_rate = normalized;
        self.persist_settings();
        let Some(dup) = self.duplicate.as_mut() else {
            return;
        };
        dup.preview.playback_rate = normalized;
        dup.preview.applied_playback_rate = Some(normalized);
        if let Some(player) = &dup.preview.player {
            let _ = player.set_speed(normalized);
        }
    }

    fn duplicate_preview_apply_volume(&mut self, volume: i32) {
        let Some(dup) = self.duplicate.as_mut() else {
            return;
        };
        let volume = volume.clamp(0, 100);
        let previous = dup.preview.volume;
        dup.preview.volume = volume;
        dup.preview.volume_live.set(volume as f32 / 100.0);
        if volume > previous && dup.preview.is_muted {
            dup.preview.is_muted = false;
        }
        if let Some(player) = &dup.preview.player {
            let _ = player.set_volume(volume);
            if volume > previous {
                let _ = player.set_mute(dup.preview.is_muted);
            }
        }
    }

    pub fn duplicate_preview_set_volume(&mut self, volume: i32) {
        self.duplicate_preview_apply_volume(volume);
        self.duplicate_preview_commit_volume();
    }

    pub fn duplicate_preview_adjust_volume(&mut self, delta: i32) {
        let current = self
            .duplicate
            .as_ref()
            .map(|dup| dup.preview.volume)
            .unwrap_or_else(|| self.settings.playback_volume.clamp(0, 100));
        self.duplicate_preview_set_volume(current + delta);
    }

    pub fn duplicate_preview_toggle_mute(&mut self) {
        let Some(dup) = self.duplicate.as_mut() else {
            return;
        };
        dup.preview.is_muted = !dup.preview.is_muted;
        if let Some(player) = &dup.preview.player {
            let _ = player.set_mute(dup.preview.is_muted);
        }
        self.duplicate_preview_commit_volume();
    }

    /// Poll hook for the duplicate window's shared state: apply background scan/preview updates
    /// and advance its preview player. Keeps running even when the primary window is covered.
    pub fn poll_duplicate_window_ui(&mut self, now: f64, tx: &mut Tx) -> bool {
        let mut changed = self.poll_messages();
        self.ensure_duplicate_thumbnails();
        let mut wake: Option<f64> = None;
        if self.poll_duplicate_preview(now, &mut wake) {
            changed = true;
        }
        if let Some(due) = wake {
            let remaining = (due - now).max(0.001);
            tx.wake_after(std::time::Duration::from_secs_f64(remaining));
        }
        changed
    }

    pub(super) fn poll_duplicate_preview(&mut self, now: f64, wake: &mut Option<f64>) -> bool {
        let Some(root) = self.library_root_path() else {
            return false;
        };
        let backend = self.app_services.playback_backend.clone();
        let Some(dup) = self.duplicate.as_mut() else {
            return false;
        };
        let path = dup.current_item.and_then(|id| {
            dup.candidate(id)
                .and_then(|candidate| candidate.record.resolve_path(&root))
        });
        poll_preview_player(&mut dup.preview, &backend, now, path.as_deref(), wake)
    }

    pub fn duplicate_open_external(&mut self, id: i64, tx: &mut Tx) {
        let Some(services) = self.services() else {
            return;
        };
        let Some(record) = self
            .duplicate
            .as_ref()
            .and_then(|duplicate| duplicate.candidate(id))
            .map(|candidate| candidate.record.clone())
        else {
            return;
        };
        let Some(path) =
            frameshelf_core::services::path_guard::resolve_record_path(&services.library, &record)
        else {
            return;
        };
        self.open_path_with_shell(path, tx);
    }

    pub fn handle_duplicate_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if tx.text_focused() {
            return false;
        }
        match &ev.key {
            Key::Escape => {
                tx.close_window();
                true
            }
            Key::Left | Key::Right => {
                let Some(duplicate) = self.duplicate.as_mut() else {
                    return false;
                };
                if duplicate.current_item.is_none() {
                    let first = duplicate.flattened_ids().first().copied();
                    if let Some(id) = first {
                        duplicate.selected_ids.clear();
                        duplicate.selected_ids.insert(id);
                        duplicate.selection_anchor = Some(id);
                        duplicate.current_item = Some(id);
                        duplicate.sync_preview();
                    }
                    return true;
                }
                match ev.key {
                    Key::Up | Key::Down => {
                        let order = duplicate.flattened_ids();
                        let Some(current) = duplicate.current_item else {
                            return true;
                        };
                        let Some(index) = order.iter().position(|id| *id == current) else {
                            return true;
                        };
                        let target = if matches!(ev.key, Key::Up) {
                            index.saturating_sub(1)
                        } else {
                            (index + 1).min(order.len().saturating_sub(1))
                        };
                        if let Some(id) = order.get(target).copied() {
                            duplicate.selected_ids.clear();
                            duplicate.selected_ids.insert(id);
                            duplicate.selection_anchor = Some(id);
                            duplicate.current_item = Some(id);
                            duplicate.sync_preview();
                        }
                    }
                    Key::Left => self.duplicate_preview_seek_relative(-5000),
                    Key::Right => self.duplicate_preview_seek_relative(5000),
                    _ => {}
                }
                true
            }
            Key::Text(t) if t == " " => {
                if self
                    .duplicate
                    .as_ref()
                    .is_some_and(|dup| dup.current_item.is_some())
                {
                    self.duplicate_preview_play_pause();
                }
                true
            }
            _ => false,
        }
    }
}

impl DuplicateWindowState {
    pub fn apply_result(
        &mut self,
        result: DuplicateScanResult,
        tolerance_ms: i64,
        compare_thumbnails: bool,
    ) {
        if result.picture_tolerance_percent > 0 {
            self.picture_tolerance_percent =
                duplicate_rules::resolve_picture_tolerance(result.picture_tolerance_percent)
                    .percent;
        }
        self.result = Some(result);
        self.rebuild_groups(tolerance_ms, compare_thumbnails);
    }
}

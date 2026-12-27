//! Browse query, filtering, sorting, selection, zoom, rename and drag/drop.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use frameshelf_core::models::{
    MediaLocationKind, MediaQuery, MediaRecord, MediaSortField, Tag, TagMatchMode,
};
use frameshelf_core::rules::{browse_drop, media_formats, metadata_index, playback_rates};
use frameshelf_core::services::metadata_indexer::{MetadataIndexProgress, MetadataIndexer};
use rune::{Key, KeyEvent, PointerPress, PopupItem, PopupMenu, TextEdit, Tx, WheelEvent};

use super::{
    AppState, BrowseItem, FolderKey, RatingFilter, SEARCH_DEBOUNCE, ScrollTarget, UiMessage,
};
use crate::services::LibraryServices;

/// Free helper kept for call sites that only need a map clone.
pub fn build_all_tags_map(map: &HashMap<i64, Vec<Tag>>) -> HashMap<i64, Vec<Tag>> {
    map.clone()
}

impl AppState {
    pub fn build_query(&self) -> MediaQuery {
        let selected = &self.folder_tree.selected;
        let (location_kind, folder, include_subfolders) = if selected.is_all() {
            (None, None, false)
        } else if selected.is_referenced_root() {
            (Some(MediaLocationKind::Referenced), None, true)
        } else {
            (selected.location_kind, selected.folder.clone(), false)
        };
        let (unrated_only, min_rating) = match self.browse.rating_filter {
            RatingFilter::All => (false, None),
            RatingFilter::Unrated => (true, None),
            RatingFilter::AtLeast(n) => (false, Some(n)),
        };
        let search = self.browse.search_edit.text.trim().to_string();
        let tag_ids: Vec<i64> = self.browse.checked_tag_ids.keys().copied().collect();
        MediaQuery {
            location_kind,
            folder,
            include_subfolders,
            unrated_only,
            min_rating,
            tag_ids,
            tag_match: self.browse.tag_match,
            search_text: if search.is_empty() {
                None
            } else {
                Some(search)
            },
            sort_field: self.browse.sort_field,
            sort_direction: if self.browse.sort_field == MediaSortField::Random
                || !self.browse.sort_descending
            {
                frameshelf_core::models::SortDirection::Ascending
            } else {
                frameshelf_core::models::SortDirection::Descending
            },
            random_seed: self.browse.random_seed,
            limit: None,
            offset: 0,
        }
    }

    // ── Background duration indexing ────────────────────────────────────────

    /// Prepare the background duration indexer for a newly opened library.
    pub fn start_metadata_indexing(&mut self, services: &LibraryServices) {
        self.stop_metadata_indexing();
        let Some(reader) = services.metadata_reader.clone() else {
            return;
        };
        let generation = self.metadata_indexer_generation;
        let progress_tx = self.make_poster();
        let finished_tx = self.make_poster();
        let indexer = MetadataIndexer::new(
            services.library.clone(),
            services.backend.clone(),
            reader,
            Some(services.playback.clone()),
        )
        .with_progress_callback(Arc::new(move |progress| {
            let tx = progress_tx.clone();
            let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                if s.metadata_indexer_generation == generation {
                    s.on_metadata_index_progress(progress);
                }
            })));
        }))
        .with_finished_callback(Arc::new(move |progress| {
            let tx = finished_tx.clone();
            let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                if s.metadata_indexer_generation == generation {
                    s.on_metadata_index_finished(progress);
                }
            })));
        }));
        self.metadata_indexer = Some(indexer);
    }

    /// Stop the indexer and discard any in-flight progress notifications.
    pub fn stop_metadata_indexing(&mut self) {
        self.metadata_indexer_generation = self.metadata_indexer_generation.wrapping_add(1);
        if let Some(indexer) = self.metadata_indexer.take() {
            // 丢弃索引器会等待它的后台线程结束，而读取器不响应取消；放到后台任务里，
            // 不让 UI 线程等待一次不可中断的元数据读取。
            self.spawn_task("frameshelf-indexer-dispose", move || drop(indexer));
        }
        self.progress.metadata_index.clear();
    }

    /// Point the background duration walk at the selected folder, but only
    /// while the browse list is sorted by duration and the node is a real
    /// folder (aggregate views such as "全部媒体" have no folder to read).
    pub fn apply_metadata_indexing_scope(&mut self) {
        let selected = self.folder_tree.selected.clone();
        let scope = metadata_index::resolve_scope(
            self.browse.sort_field,
            selected.location_kind,
            selected.folder.as_deref(),
        )
        .map(|(kind, folder)| (kind, folder.to_string()));

        let Some((kind, folder)) = scope else {
            self.stop_metadata_walk();
            if self.browse.sort_field == MediaSortField::Duration {
                self.set_status(
                    "「全部媒体」这类汇总视图不读取时长：请在左侧选中一个文件夹，读完后按时长排序。",
                );
            }
            return;
        };

        if self.metadata_indexer.is_none() {
            return;
        }

        let same_scope = self.progress.metadata_index.scope.as_ref().is_some_and(
            |(current_kind, current_folder)| {
                *current_kind == kind && current_folder.eq_ignore_ascii_case(&folder)
            },
        );
        if !same_scope {
            self.progress.metadata_index.clear();
            self.progress.metadata_index.scope = Some((kind, folder.clone()));
        }

        let query = MediaQuery {
            location_kind: Some(kind),
            folder: Some(folder),
            include_subfolders: false,
            ..MediaQuery::default()
        };
        if let Some(indexer) = &self.metadata_indexer {
            indexer.request(query);
        }
    }

    /// Stop walking the current folder without discarding the indexer.
    pub fn stop_metadata_walk(&mut self) {
        if let Some(indexer) = &self.metadata_indexer {
            indexer.stop();
        }
        self.progress.metadata_index.clear();
    }

    fn on_metadata_index_progress(&mut self, progress: MetadataIndexProgress) {
        if self.progress.metadata_index.scope.is_none()
            || self.browse.sort_field != MediaSortField::Duration
        {
            return;
        }
        let text = format!("正在读取视频时长 {}/{}", progress.completed, progress.total);
        let ui = &mut self.progress.metadata_index;
        ui.text = text;
        ui.completed = progress.completed.min(i32::MAX as usize) as i32;
        ui.total = progress.total.min(i32::MAX as usize) as i32;
    }

    fn on_metadata_index_finished(&mut self, progress: MetadataIndexProgress) {
        let measured = self.progress.metadata_index.scope.clone();
        self.progress.metadata_index.clear();

        let Some((kind, folder)) = measured else {
            return;
        };
        if progress.indexed == 0 || self.browse.sort_field != MediaSortField::Duration {
            return;
        }
        if self.folder_tree.selected.location_kind != Some(kind)
            || !self
                .folder_tree
                .selected
                .folder
                .as_deref()
                .is_some_and(|current| current.eq_ignore_ascii_case(&folder))
        {
            return;
        }

        // 该文件夹中的每个视频都会被测量，因此只在全部完成后重新排序一次，
        // 避免时长陆续到达时列表反复跳动。
        self.reload_browse_async(true);
        self.set_status(format!(
            "已读取 {} 个视频的时长，并按完整时长重新排序。",
            progress.indexed
        ));
    }

    pub fn browse_has_query_filters(&self) -> bool {
        !self.browse.search_edit.text.trim().is_empty()
            || self.browse.rating_filter != RatingFilter::All
            || !self.browse.checked_tag_ids.is_empty()
    }

    pub fn has_filters(&self) -> bool {
        !self.folder_tree.selected.is_all() || self.browse_has_query_filters()
    }

    pub fn is_random_sort(&self) -> bool {
        self.browse.sort_field == MediaSortField::Random
    }

    pub fn is_empty_result(&self) -> bool {
        !self.browse.is_loading && self.browse.items.is_empty()
    }

    pub fn is_empty_library(&self) -> bool {
        self.library.total_media_count == 0 && !self.browse.is_loading
    }

    pub fn empty_message(&self) -> &'static str {
        if self.is_empty_library() && !self.has_filters() {
            "资源库中还没有媒体，把文件拖到这里，或点击“导入…”添加。"
        } else if self.has_filters() {
            "没有符合筛选条件的媒体"
        } else {
            match self.folder_tree.selected.location_kind {
                Some(MediaLocationKind::Referenced) => "这个文件夹还没有媒体。",
                Some(MediaLocationKind::Library) => {
                    "这个文件夹还没有媒体，可以把文件拖到这里，或点击“导入…”"
                }
                None => "资源库中还没有媒体，把文件拖到这里，或点击“导入…”添加。",
            }
        }
    }

    pub fn result_count_text(&self) -> String {
        format!("{} 项媒体", self.browse.items.len())
    }

    /// Start a background query (latest wins by generation).
    pub fn reload_browse_async(&mut self, preserve_selection: bool) {
        let Some(services) = self.services() else {
            return;
        };
        self.browse.generation = self.browse.generation.wrapping_add(1);
        let generation = self.browse.generation;
        let query = self.build_query();
        let preserve_selected: Vec<i64> = if preserve_selection {
            self.browse.selection.selected.iter().copied().collect()
        } else {
            Vec::new()
        };
        let preserve_primary = if preserve_selection {
            self.browse.selection.primary
        } else {
            None
        };
        let selection_revision = self.browse.selection_revision;
        let backend = services.backend.clone();
        let library = services.library.clone();
        self.browse.is_loading = true;
        let tx = self.make_poster();
        self.spawn_task("frameshelf-query", move || {
            let result = (|| -> Result<_, String> {
                let records = backend.query_media(&query).map_err(|e| e.to_string())?;
                let record_ids: Vec<i64> = records.iter().map(|record| record.id).collect();
                let metadata = backend
                    .get_metadata_map(&record_ids)
                    .map_err(|e| e.to_string())?;
                let tags = backend.get_all_media_tags().map_err(|e| e.to_string())?;
                let catalog_tags = backend.get_tags().map_err(|e| e.to_string())?;
                let catalog_groups = backend.get_tag_groups().map_err(|e| e.to_string())?;
                let missing: HashSet<i64> = records
                    .iter()
                    .filter(|record| {
                        !frameshelf_core::services::path_guard::resolve_record_path(
                            &library, record,
                        )
                        .is_some_and(|path| path.is_file())
                    })
                    .map(|record| record.id)
                    .collect();
                Ok((
                    records,
                    tags,
                    catalog_tags,
                    catalog_groups,
                    missing,
                    metadata,
                ))
            })();
            let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                if s.browse.generation != generation {
                    return;
                }
                s.browse.is_loading = false;
                match result {
                    Ok((records, tags_map, catalog_tags, catalog_groups, missing, metadata)) => {
                        s.apply_catalog(catalog_tags, catalog_groups);
                        let items: Vec<BrowseItem> = records
                            .into_iter()
                            .map(|record| BrowseItem {
                                tags: tags_map.get(&record.id).cloned().unwrap_or_default(),
                                is_missing: missing.contains(&record.id),
                                metadata: metadata.get(&record.id).cloned(),
                                record,
                            })
                            .collect();
                        s.browse.items = items;
                        s.browse.error_text = None;
                        if preserve_selection {
                            s.restore_selection_after_reload(
                                selection_revision,
                                preserve_selected,
                                preserve_primary,
                            );
                        } else {
                            s.browse.selection.clear();
                        }
                        if let Some(id) = s.browse.pending_select_after_reload.take() {
                            s.select_by_id_internal(id);
                        }
                        s.on_selection_refreshed();
                    }
                    Err(error) => {
                        s.browse.error_text = Some(error.clone());
                        s.set_status(format!("读取媒体失败：{error}"));
                    }
                }
            })));
        });
    }

    /// 查询返回后恢复选择：查询期间用户没有改动选择时恢复请求时的选择集；
    /// 用户已经点过别处时保留用户的新选择，只剔除结果里已不存在的项。
    fn restore_selection_after_reload(
        &mut self,
        selection_revision: u64,
        preserve_selected: Vec<i64>,
        preserve_primary: Option<i64>,
    ) {
        if self.browse.selection_revision == selection_revision {
            self.browse.selection.selected = preserve_selected.into_iter().collect();
            self.browse.selection.primary = preserve_primary;
        }
        self.prune_selection();
    }

    pub fn reload_browse_sync(&mut self, preserve_selection: bool) {
        let Some(services) = self.services() else {
            return;
        };
        let query = self.build_query();
        let preserve_selected: Vec<i64> = if preserve_selection {
            self.browse.selection.selected.iter().copied().collect()
        } else {
            Vec::new()
        };
        let preserve_primary = if preserve_selection {
            self.browse.selection.primary
        } else {
            None
        };
        let selection_revision = self.browse.selection_revision;
        match (|| -> Result<_, String> {
            let records = services
                .backend
                .query_media(&query)
                .map_err(|e| e.to_string())?;
            let record_ids: Vec<i64> = records.iter().map(|record| record.id).collect();
            let metadata = services
                .backend
                .get_metadata_map(&record_ids)
                .map_err(|e| e.to_string())?;
            let tags = services
                .backend
                .get_all_media_tags()
                .map_err(|e| e.to_string())?;
            let catalog_tags = services.backend.get_tags().map_err(|e| e.to_string())?;
            let catalog_groups = services
                .backend
                .get_tag_groups()
                .map_err(|e| e.to_string())?;
            let missing: HashSet<i64> = records
                .iter()
                .filter(|record| {
                    !frameshelf_core::services::path_guard::resolve_record_path(
                        &services.library,
                        record,
                    )
                    .is_some_and(|path| path.is_file())
                })
                .map(|record| record.id)
                .collect();
            Ok((
                records,
                tags,
                catalog_tags,
                catalog_groups,
                missing,
                metadata,
            ))
        })() {
            Ok((records, tags_map, catalog_tags, catalog_groups, missing, metadata)) => {
                self.apply_catalog(catalog_tags, catalog_groups);
                self.browse.items = records
                    .into_iter()
                    .map(|record| BrowseItem {
                        tags: tags_map.get(&record.id).cloned().unwrap_or_default(),
                        is_missing: missing.contains(&record.id),
                        metadata: metadata.get(&record.id).cloned(),
                        record,
                    })
                    .collect();
                self.browse.error_text = None;
                self.browse.is_loading = false;
                self.browse.generation = self.browse.generation.wrapping_add(1);
                if preserve_selection {
                    self.restore_selection_after_reload(
                        selection_revision,
                        preserve_selected,
                        preserve_primary,
                    );
                } else {
                    self.browse.selection.clear();
                }
                if let Some(id) = self.browse.pending_select_after_reload.take() {
                    self.select_by_id_internal(id);
                }
                self.on_selection_refreshed();
            }
            Err(error) => {
                self.browse.error_text = Some(error.clone());
                self.browse.is_loading = false;
                self.set_status(format!("读取媒体失败：{error}"));
            }
        }
    }

    pub fn prune_selection(&mut self) {
        let existing: HashSet<i64> = self.browse.items.iter().map(|i| i.record.id).collect();
        self.browse
            .selection
            .selected
            .retain(|id| existing.contains(id));
        if let Some(primary) = self.browse.selection.primary
            && !self.browse.selection.selected.contains(&primary)
        {
            self.browse.selection.primary = None;
        }
        if self.browse.selection.primary.is_none() {
            self.browse.selection.primary = self
                .browse
                .items
                .iter()
                .find(|item| self.browse.selection.selected.contains(&item.record.id))
                .map(|item| item.record.id);
        }
        self.browse.selection.anchor = self.browse.selection.primary;
    }

    /// Called after a reload finished: refresh detail/preview/metadata.
    pub fn on_selection_refreshed(&mut self) {
        self.sync_preview_to_selection(true);
        self.schedule_primary_metadata();
    }

    // ── Search / filters / sort ──────────────────────────────────────────────

    pub fn on_search_changed(&mut self, clock: f64, tx: &mut Tx) {
        self.browse.search_due = Some(clock + SEARCH_DEBOUNCE);
        tx.wake_after(std::time::Duration::from_secs_f64(SEARCH_DEBOUNCE));
    }

    pub fn submit_search(&mut self) {
        self.browse.search_due = None;
        self.submit_search_now();
    }

    pub fn submit_search_now(&mut self) {
        let query = self.browse.search_edit.text.trim().to_string();
        self.browse.search_query = query.clone();
        self.thumbs.cancel_all();
        self.set_status(if query.is_empty() {
            "搜索：（空）".to_string()
        } else {
            format!("搜索：{query}")
        });
        self.reload_browse_async(true);
    }

    pub fn set_sort_field(&mut self, field: MediaSortField) {
        if self.browse.sort_field == field {
            return;
        }
        self.browse.sort_field = field;
        if field == MediaSortField::Random {
            self.browse.sort_descending = false;
            self.new_random_seed();
        }
        self.reload_browse_async(true);
        self.apply_metadata_indexing_scope();
    }

    pub fn set_sort(&mut self, field: MediaSortField, descending: bool) {
        if field == MediaSortField::Random {
            self.browse.sort_field = MediaSortField::Random;
            self.browse.sort_descending = false;
            self.new_random_seed();
            self.reload_browse_async(true);
            self.apply_metadata_indexing_scope();
            return;
        }
        if self.browse.sort_field == field && self.browse.sort_descending == descending {
            return;
        }
        self.browse.sort_field = field;
        self.browse.sort_descending = descending;
        self.reload_browse_async(true);
        self.apply_metadata_indexing_scope();
    }

    pub fn set_sort_descending(&mut self, descending: bool) {
        if self.browse.sort_field == MediaSortField::Random {
            self.browse.sort_descending = false;
            return;
        }
        if self.browse.sort_descending == descending {
            return;
        }
        self.browse.sort_descending = descending;
        self.reload_browse_async(true);
    }

    pub fn new_random_seed(&mut self) -> i32 {
        let mut next = self
            .browse
            .random_seed
            .wrapping_mul(1_103_515_245)
            .wrapping_add(12_345);
        if next == self.browse.random_seed {
            next = next.wrapping_add(1);
        }
        self.browse.random_seed = next;
        next
    }

    pub fn shuffle_random(&mut self) {
        if self.browse.sort_field != MediaSortField::Random {
            self.browse.sort_field = MediaSortField::Random;
            self.browse.sort_descending = false;
        }
        self.new_random_seed();
        self.set_status("已重新随机排序");
        self.reload_browse_async(true);
        self.apply_metadata_indexing_scope();
    }

    pub fn set_rating_filter(&mut self, filter: RatingFilter) {
        if self.browse.rating_filter == filter {
            return;
        }
        self.browse.rating_filter = filter;
        self.reload_browse_async(true);
    }

    pub fn toggle_sort_popup(&mut self) {
        self.browse.tag_filter_open = false;
        self.browse.sort_popup_open = !self.browse.sort_popup_open;
    }

    pub fn close_sort_popup(&mut self) {
        self.browse.sort_popup_open = false;
    }

    pub fn toggle_tag_filter_popup(&mut self) {
        self.browse.sort_popup_open = false;
        self.browse.tag_filter_open = !self.browse.tag_filter_open;
    }

    pub fn close_tag_filter_popup(&mut self) {
        self.browse.tag_filter_open = false;
    }

    pub fn toggle_filter_tag(&mut self, tag_id: i64) {
        if self.browse.checked_tag_ids.remove(&tag_id).is_none() {
            self.browse.checked_tag_ids.insert(tag_id, ());
        }
        self.reload_browse_async(true);
    }

    pub fn set_tag_match(&mut self, mode: TagMatchMode) {
        if self.browse.tag_match == mode {
            return;
        }
        self.browse.tag_match = mode;
        self.reload_browse_async(true);
    }

    pub fn clear_filters(&mut self) {
        self.browse.sort_popup_open = false;
        self.browse.tag_filter_open = false;
        self.browse.search_edit = TextEdit::default();
        self.browse.search_query.clear();
        self.browse.search_due = None;
        self.browse.rating_filter = RatingFilter::All;
        self.browse.checked_tag_ids.clear();
        self.folder_tree.selected = FolderKey::all_media();
        self.reload_browse_async(true);
        self.apply_metadata_indexing_scope();
    }

    // ── Zoom ────────────────────────────────────────────────────────────────

    /// Width available to the virtual grid this frame (falls back to the pane
    /// estimate before the first layout pass reports the actual width).
    pub fn grid_available_width(&self) -> f32 {
        let actual = self.layout_probe.grid_width.get();
        if actual > 0.0 {
            actual
        } else {
            self.layout_probe.center_width.get()
        }
    }

    pub fn grid_metrics(&self) -> crate::layout::CardMetrics {
        crate::layout::card_metrics(
            self.grid_available_width(),
            self.browse.items_per_row.max(1),
        )
    }

    /// Column count of the browse grid: locked to the Ctrl+wheel zoom level.
    pub fn grid_columns(&self) -> usize {
        crate::layout::clamp_items_per_row(self.browse.items_per_row.max(1))
    }

    fn zoom_scroll_anchor(&self, old_cols: usize, new_cols: usize) -> f64 {
        let width = self.grid_available_width();
        let old_cols = crate::layout::clamp_items_per_row(old_cols);
        let new_cols = crate::layout::clamp_items_per_row(new_cols);
        let old_metrics = crate::layout::card_metrics(width, old_cols);
        let new_metrics = crate::layout::card_metrics(width, new_cols);
        let (_, target_y) = crate::layout::zoom_anchor(
            self.scroll_probe.y.get(),
            old_cols,
            new_cols,
            old_metrics.row_pitch,
            new_metrics.row_pitch,
            self.browse.items.len(),
        );
        target_y
    }

    pub fn set_items_per_row(&mut self, new_cols: usize) {
        let new_cols = crate::layout::clamp_items_per_row(new_cols);
        if new_cols == self.browse.items_per_row {
            return;
        }
        let old_cols = self.browse.items_per_row;
        let target_y = self.zoom_scroll_anchor(old_cols, new_cols);
        self.browse.items_per_row = new_cols;
        self.scroll_probe.y.set(target_y);
        self.settings.items_per_row = new_cols as i32;
        self.persist_settings();
    }

    /// Ordinary (non-Ctrl) wheel scrolling in the browse grid: one row per
    /// wheel notch; precise trackpad deltas accumulate until a whole row.
    pub fn browse_wheel_scroll(&mut self, ev: &WheelEvent, tx: &mut Tx) {
        let pitch = self.grid_metrics().row_pitch.max(1.0);
        let current = self.scroll_probe.y.get() as f32;
        let max_y = self.scroll_probe.max_y.get().max(0.0) as f32;
        let offset_delta = if let Some(ticks) = ev.ticks {
            self.browse.wheel_accum = 0.0;
            if ticks.abs() > f32::EPSILON {
                -ticks * pitch
            } else if ev.dy.abs() > f32::EPSILON {
                -ev.dy.signum() * pitch
            } else {
                0.0
            }
        } else if ev.notch {
            self.browse.wheel_accum = 0.0;
            if ev.dy.abs() > f32::EPSILON {
                -ev.dy.signum() * pitch
            } else {
                0.0
            }
        } else {
            self.browse.wheel_accum += -ev.dy;
            let rows = (self.browse.wheel_accum / pitch).trunc();
            self.browse.wheel_accum -= rows * pitch;
            rows * pitch
        };
        let target = (current + offset_delta).clamp(0.0, max_y);
        self.scroll_probe.y.set(f64::from(target));
        tx.scroll_to_instant("browse-grid-scroll", 0.0, target);
        tx.instant();
    }

    pub fn set_items_per_row_anchored(&mut self, new_cols: usize, tx: &mut Tx) {
        let new_cols = crate::layout::clamp_items_per_row(new_cols);
        if new_cols == self.browse.items_per_row {
            return;
        }
        let old_cols = self.browse.items_per_row;
        let target_y = self.zoom_scroll_anchor(old_cols, new_cols);
        self.browse.items_per_row = new_cols;
        self.scroll_probe.y.set(target_y);
        self.settings.items_per_row = new_cols as i32;
        self.persist_settings();
        tx.scroll_to_instant("browse-grid-scroll", 0.0, target_y as f32);
        tx.instant();
    }

    // ── Selection ───────────────────────────────────────────────────────────

    pub fn item_index(&self, id: i64) -> Option<usize> {
        self.browse
            .items
            .iter()
            .position(|item| item.record.id == id)
    }

    pub fn select_single(&mut self, id: i64) {
        self.browse.selection.clear();
        self.browse.selection.selected.insert(id);
        self.browse.selection.primary = Some(id);
        self.browse.selection.anchor = Some(id);
        self.on_selection_changed();
    }

    pub fn click_item(&mut self, id: i64, ctrl: bool, shift: bool) {
        let Some(index) = self.item_index(id) else {
            return;
        };
        if shift
            && let Some(anchor) = self.browse.selection.anchor
            && let Some(anchor_index) = self.item_index(anchor)
        {
            let start = anchor_index.min(index);
            let end = anchor_index.max(index);
            if !ctrl {
                self.browse.selection.selected.clear();
            }
            for item in &self.browse.items[start..=end] {
                self.browse.selection.selected.insert(item.record.id);
            }
            self.browse.selection.primary = Some(id);
            self.on_selection_changed();
            return;
        }
        if ctrl {
            if !self.browse.selection.selected.remove(&id) {
                self.browse.selection.selected.insert(id);
                self.browse.selection.primary = Some(id);
            } else if self.browse.selection.primary == Some(id) {
                self.browse.selection.primary = self
                    .browse
                    .items
                    .iter()
                    .rev()
                    .find(|item| self.browse.selection.selected.contains(&item.record.id))
                    .map(|item| item.record.id);
            }
            self.browse.selection.anchor = Some(id);
            self.on_selection_changed();
            return;
        }
        self.select_single(id);
    }

    pub fn select_all_items(&mut self) {
        if self.browse.items.is_empty() {
            return;
        }
        self.browse.selection.selected = self.browse.items.iter().map(|i| i.record.id).collect();
        if self.browse.selection.primary.is_none() {
            self.browse.selection.primary = self.browse.items.first().map(|i| i.record.id);
        }
        self.browse.selection.anchor = self.browse.selection.primary;
        self.on_selection_changed();
    }

    pub fn clear_selection(&mut self) {
        if self.browse.selection.selected.is_empty() && self.browse.selection.primary.is_none() {
            return;
        }
        self.browse.selection.clear();
        self.on_selection_changed();
    }

    pub fn select_by_id_internal(&mut self, id: i64) -> bool {
        if self.item_index(id).is_none() {
            return false;
        }
        self.browse.selection.clear();
        self.browse.selection.selected.insert(id);
        self.browse.selection.primary = Some(id);
        self.browse.selection.anchor = Some(id);
        self.browse.pending_scroll = Some(ScrollTarget::Item(id));
        true
    }

    pub fn select_by_id(&mut self, id: i64) -> bool {
        if self.select_by_id_internal(id) {
            self.on_selection_changed();
            true
        } else {
            self.set_status("在当前结果中找不到该媒体。");
            false
        }
    }

    fn on_selection_changed(&mut self) {
        self.browse.selection_revision = self.browse.selection_revision.wrapping_add(1);
        self.sync_preview_to_selection(true);
        self.schedule_primary_metadata();
    }

    pub fn handle_browse_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if tx.text_focused() {
            return false;
        }
        let ctrl_a = (ev.mods.ctrl || ev.mods.cmd)
            && (matches!(&ev.key, Key::Text(t) if t.eq_ignore_ascii_case("a"))
                || matches!(ev.key, Key::Command('a')));
        if ctrl_a {
            self.select_all_items();
            tx.focus("pane-center", true);
            return true;
        }
        if (ev.mods.ctrl || ev.mods.cmd)
            && matches!(&ev.key, Key::Text(t) if t.eq_ignore_ascii_case("m"))
        {
            if !self.is_busy() {
                self.open_move_to_dialog();
            }
            return true;
        }
        match &ev.key {
            Key::Left
            | Key::Right
            | Key::Up
            | Key::Down
            | Key::Home
            | Key::End
            | Key::PageUp
            | Key::PageDown => {
                if self.browse.items.is_empty() {
                    return true;
                }
                let cols = self.grid_columns();
                let last = self.browse.items.len() - 1;
                let current = self
                    .browse
                    .selection
                    .primary
                    .and_then(|id| self.item_index(id));
                let target = match current {
                    None => match ev.key {
                        Key::End => last,
                        _ => 0,
                    },
                    Some(cur) => match ev.key {
                        Key::Left => cur.saturating_sub(1),
                        Key::Right => (cur + 1).min(last),
                        Key::Up => cur.saturating_sub(cols),
                        Key::Down => (cur + cols).min(last),
                        Key::Home => 0,
                        Key::End => last,
                        Key::PageUp => cur.saturating_sub(cols * 5),
                        Key::PageDown => (cur + cols * 5).min(last),
                        _ => cur,
                    },
                };
                let id = self.browse.items[target].record.id;
                self.select_single(id);
                self.browse.pending_scroll = Some(ScrollTarget::Item(id));
                let metrics = self.grid_metrics();
                let row = target / cols;
                let row_top = row as f32 * metrics.row_pitch;
                let row_bottom = row_top + metrics.card_height;
                let current_y = self.scroll_probe.y.get() as f32;
                let viewport_h = self.scroll_probe.viewport_h.get();
                let max_y = self.scroll_probe.max_y.get().max(0.0) as f32;
                if viewport_h > 0.0 {
                    let target_y = if row_top < current_y || row_bottom - row_top > viewport_h {
                        row_top
                    } else if row_bottom > current_y + viewport_h {
                        row_bottom - viewport_h
                    } else {
                        current_y
                    }
                    .clamp(0.0, max_y);
                    if (target_y - current_y).abs() > 0.5 {
                        self.scroll_probe.y.set(f64::from(target_y));
                        tx.scroll_to_instant("browse-grid-scroll", 0.0, target_y);
                        tx.instant();
                    }
                }
                true
            }
            Key::Delete => {
                if !self.is_busy() && !self.browse.selection.selected.is_empty() {
                    self.request_remove_selected();
                }
                true
            }
            Key::Function(2) => {
                if !self.is_busy() && !self.browse.selection.selected.is_empty() {
                    self.start_rename_media_dialog();
                }
                true
            }
            Key::Enter => {
                self.open_primary(tx);
                true
            }
            Key::Escape => {
                self.clear_selection();
                true
            }
            _ => false,
        }
    }

    /// "定位到文件夹": switch the folder tree to the record's folder while
    /// keeping search/rating/tag filters, then select the item.
    pub fn reveal_in_browser(&mut self, media_id: i64) {
        let Some(record) = self
            .browse
            .items
            .iter()
            .find(|item| item.record.id == media_id)
            .map(|item| item.record.clone())
        else {
            return;
        };
        let (kind, folder) = frameshelf_core::rules::reveal::target(&record);
        let key = match (kind, folder) {
            (None, _) => FolderKey::all_media(),
            (Some(MediaLocationKind::Library), Some("")) => FolderKey::all_media(),
            (Some(MediaLocationKind::Referenced), Some("")) => FolderKey {
                location_kind: Some(MediaLocationKind::Referenced),
                folder: None,
            },
            (Some(kind), Some(folder)) => FolderKey {
                location_kind: Some(kind),
                folder: Some(folder.to_string()),
            },
            _ => FolderKey::all_media(),
        };
        let key = if key == FolderKey::all_media() || self.find_folder_node(&key).is_some() {
            key
        } else {
            FolderKey::all_media()
        };
        let same_folder = self.folder_tree.selected == key;
        let folder_label = key.folder_label();
        self.folder_tree.selected = key.clone();
        self.expand_path_to(&key);
        self.folder_tree.reveal_request = Some(key);
        self.browse.pending_select_after_reload = Some(media_id);
        if same_folder && self.item_index(media_id).is_some() {
            self.browse.pending_select_after_reload = None;
            self.apply_metadata_indexing_scope();
            if self.select_by_id(media_id) {
                self.set_status(format!("已定位到文件夹：{folder_label}"));
            }
        } else {
            self.reload_browse_async(true);
            self.apply_metadata_indexing_scope();
            self.set_status(format!("已定位到文件夹：{folder_label}"));
        }
    }

    pub fn record_folder_label(record: &MediaRecord) -> &str {
        frameshelf_core::rules::reveal::folder_label(record)
    }

    pub fn record_can_reveal(record: &MediaRecord) -> bool {
        frameshelf_core::rules::reveal::can_reveal(record)
    }

    pub fn open_primary(&mut self, tx: &mut Tx) {
        let Some(id) = self.browse.selection.primary else {
            return;
        };
        let Some(item) = self.item_by_id(id) else {
            return;
        };
        // 用加载时在后台算好的“丢失”标记，避免在 UI 线程上访问文件系统（网络盘会卡住数秒）。
        if item.is_missing {
            self.set_status("文件不存在。");
            return;
        }
        let Some(path) = self.current_record_path(&item.record) else {
            return;
        };
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_string();
        self.open_path_with_shell(path, tx);
        self.set_status(format!("已用默认程序打开：{file_name}"));
    }

    pub fn open_item_external(&mut self, id: i64, tx: &mut Tx) {
        let Some(item) = self.item_by_id(id) else {
            return;
        };
        if item.is_missing {
            self.set_status("文件不存在。");
            return;
        }
        if let Some(path) = self.current_record_path(&item.record) {
            self.open_path_with_shell(path, tx);
        }
    }

    /// 通过注入的平台 Shell 动作在后台打开路径，避免在 UI 线程做文件系统检查；
    /// 无平台实现（无头测试）时回退到 Rune 的打开能力。
    pub(super) fn open_path_with_shell(&mut self, path: std::path::PathBuf, tx: &mut Tx) {
        let Some(shell) = self.app_services.shell_actions.clone() else {
            let _ = tx.open_path(&path);
            return;
        };
        let tx_poster = self.make_poster();
        self.spawn_task("frameshelf-open-path", move || {
            let result = shell.open_path(&path);
            let _ = tx_poster.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                if let Err(error) = result {
                    s.show_error("无法打开文件", error);
                }
            })));
        });
    }

    /// 在资源管理器中定位并选中指定媒体文件。
    pub fn reveal_record_in_explorer(&mut self, id: i64) {
        let Some(item) = self.item_by_id(id) else {
            return;
        };
        if item.is_missing {
            self.set_status("文件不存在。");
            return;
        }
        let Some(path) = self.current_record_path(&item.record) else {
            return;
        };
        let Some(shell) = self.app_services.shell_actions.clone() else {
            self.set_status("当前环境不支持在资源管理器中显示。");
            return;
        };
        let label = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_string();
        let tx_poster = self.make_poster();
        self.spawn_task("frameshelf-reveal-path", move || {
            let result = shell.reveal_path(&path);
            let _ = tx_poster.send(UiMessage::Apply(Box::new(
                move |s: &mut AppState| match result {
                    Ok(()) => s.set_status(format!("已在资源管理器中显示：{label}")),
                    Err(error) => s.show_error("无法在资源管理器中显示", error),
                },
            )));
        });
    }

    pub fn request_remove_selected(&mut self) {
        if self.is_busy() {
            self.set_status("有文件操作正在进行，请等待完成后再操作。");
            return;
        }
        let ids = self.selected_ids_in_display_order();
        if ids.is_empty() {
            return;
        }
        self.confirm(
            "移出资源库",
            format!(
                "要将选中的 {} 个媒体移出资源库吗？库内文件会送入回收站，外部引用只移除记录。",
                ids.len()
            ),
            "移出",
            super::MessageAction::RemoveMedia { ids },
        );
    }

    // ── Drag and drop ───────────────────────────────────────────────────────

    pub fn accepts_drop(&self, paths: &[std::path::PathBuf]) -> bool {
        if !self.has_library() || self.is_busy() {
            return false;
        }
        let strings: Vec<String> = paths
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        !browse_drop::accepted_paths(strings.iter().map(Some)).is_empty()
    }

    pub fn on_drop_hover(&mut self, over: bool, tx: &mut Tx) {
        if over {
            self.browse.drop_hide_due = None;
            self.browse.drop_over = true;
            self.browse.drop_rejected = false;
        } else {
            self.schedule_drop_hide(tx);
        }
    }

    pub fn on_drop_rejected(&mut self, over: bool, tx: &mut Tx) {
        if over {
            self.browse.drop_hide_due = None;
            self.browse.drop_rejected = true;
            self.browse.drop_over = false;
        } else {
            self.schedule_drop_hide(tx);
        }
    }

    fn schedule_drop_hide(&mut self, tx: &mut Tx) {
        let clock = tx.clock();
        self.browse.drop_hide_due = Some(clock + 0.150);
        tx.wake_after(std::time::Duration::from_millis(150));
    }

    pub fn handle_drop_files(&mut self, paths: &[std::path::PathBuf], tx: &mut Tx) {
        self.browse.drop_over = false;
        self.browse.drop_rejected = false;
        self.browse.drop_hide_due = None;
        if !self.has_library() || self.is_busy() {
            return;
        }
        let strings: Vec<String> = paths
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        let accepted = browse_drop::accepted_paths(strings.iter().map(Some));
        if accepted.is_empty() {
            return;
        }
        self.browse.pending_drop_sources = accepted;
        let due = tx.clock() + super::DROP_DELAY;
        self.browse.drop_due_at = Some(due);
        tx.wake_after(std::time::Duration::from_millis(1));
    }

    pub fn drop_target_folder(&self) -> Option<String> {
        let selected = &self.folder_tree.selected;
        if selected.location_kind == Some(MediaLocationKind::Library) {
            selected.folder.clone()
        } else {
            None
        }
    }

    pub fn drop_target_label(&self) -> String {
        match self.drop_target_folder() {
            Some(folder) if !folder.is_empty() => folder,
            _ => "资源库根目录".to_string(),
        }
    }

    pub fn supported_formats_hint() -> String {
        media_formats::build_open_file_filter()
    }

    // ── Card context menu ───────────────────────────────────────────────────

    pub fn open_card_menu(&self, id: i64, press: PointerPress, tx: &mut Tx) {
        let menu = PopupMenu::new()
            .item(PopupItem::new("open", "打开"))
            .item(PopupItem::new("reveal_explorer", "在资源管理器中显示"))
            .item(PopupItem::new("rename", "重命名"))
            .item(PopupItem::new("move", "移动到…"))
            .separator()
            .item(PopupItem::new("remove", "移出资源库").destructive(true));
        tx.popup_menu(
            menu,
            press,
            move |s: &mut AppState, picked, tx| match picked {
                Some("open") => {
                    s.open_item_external(id, tx);
                }
                Some("reveal_explorer") => {
                    s.reveal_record_in_explorer(id);
                }
                Some("rename") => {
                    if !s.browse.selection.selected.contains(&id) {
                        s.select_single(id);
                    }
                    s.start_rename_media_dialog();
                }
                Some("move") => {
                    if !s.browse.selection.selected.contains(&id) {
                        s.select_single(id);
                    }
                    s.open_move_to_dialog();
                }
                Some("remove") => {
                    if !s.browse.selection.selected.contains(&id) {
                        s.select_single(id);
                    }
                    s.request_remove_selected();
                }
                _ => {}
            },
        );
    }

    pub fn playback_rate_label(rate: f64) -> String {
        playback_rates::format(rate)
    }
}

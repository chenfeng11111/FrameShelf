//! Browse query, filtering, sorting, selection, zoom, rename and drag/drop.

use std::collections::{HashMap, HashSet};

use frameshelf_core::cancel::CancelToken;
use frameshelf_core::models::{
    MediaLocationKind, MediaQuery, MediaRecord, MediaSortField, Tag, TagMatchMode,
};
use frameshelf_core::rules::{browse_drop, media_formats, playback_rates};
use rune::{Key, KeyEvent, PointerPress, PopupItem, PopupMenu, TextEdit, Tx, WheelEvent};

use super::{
    AppState, BrowseItem, FolderKey, RatingFilter, RenameState, SEARCH_DEBOUNCE, ScrollTarget,
    UiMessage,
};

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
        }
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
        let backend = services.backend.clone();
        let library = services.library.clone();
        self.browse.is_loading = true;
        let tx = self.make_poster();
        self.spawn_task("frameshelf-query", move || {
            let result = (|| -> Result<_, String> {
                let records = backend.query_media(&query).map_err(|e| e.to_string())?;
                let tags = backend.get_all_media_tags().map_err(|e| e.to_string())?;
                let catalog_tags = backend.get_tags().map_err(|e| e.to_string())?;
                let catalog_groups = backend.get_tag_groups().map_err(|e| e.to_string())?;
                let missing: HashSet<i64> = records
                    .iter()
                    .filter(|record| !record.resolve_path(library.root_path()).is_file())
                    .map(|record| record.id)
                    .collect();
                Ok((records, tags, catalog_tags, catalog_groups, missing))
            })();
            let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                if s.browse.generation != generation {
                    return;
                }
                s.browse.is_loading = false;
                match result {
                    Ok((records, tags_map, catalog_tags, catalog_groups, missing)) => {
                        s.apply_catalog(catalog_tags, catalog_groups);
                        let items: Vec<BrowseItem> = records
                            .into_iter()
                            .map(|record| BrowseItem {
                                tags: tags_map.get(&record.id).cloned().unwrap_or_default(),
                                is_missing: missing.contains(&record.id),
                                metadata: None,
                                record,
                            })
                            .collect();
                        s.browse.items = items;
                        s.browse.error_text = None;
                        if preserve_selection {
                            s.browse.selection.selected = preserve_selected.into_iter().collect();
                            s.browse.selection.primary = preserve_primary;
                            s.prune_selection();
                        } else {
                            s.browse.selection.clear();
                            s.browse.rename = None;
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
        match (|| -> Result<_, String> {
            let records = services
                .backend
                .query_media(&query)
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
                .filter(|record| !record.resolve_path(services.library.root_path()).is_file())
                .map(|record| record.id)
                .collect();
            Ok((records, tags, catalog_tags, catalog_groups, missing))
        })() {
            Ok((records, tags_map, catalog_tags, catalog_groups, missing)) => {
                self.apply_catalog(catalog_tags, catalog_groups);
                self.browse.items = records
                    .into_iter()
                    .map(|record| BrowseItem {
                        tags: tags_map.get(&record.id).cloned().unwrap_or_default(),
                        is_missing: missing.contains(&record.id),
                        metadata: None,
                        record,
                    })
                    .collect();
                self.browse.error_text = None;
                self.browse.is_loading = false;
                self.browse.generation = self.browse.generation.wrapping_add(1);
                if preserve_selection {
                    self.browse.selection.selected = preserve_selected.into_iter().collect();
                    self.browse.selection.primary = preserve_primary;
                    self.prune_selection();
                } else {
                    self.browse.selection.clear();
                    self.browse.rename = None;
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
    }

    pub fn set_sort(&mut self, field: MediaSortField, descending: bool) {
        if field == MediaSortField::Random {
            self.browse.sort_field = MediaSortField::Random;
            self.browse.sort_descending = false;
            self.new_random_seed();
            self.reload_browse_async(true);
            return;
        }
        if self.browse.sort_field == field && self.browse.sort_descending == descending {
            return;
        }
        self.browse.sort_field = field;
        self.browse.sort_descending = descending;
        self.reload_browse_async(true);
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
            self.layout_probe.center_width.get(),
            self.browse.items_per_row.max(1),
        )
    }

    /// Actual number of fixed-size card columns in the auto-flowing grid.
    pub fn grid_columns(&self) -> usize {
        crate::layout::grid_columns(self.grid_available_width(), self.grid_metrics().card_width)
    }

    fn zoom_scroll_anchor(&self, old_cols: usize, new_cols: usize) -> f64 {
        let width = self.grid_available_width();
        let old_metrics = crate::layout::card_metrics(width, old_cols);
        let new_metrics = crate::layout::card_metrics(width, new_cols);
        let old_columns = crate::layout::grid_columns(width, old_metrics.card_width);
        let new_columns = crate::layout::grid_columns(width, new_metrics.card_width);
        let (_, target_y) = crate::layout::zoom_anchor(
            self.scroll_probe.y.get(),
            old_columns,
            new_columns,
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
        self.sync_preview_to_selection(true);
        self.schedule_primary_metadata();
    }

    pub fn handle_browse_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if tx.text_focused() {
            return false;
        }
        if self.browse.rename.is_some() {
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
            self.open_move_to_dialog();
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
                let pitch = self.grid_metrics().row_pitch;
                let row = target / cols;
                tx.scroll_to_instant("browse-grid-scroll", 0.0, row as f32 * pitch);
                tx.instant();
                true
            }
            Key::Delete => {
                if !self.browse.selection.selected.is_empty() {
                    self.request_remove_selected();
                }
                true
            }
            Key::Function(2) => {
                if !self.browse.selection.selected.is_empty() {
                    self.begin_rename(tx);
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
            if self.select_by_id(media_id) {
                self.set_status(format!("已定位到文件夹：{folder_label}"));
            }
        } else {
            self.reload_browse_async(true);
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
        let Some(path) = self
            .item_by_id(id)
            .and_then(|item| self.current_record_path(&item.record))
        else {
            return;
        };
        if !path.is_file() {
            self.set_status("文件不存在。");
            return;
        }
        if tx.open_path(&path).is_ok() {
            self.set_status(format!(
                "已用默认程序打开：{}",
                path.file_name().and_then(|n| n.to_str()).unwrap_or("")
            ));
        }
    }

    pub fn open_item_external(&mut self, id: i64, tx: &mut Tx) {
        let Some(path) = self
            .item_by_id(id)
            .and_then(|item| self.current_record_path(&item.record))
        else {
            return;
        };
        if path.is_file() {
            let _ = tx.open_path(&path);
        }
    }

    pub fn request_remove_selected(&mut self) {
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

    // ── Rename ──────────────────────────────────────────────────────────────

    pub fn begin_rename(&mut self, tx: &mut Tx) {
        let ids = self.selected_ids_in_display_order();
        if ids.is_empty() {
            return;
        }
        let is_batch = ids.len() > 1;
        let initial = if is_batch {
            String::new()
        } else {
            let file_name = self
                .item_by_id(ids[0])
                .map(|item| item.record.file_name.clone())
                .unwrap_or_default();
            file_name
                .rsplit_once('.')
                .map(|(stem, _)| stem.to_string())
                .unwrap_or(file_name)
        };
        self.browse.rename = Some(RenameState {
            target_ids: ids,
            edit: TextEdit::new(initial),
            error_text: None,
            is_batch,
        });
        self.set_status(if is_batch {
            format!(
                "批量重命名 {} 个文件",
                self.browse.rename.as_ref().unwrap().target_ids.len()
            )
        } else {
            "重命名文件".to_string()
        });
        tx.focus("browse-rename-input", true);
    }

    pub fn cancel_rename(&mut self, tx: &mut Tx) {
        self.browse.rename = None;
        tx.focus("pane-center", true);
    }

    pub fn commit_rename(&mut self, tx: &mut Tx) {
        let Some(rename) = self.browse.rename.as_ref() else {
            return;
        };
        let text = rename.edit.text.trim().to_string();
        let ids = rename.target_ids.clone();
        let is_batch = rename.is_batch;
        if text.is_empty() {
            if let Some(rename) = self.browse.rename.as_mut() {
                rename.error_text = Some("名称不能为空。".to_string());
            }
            return;
        }
        let services = self.services();
        let Some(services) = services else {
            return;
        };
        let records: Vec<MediaRecord> = self
            .browse
            .items
            .iter()
            .filter(|item| ids.contains(&item.record.id))
            .map(|item| item.record.clone())
            .collect();
        if records.is_empty() {
            return;
        }
        let library = services.library.clone();
        let backend = services.backend.clone();
        let tx_post = self.make_poster();
        // Stop playback before renaming files so the player releases its handles.
        self.stop_preview_internal();
        self.set_status(if is_batch {
            "正在批量重命名…"
        } else {
            "正在重命名…"
        });
        self.spawn_task("frameshelf-rename", move || {
            let cancel = CancelToken::new();
            let result: Result<String, String> = if is_batch {
                frameshelf_core::services::organizer::rename_media_batch(
                    &library,
                    backend.as_ref(),
                    &records,
                    &text,
                    None,
                    &cancel,
                )
                .map(|result| {
                    if result.failed_count > 0 || !result.errors.is_empty() {
                        format!(
                            "已重命名 {} 项，跳过 {} 项，失败 {} 项：{}",
                            result.renamed_count,
                            result.skipped_count,
                            result.failed_count,
                            result.errors.join("；")
                        )
                    } else {
                        format!("已重命名 {} 项", result.renamed_count)
                    }
                })
                .map_err(|e| e.to_string())
            } else {
                frameshelf_core::services::organizer::rename_media(
                    &library,
                    backend.as_ref(),
                    &records[0],
                    &text,
                    &cancel,
                )
                .map(|_| "已完成重命名".to_string())
                .map_err(|e| e.to_string())
            };
            let _ = tx_post.send(UiMessage::Apply(Box::new(
                move |s: &mut AppState| match result {
                    Ok(message) => {
                        s.browse.rename = None;
                        s.set_status(message);
                        s.reload_browse_async(true);
                    }
                    Err(error) => {
                        if let Some(rename) = s.browse.rename.as_mut() {
                            rename.error_text = Some(error);
                        }
                    }
                },
            )));
        });
        tx.focus("pane-center", true);
    }

    /// Synchronous rename used by tests and dialog fallbacks.
    pub fn commit_rename_sync(&mut self) -> Result<(), String> {
        let Some(rename) = self.browse.rename.as_ref() else {
            return Ok(());
        };
        let text = rename.edit.text.trim().to_string();
        let ids = rename.target_ids.clone();
        let is_batch = rename.is_batch;
        if text.is_empty() {
            return Err("名称不能为空。".to_string());
        }
        let services = self
            .services()
            .ok_or_else(|| "未打开资源库。".to_string())?;
        let records: Vec<MediaRecord> = self
            .browse
            .items
            .iter()
            .filter(|item| ids.contains(&item.record.id))
            .map(|item| item.record.clone())
            .collect();
        if records.is_empty() {
            return Ok(());
        }
        self.stop_preview_internal();
        let cancel = CancelToken::new();
        let result = if is_batch {
            let result = frameshelf_core::services::organizer::rename_media_batch(
                &services.library,
                services.backend.as_ref(),
                &records,
                &text,
                None,
                &cancel,
            )
            .map_err(|e| e.to_string())?;
            format!(
                "已重命名 {} 项，跳过 {} 项，失败 {} 项",
                result.renamed_count, result.skipped_count, result.failed_count
            )
        } else {
            frameshelf_core::services::organizer::rename_media(
                &services.library,
                services.backend.as_ref(),
                &records[0],
                &text,
                &cancel,
            )
            .map_err(|e| e.to_string())?;
            "已完成重命名".to_string()
        };
        self.browse.rename = None;
        self.set_status(result);
        self.refresh_library_sync()?;
        Ok(())
    }

    // ── Drag and drop ───────────────────────────────────────────────────────

    pub fn accepts_drop(&self, paths: &[std::path::PathBuf]) -> bool {
        if !self.has_library() || self.library.is_busy {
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
        if !self.has_library() || self.library.is_busy {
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
            .item(PopupItem::new("rename", "重命名"))
            .item(PopupItem::new("move", "移动到…"))
            .separator()
            .item(PopupItem::new("remove", "移出资源库").destructive(true));
        tx.popup_menu(
            menu,
            press,
            move |s: &mut AppState, picked, tx| match picked {
                Some("open") => {
                    if let Some(path) = s
                        .item_by_id(id)
                        .and_then(|item| s.current_record_path(&item.record))
                        && path.is_file()
                    {
                        let _ = tx.open_path(&path);
                    }
                }
                Some("rename") => {
                    if !s.browse.selection.selected.contains(&id) {
                        s.select_single(id);
                    }
                    s.begin_rename(tx);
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

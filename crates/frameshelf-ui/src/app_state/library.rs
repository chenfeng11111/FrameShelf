//! Library session lifecycle: loading snapshots, installing them and refreshing.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use frameshelf_core::models::{FolderOrderState, Library, MediaQuery, MediaRecord};
use frameshelf_core::services::settings::add_recent_library;

use super::folders_tags::{build_tree, collect_expanded, node_exists};
use super::{AppState, BrowseItem, FolderKey, UiMessage};
use crate::services::LibraryServices;

pub struct LibrarySnapshot {
    pub services: Arc<LibraryServices>,
    pub disk_folders: Vec<String>,
    pub folder_entries: Vec<frameshelf_core::models::FolderEntry>,
    pub folder_order: FolderOrderState,
    pub tags: Vec<frameshelf_core::models::Tag>,
    pub tag_groups: Vec<frameshelf_core::models::TagGroup>,
    pub records: Vec<MediaRecord>,
    pub tags_by_media: HashMap<i64, Vec<frameshelf_core::models::Tag>>,
    pub missing_ids: HashSet<i64>,
    pub rating_note: String,
}

#[derive(Clone, Default)]
pub struct PreserveUi {
    pub selection: bool,
    pub expanded: HashSet<FolderKey>,
    pub selected_folder: Option<FolderKey>,
    pub collapsed_sections: HashSet<i64>,
    pub target_group: Option<i64>,
}

/// Load everything needed to display a library. Runs on a background thread
/// in the real app; safe to call synchronously in tests.
pub fn load_snapshot(services: Arc<LibraryServices>) -> Result<LibrarySnapshot, String> {
    let backend = &services.backend;
    let disk_folders = frameshelf_core::services::organizer::get_folders(&services.library)
        .map_err(|error| error.to_string())?;
    let folder_entries = backend.get_folders().map_err(|e| e.to_string())?;
    let folder_order = backend.get_folder_order().map_err(|e| e.to_string())?;
    let tags = backend.get_tags().map_err(|e| e.to_string())?;
    let tag_groups = backend.get_tag_groups().map_err(|e| e.to_string())?;
    let tags_by_media = backend.get_all_media_tags().map_err(|e| e.to_string())?;
    let rating_note = backend.get_rating_note().map_err(|e| e.to_string())?;
    let records = backend
        .query_media(&MediaQuery::default())
        .map_err(|e| e.to_string())?;
    let missing_ids = records
        .iter()
        .filter(|record| !record.resolve_path(services.library.root_path()).is_file())
        .map(|record| record.id)
        .collect();
    Ok(LibrarySnapshot {
        services,
        disk_folders,
        folder_entries,
        folder_order,
        tags,
        tag_groups,
        records,
        tags_by_media,
        missing_ids,
        rating_note,
    })
}

impl AppState {
    /// Build a lightweight snapshot preserving UI selection/expansion.
    pub fn capture_preserve(&self) -> PreserveUi {
        PreserveUi {
            selection: true,
            expanded: self.folder_tree.expanded.clone(),
            selected_folder: Some(self.folder_tree.selected.clone()),
            collapsed_sections: self.catalog.collapsed_sections.clone(),
            target_group: self.catalog.selected_target_group,
        }
    }

    pub fn open_library_async(&mut self, root_path: impl Into<String>, name: Option<String>) {
        let root_path = root_path.into();
        let name = name.map(|n| n.trim().to_string());
        let Some(factory) = self.app_services.factory.clone() else {
            self.show_error("无法打开资源库", "未配置资源库服务。");
            return;
        };
        self.library.generation = self.library.generation.wrapping_add(1);
        let generation = self.library.generation;
        let settings = self.settings.clone();
        self.library.is_busy = true;
        self.set_status(if name.is_some() {
            "正在创建资源库…"
        } else {
            "正在打开资源库…"
        });
        let tx = self.make_poster();
        self.spawn_task("frameshelf-open-library", move || {
            let result = match factory.open_or_create(&root_path, name.as_deref(), &settings) {
                Ok(outcome) => {
                    let services = outcome.services.clone();
                    match load_snapshot(services.clone()) {
                        Ok(snapshot) => Ok((outcome, snapshot)),
                        Err(error) => Err(error),
                    }
                }
                Err(error) => Err(error),
            };
            let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                if s.library.generation != generation {
                    return;
                }
                s.library.is_busy = false;
                match result {
                    Ok((outcome, snapshot)) => {
                        let notice = outcome.notice.clone();
                        let services = outcome.services.clone();
                        if matches!(s.dialog, Some(super::DialogState::NewLibrary(_))) {
                            s.dialog = None;
                        }
                        s.install_snapshot_inner(snapshot, services, None, true);
                        if let Some(notice) = notice {
                            s.show_info("旧版数据读取失败", notice);
                        }
                    }
                    Err(error) => {
                        s.library.error_text = Some(error.clone());
                        s.set_status(format!("打开资源库失败：{error}"));
                        if let Some(super::DialogState::NewLibrary(state)) = &mut s.dialog {
                            state.error_text = Some(error.clone());
                        }
                        s.show_error("无法打开资源库", error);
                    }
                }
            })));
        });
    }

    /// Synchronous open/create used by tests and headless snapshots.
    pub fn open_library_sync(
        &mut self,
        root_path: impl Into<String>,
        name: Option<&str>,
    ) -> Result<(), String> {
        let root_path = root_path.into();
        let factory = self
            .app_services
            .factory
            .clone()
            .ok_or_else(|| "未配置资源库服务。".to_string())?;
        let settings = self.settings.clone();
        let outcome = factory.open_or_create(&root_path, name, &settings)?;
        let notice = outcome.notice.clone();
        let services = outcome.services.clone();
        self.install_library_services_sync(services)?;
        if let Some(notice) = notice {
            self.show_info("旧版数据读取失败", notice);
        }
        Ok(())
    }

    pub fn install_library_services_sync(
        &mut self,
        services: Arc<LibraryServices>,
    ) -> Result<(), String> {
        let snapshot = load_snapshot(services.clone())?;
        self.install_snapshot_inner(snapshot, services, None, true);
        Ok(())
    }

    pub fn install_snapshot_inner(
        &mut self,
        snapshot: LibrarySnapshot,
        services: Arc<LibraryServices>,
        preserve: Option<PreserveUi>,
        is_new_library: bool,
    ) {
        let previous_library_root = self
            .library
            .services
            .as_ref()
            .map(|s| s.library.root_path.clone());
        let same_library =
            previous_library_root.as_deref() == Some(services.library.root_path.as_str());
        if !same_library {
            self.thumbs.clear();
            self.preview = super::PreviewState::new(true);
            self.duplicate = None;
            self.duplicate_handle.handle = None;
            self.catalog.collapsed_sections.clear();
            self.catalog.selected_target_group = None;
        }

        self.library.display_name = services.library.name.clone();
        self.library.services = Some(services.clone());
        if !same_library || self.metadata_indexer.is_none() {
            self.start_metadata_indexing(&services);
        }
        self.library.total_media_count = snapshot.records.len();
        self.library.rating_note = snapshot.rating_note;
        self.library.error_text = None;
        self.library.is_busy = false;

        // Folder tree.
        let preserve_opt = preserve;
        let preserve = preserve_opt.clone().unwrap_or_default();
        let selected_default = FolderKey::all_media();
        let previous_expanded = preserve.expanded.clone();
        let mut selected = preserve.selected_folder.clone().unwrap_or(selected_default);
        if selected != FolderKey::all_media() {
            // Validate later after building.
        }
        self.folder_tree.sort_mode = snapshot.folder_order.mode;
        self.folder_tree.manual_order = snapshot.folder_order.folders.clone();
        let comparer = services.name_comparer.clone();
        let (roots, counts) = build_tree(
            &snapshot.disk_folders,
            &snapshot.folder_entries,
            &snapshot.folder_order,
            comparer.as_ref(),
            &previous_expanded,
            &selected,
        );
        if selected != FolderKey::all_media() && !node_exists(&roots, &selected) {
            selected = FolderKey::all_media();
        }
        self.folder_tree.roots = roots;
        self.folder_tree.counts = counts;
        self.folder_tree.selected = selected.clone();
        self.folder_tree.expanded = collect_expanded(&self.folder_tree.roots, &previous_expanded);
        if selected.is_library_folder() || selected.folder.is_some() {
            self.expand_path_to(&selected);
        }
        self.folder_tree.has_folders = !self.folder_tree.roots[0].children.is_empty();

        // Catalog.
        self.apply_catalog(snapshot.tags, snapshot.tag_groups);
        if let Some(preserve) = &preserve_opt {
            if !preserve.collapsed_sections.is_empty() {
                self.catalog.collapsed_sections = preserve.collapsed_sections.clone();
                self.catalog.collapsed_sections.retain(|key| {
                    *key == frameshelf_core::rules::tag_group::UNGROUPED_KEY
                        || self.catalog.groups.iter().any(|g| g.id == *key)
                });
            }
            if preserve.target_group.is_some() {
                self.catalog.selected_target_group = preserve.target_group;
            }
        }

        // Browse items (tags map from snapshot).
        let items: Vec<BrowseItem> = snapshot
            .records
            .into_iter()
            .map(|record| BrowseItem {
                tags: snapshot
                    .tags_by_media
                    .get(&record.id)
                    .cloned()
                    .unwrap_or_default(),
                is_missing: snapshot.missing_ids.contains(&record.id),
                metadata: None,
                record,
            })
            .collect();
        // Apply the current folder filter locally? The snapshot was loaded with
        // all media; the query is applied by reload if a non-default filter is active.
        self.browse.items = items;
        self.browse.error_text = None;
        self.browse.is_loading = false;
        self.browse.generation = self.browse.generation.wrapping_add(1);
        if preserve.selection {
            self.prune_selection();
        } else {
            self.browse.selection.clear();
        }
        // If folder filter or other query differs from "all media", reload async.
        let needs_filter = !selected.is_all() || self.browse_has_query_filters();
        if needs_filter {
            self.reload_browse_async(true);
        }

        // Recent libraries bookkeeping.
        add_recent_library(
            &mut self.settings,
            &services.library,
            frameshelf_core::services::library::format_utc_now(),
        );
        self.persist_settings();

        // 时长遍历只有在浏览区按时长排序且选中真实文件夹时才会开始；
        // 打开或刷新资源库只是让索引器就绪，并让它跟上当前选中的文件夹。
        self.apply_metadata_indexing_scope();

        if is_new_library {
            self.set_status(format!("已打开资源库：{}", services.library.name));
        } else {
            self.set_status(format!("已刷新资源库：{}", services.library.name));
        }
        self.sync_preview_to_selection(false);
    }

    pub fn refresh_library_async(&mut self, preserve_selection: bool) {
        let Some(services) = self.services() else {
            return;
        };
        let preserve = if preserve_selection {
            self.capture_preserve()
        } else {
            PreserveUi {
                selected_folder: Some(self.folder_tree.selected.clone()),
                collapsed_sections: self.catalog.collapsed_sections.clone(),
                ..PreserveUi::default()
            }
        };
        self.library.generation = self.library.generation.wrapping_add(1);
        let generation = self.library.generation;
        self.library.is_busy = true;
        self.set_status("正在刷新资源库…");
        let tx = self.make_poster();
        self.spawn_task("frameshelf-refresh-library", move || {
            let result = load_snapshot(services.clone());
            let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                if s.library.generation != generation {
                    return;
                }
                match result {
                    Ok(snapshot) => {
                        s.install_snapshot_inner(snapshot, services, Some(preserve), false);
                    }
                    Err(error) => {
                        s.library.is_busy = false;
                        s.show_error("刷新资源库失败", error);
                    }
                }
            })));
        });
    }

    pub fn refresh_library_sync(&mut self) -> Result<(), String> {
        let services = self
            .services()
            .ok_or_else(|| "未打开资源库。".to_string())?;
        let preserve = self.capture_preserve();
        let snapshot = load_snapshot(services.clone())?;
        self.install_snapshot_inner(snapshot, services, Some(preserve), false);
        Ok(())
    }

    pub fn close_library(&mut self) {
        self.stop_metadata_indexing();
        self.library.services = None;
        self.library.display_name.clear();
        self.library.total_media_count = 0;
        self.folder_tree = Default::default();
        self.catalog = Default::default();
        self.browse = Default::default();
        self.preview = super::PreviewState::new(true);
        self.duplicate = None;
        self.duplicate_handle.handle = None;
        self.thumbs.clear();
        self.set_status("已关闭资源库");
    }

    pub fn library_root_path(&self) -> Option<String> {
        self.library
            .services
            .as_ref()
            .map(|services| services.library.root_path.clone())
    }

    pub fn library_object(&self) -> Option<&Library> {
        self.library.services.as_ref().map(|s| &s.library)
    }

    pub fn current_record_path(&self, record: &MediaRecord) -> Option<std::path::PathBuf> {
        let library = self.library_object()?;
        Some(record.resolve_path(library.root_path()))
    }

    pub fn add_media_to_catalog_tags(&mut self) {
        let Some(services) = self.services() else {
            return;
        };
        if let Ok(map) = services.backend.get_all_media_tags() {
            for item in &mut self.browse.items {
                item.tags = map.get(&item.record.id).cloned().unwrap_or_default();
            }
        }
    }
}

//! Library session lifecycle: loading snapshots, installing them and refreshing.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use frameshelf_core::models::{
    AppSettings, FolderOrderState, Library, MediaMetadata, MediaQuery, MediaRecord,
};
use frameshelf_core::services::settings::add_recent_library;

use super::folders_tags::{build_tree, collect_expanded, node_exists};
use super::{AppState, BrowseItem, FolderKey, MessageAction, UiMessage};
use crate::services::{LibraryFactory, LibraryServices, OpenLibraryOutcome};

pub struct LibrarySnapshot {
    pub services: Arc<LibraryServices>,
    pub disk_folders: Vec<String>,
    pub folder_entries: Vec<frameshelf_core::models::FolderEntry>,
    pub folder_order: FolderOrderState,
    pub tags: Vec<frameshelf_core::models::Tag>,
    pub tag_groups: Vec<frameshelf_core::models::TagGroup>,
    pub records: Vec<MediaRecord>,
    pub tags_by_media: HashMap<i64, Vec<frameshelf_core::models::Tag>>,
    pub metadata_by_media: HashMap<i64, MediaMetadata>,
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
    let record_ids: Vec<i64> = records.iter().map(|record| record.id).collect();
    let metadata_by_media = backend
        .get_metadata_map(&record_ids)
        .map_err(|e| e.to_string())?;
    let missing_ids = records
        .iter()
        .filter(|record| {
            !frameshelf_core::services::path_guard::resolve_record_path(&services.library, record)
                .is_some_and(|path| path.is_file())
        })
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
        metadata_by_media,
        missing_ids,
        rating_note,
    })
}

/// 打开资源库失败的原因。
enum OpenFailure {
    /// 数据确认损坏：必须由用户显式确认后才会丢弃并重建。
    Corrupt { root_path: String, reason: String },
    /// 其他错误（IO、权限、数据库被占用、格式版本不受支持等）：数据未被动过。
    Error(String),
}

type OpenResult = Result<(Arc<LibraryServices>, Option<String>, LibrarySnapshot), OpenFailure>;

/// 通过工厂打开（或创建）资源库并加载快照；确认损坏时不加载快照。
fn open_with_factory(
    factory: &Arc<dyn LibraryFactory>,
    root_path: &str,
    name: Option<&str>,
    settings: &AppSettings,
) -> OpenResult {
    match factory.open_or_create(root_path, name, settings) {
        Ok(OpenLibraryOutcome::Ready { services, notice }) => {
            match load_snapshot(services.clone()) {
                Ok(snapshot) => Ok((services, notice, snapshot)),
                Err(error) => Err(OpenFailure::Error(error)),
            }
        }
        Ok(OpenLibraryOutcome::Corrupt { root_path, reason }) => {
            Err(OpenFailure::Corrupt { root_path, reason })
        }
        Err(error) => Err(OpenFailure::Error(error)),
    }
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

    /// 打开最近列表里的资源库；目录已不存在时把它从最近列表移除并提示。
    ///
    /// 目录存在性检查会访问文件系统（网络盘可能卡住数秒），因此在后台进行。
    pub fn open_recent_library(&mut self, root_path: String) {
        let tx = self.make_poster();
        self.spawn_task("frameshelf-check-recent-library", move || {
            let exists = std::path::Path::new(&root_path).is_dir();
            let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                if exists {
                    s.open_library_async(root_path, None);
                } else {
                    frameshelf_core::services::settings::remove_recent_library(
                        &mut s.settings,
                        &root_path,
                    );
                    s.persist_settings();
                    s.show_error(
                        "无法打开资源库",
                        "该最近资源库目录不存在，已从最近列表移除。",
                    );
                }
            })));
        });
    }

    pub fn open_library_async(&mut self, root_path: impl Into<String>, name: Option<String>) {
        if self.file_ops_active() > 0 {
            self.show_error(
                "无法切换资源库",
                "有文件操作正在进行（移动、重命名、删除或导入）。请等待它们完成后再切换资源库。",
            );
            return;
        }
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
        let file_op = self.begin_file_op();
        self.spawn_task("frameshelf-open-library", move || {
            let _file_op = file_op;
            let result = open_with_factory(&factory, &root_path, name.as_deref(), &settings);
            let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                if s.library.generation != generation {
                    return;
                }
                s.library.is_busy = false;
                s.apply_open_result(result, true);
            })));
        });
    }

    /// 用户确认后丢弃损坏的数据目录（改名为带时间戳的备份）并重建资源库。
    pub fn recreate_corrupt_library_async(&mut self, root_path: String) {
        let Some(factory) = self.app_services.factory.clone() else {
            self.show_error("无法重建资源库", "未配置资源库服务。");
            return;
        };
        self.library.generation = self.library.generation.wrapping_add(1);
        let generation = self.library.generation;
        let settings = self.settings.clone();
        self.library.is_busy = true;
        self.set_status("正在重建资源库…");
        let tx = self.make_poster();
        let file_op = self.begin_file_op();
        self.spawn_task("frameshelf-recreate-library", move || {
            let _file_op = file_op;
            let result = match factory.recreate_corrupt(&root_path, &settings) {
                Ok(OpenLibraryOutcome::Ready { services, notice }) => {
                    match load_snapshot(services.clone()) {
                        Ok(snapshot) => Ok((services, notice, snapshot)),
                        Err(error) => Err(OpenFailure::Error(error)),
                    }
                }
                Ok(OpenLibraryOutcome::Corrupt { reason, .. }) => {
                    Err(OpenFailure::Corrupt { root_path, reason })
                }
                Err(error) => Err(OpenFailure::Error(error)),
            };
            let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                if s.library.generation != generation {
                    return;
                }
                s.library.is_busy = false;
                s.apply_open_result(result, true);
            })));
        });
    }

    fn apply_open_result(&mut self, result: OpenResult, is_new_library: bool) {
        match result {
            Ok((services, notice, snapshot)) => {
                if matches!(self.dialog, Some(super::DialogState::NewLibrary(_))) {
                    self.dialog = None;
                }
                self.install_snapshot_inner(snapshot, services, None, is_new_library);
                if let Some(notice) = notice {
                    self.show_info("旧版数据读取失败", notice);
                }
            }
            Err(OpenFailure::Corrupt { root_path, reason }) => {
                // 磁盘上的数据尚未被改动：必须由用户显式确认后才丢弃并重建。
                self.set_status("资源库数据已损坏，等待确认");
                if let Some(super::DialogState::NewLibrary(state)) = &mut self.dialog {
                    state.error_text = Some(reason.clone());
                }
                self.confirm(
                    "资源库数据已损坏",
                    format!(
                        "{reason}\n\n是否丢弃旧数据并重建资源库？\n旧数据会保留为 .frameshelf.discarded-<时间戳> 备份，不会被删除。"
                    ),
                    "丢弃并重建",
                    MessageAction::RecreateCorruptLibrary { root_path },
                );
            }
            Err(OpenFailure::Error(error)) => {
                self.library.error_text = Some(error.clone());
                self.set_status(format!("打开资源库失败：{error}"));
                if let Some(super::DialogState::NewLibrary(state)) = &mut self.dialog {
                    state.error_text = Some(error.clone());
                }
                self.show_error("无法打开资源库", error);
            }
        }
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
        let result = open_with_factory(&factory, &root_path, name, &settings);
        match result {
            Ok((services, notice, snapshot)) => {
                self.install_snapshot_inner(snapshot, services, None, true);
                if let Some(notice) = notice {
                    self.show_info("旧版数据读取失败", notice);
                }
                Ok(())
            }
            Err(OpenFailure::Corrupt { root_path, reason }) => {
                self.confirm(
                    "资源库数据已损坏",
                    format!(
                        "{reason}\n\n是否丢弃旧数据并重建资源库？\n旧数据会保留为 .frameshelf.discarded-<时间戳> 备份，不会被删除。"
                    ),
                    "丢弃并重建",
                    MessageAction::RecreateCorruptLibrary { root_path },
                );
                Ok(())
            }
            Err(OpenFailure::Error(error)) => Err(error),
        }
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
            self.library_session = self.library_session.wrapping_add(1);
            if let Some(previous) = self.preview.image_cancel.take() {
                previous.cancel();
            }
            if let Some(previous) = self.browse.metadata_cancel.take() {
                previous.cancel();
            }
            self.browse.metadata_generation = self.browse.metadata_generation.wrapping_add(1);
            self.close_duplicate_for_library_change();
            let poster = self.make_poster();
            self.preview.shutdown_player(Some(&poster));
            self.thumbs.clear();
            self.preview = super::PreviewState::new(true);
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
        let preserve = preserve.unwrap_or_default();
        let selected_default = FolderKey::all_media();
        let previous_expanded = preserve.expanded.clone();
        let mut selected = preserve.selected_folder.clone().unwrap_or(selected_default);
        self.folder_tree.sort_mode = snapshot.folder_order.mode;
        self.folder_tree.manual_order = snapshot.folder_order.folders.clone();
        let comparer = services.name_comparer.clone();
        let (roots, counts) = build_tree(
            &snapshot.disk_folders,
            &snapshot.folder_entries,
            &snapshot.folder_order,
            comparer.as_ref(),
            &previous_expanded,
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
                metadata: snapshot.metadata_by_media.get(&record.id).cloned(),
                record,
            })
            .collect();
        // The snapshot was loaded with all media; a folder/tag/rating filter is applied by
        // the reload below. Installing the full set first would briefly show the whole
        // library in the grid and in the "N 项媒体" count, inconsistent with the selected folder.
        let needs_filter = !selected.is_all() || self.browse_has_query_filters();
        if needs_filter {
            if !same_library {
                self.browse.items.clear();
                self.browse.selection.clear();
            }
            self.browse.error_text = None;
            self.browse.is_loading = true;
            self.browse.generation = self.browse.generation.wrapping_add(1);
            if !preserve.selection {
                self.browse.selection.clear();
            }
        } else {
            self.browse.items = items;
            self.browse.error_text = None;
            self.browse.is_loading = false;
            self.browse.generation = self.browse.generation.wrapping_add(1);
            if preserve.selection {
                self.prune_selection();
            } else {
                self.browse.selection.clear();
            }
        }
        self.browse.selection_revision = self.browse.selection_revision.wrapping_add(1);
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
        if self.file_ops_active() > 0 {
            self.show_error(
                "无法关闭资源库",
                "有文件操作正在进行（移动、重命名、删除或导入）。请等待它们完成后再关闭资源库。",
            );
            return;
        }
        self.library.generation = self.library.generation.wrapping_add(1);
        self.library.is_busy = false;
        self.library_session = self.library_session.wrapping_add(1);
        if let Some(previous) = self.preview.image_cancel.take() {
            previous.cancel();
        }
        if let Some(previous) = self.browse.metadata_cancel.take() {
            previous.cancel();
        }
        self.stop_metadata_indexing();
        self.close_duplicate_for_library_change();
        let poster = self.make_poster();
        self.preview.shutdown_player(Some(&poster));
        self.library.services = None;
        self.library.display_name.clear();
        self.library.total_media_count = 0;
        self.folder_tree = Default::default();
        self.catalog = Default::default();
        self.browse = Default::default();
        self.preview = super::PreviewState::new(true);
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
        frameshelf_core::services::path_guard::resolve_record_path(library, record)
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

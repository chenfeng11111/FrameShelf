//! Modal dialogs: new library, import, move-to, tag picker, text prompt,
//! rating note and message box state machines.

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex};

use frameshelf_core::cancel::CancelToken;
use frameshelf_core::models::{
    ImportMode, ImportProgress, ImportRequest, MediaLocationKind, MediaOperationProgress,
    MediaQuery, MediaRecord,
};
use frameshelf_core::rules::format as format_rules;
use rune::{TextEdit, Tx};

use super::folders_tags::{self, node_key};
use super::{
    AppState, DialogState, FolderKey, ImportDialogState, MessageAction, MessageKind,
    MoveToDialogState, NewLibraryDialogState, TextPromptDialogState, TextPromptPurpose, UiMessage,
};

impl AppState {
    // ── Generic dialog plumbing ─────────────────────────────────────────────

    pub fn close_dialog(&mut self, _tx: &mut Tx) {
        if self
            .dialog
            .as_ref()
            .is_some_and(|dialog| dialog.allows_close())
        {
            self.dialog = None;
        }
    }

    pub fn cancel_dialog(&mut self, _tx: &mut Tx) {
        if matches!(&self.dialog, Some(DialogState::Import(state)) if state.is_running) {
            return;
        }
        self.dialog = None;
    }

    pub fn cancel_message(&mut self) {
        self.message = None;
    }

    pub fn confirm_message(&mut self) {
        let Some(message) = self.message.take() else {
            return;
        };
        if message.kind == MessageKind::Error {
            return;
        }
        if matches!(
            message.action,
            MessageAction::ConfirmCutImport
                | MessageAction::DeleteFolder { .. }
                | MessageAction::RemoveMedia { .. }
                | MessageAction::RecreateCorruptLibrary { .. }
        ) && self.is_busy()
        {
            self.show_error(
                "无法执行",
                "有操作正在进行（打开、刷新、移动、重命名、删除或导入），请等待完成后再试。",
            );
            return;
        }
        match message.action {
            MessageAction::None => {}
            MessageAction::ConfirmCutImport => {
                self.start_import(ImportMode::Move);
            }
            MessageAction::DeleteFolder { folder, .. } => {
                self.execute_delete_folder(folder);
            }
            MessageAction::RemoveMedia { ids } => {
                self.execute_remove_media(ids);
            }
            MessageAction::DeleteTag { tag_id, .. } => {
                self.delete_tag(tag_id);
            }
            MessageAction::DeleteTagGroup { group_id, .. } => {
                self.delete_tag_group(group_id);
            }
            MessageAction::RecreateCorruptLibrary { root_path } => {
                self.recreate_corrupt_library_async(root_path);
            }
        }
    }

    pub fn request_delete_tag(&mut self, tag_id: i64) {
        let Some(tag) = self
            .catalog
            .tags
            .iter()
            .find(|tag| tag.id == tag_id)
            .cloned()
        else {
            return;
        };
        self.confirm(
            "删除标签",
            format!(
                "删除标签「{}」后，{} 个媒体上的该标签关联也会被移除。确定删除吗？",
                tag.name, tag.media_count
            ),
            "删除",
            MessageAction::DeleteTag {
                tag_id,
                name: tag.name,
                count: tag.media_count,
            },
        );
    }

    pub fn request_delete_tag_group(&mut self, group_id: i64) {
        let Some(group) = self
            .catalog
            .groups
            .iter()
            .find(|group| group.id == group_id)
            .cloned()
        else {
            return;
        };
        self.confirm(
            "删除标签分组",
            format!(
                "删除分组「{}」后，其中的标签会变为未分组（标签本身不会删除）。确定删除吗？",
                group.name
            ),
            "删除",
            MessageAction::DeleteTagGroup {
                group_id,
                name: group.name,
            },
        );
    }

    // ── New library dialog ──────────────────────────────────────────────────

    pub fn open_new_library_dialog(&mut self) {
        self.dialog = Some(DialogState::NewLibrary(NewLibraryDialogState {
            folder_path: String::new(),
            folder_edit: TextEdit::default(),
            name_edit: TextEdit::default(),
            error_text: None,
            last_suggested_name: String::new(),
        }));
    }

    pub fn set_new_library_folder(&mut self, path: String) {
        let Some(DialogState::NewLibrary(state)) = self.dialog.as_mut() else {
            return;
        };
        let suggested = folder_display_name(&path);
        let current = state.name_edit.text.trim().to_string();
        if current.is_empty() || current == state.last_suggested_name {
            state.name_edit = TextEdit::new(suggested.clone());
            state.last_suggested_name = suggested;
        }
        state.folder_edit = TextEdit::new(path.clone());
        state.folder_path = path;
        state.error_text = None;
    }

    pub fn confirm_new_library(&mut self) {
        let Some(DialogState::NewLibrary(state)) = self.dialog.as_ref() else {
            return;
        };
        let edits = state.folder_edit.text.trim().to_string();
        let folder = if edits.is_empty() {
            state.folder_path.trim().to_string()
        } else {
            edits
        };
        if folder.is_empty() {
            self.set_new_library_error("请选择资源库文件夹。".to_string());
            return;
        }
        let mut name = state.name_edit.text.trim().to_string();
        if name.is_empty() {
            name = folder_display_name(&folder);
        }
        // 目录存在性检查会访问文件系统（网络盘可能卡住数秒），放到后台任务里。
        let tx = self.make_poster();
        self.spawn_task("frameshelf-check-library-folder", move || {
            let exists = Path::new(&folder).is_dir();
            let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                if exists {
                    s.open_library_async(folder, Some(name));
                } else {
                    s.set_new_library_error("文件夹不存在，请重新选择。".to_string());
                }
            })));
        });
    }

    fn set_new_library_error(&mut self, error: String) {
        if let Some(DialogState::NewLibrary(state)) = self.dialog.as_mut() {
            state.error_text = Some(error);
        }
    }

    // ── Import dialog ───────────────────────────────────────────────────────

    pub fn open_import_dialog(&mut self, sources: Vec<String>) {
        if !self.has_library() || self.is_busy() {
            return;
        }
        let target = self.drop_target_folder();
        let dialog = ImportDialogState::new(sources, target);
        self.dialog = Some(DialogState::Import(dialog));
        self.enumerate_import_candidates();
    }

    pub fn open_import_dialog_for_selected(&mut self) {
        let sources: Vec<String> = self
            .selected_items_in_display_order()
            .into_iter()
            .filter_map(|item| self.current_record_path(&item.record))
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        self.open_import_dialog(sources);
    }

    fn enumerate_import_candidates(&mut self) {
        let Some(DialogState::Import(state)) = self.dialog.as_mut() else {
            return;
        };
        let sources = state.sources.clone();
        if sources.is_empty() {
            state.candidate_count = 0;
            state.candidate_size = 0;
            state.candidate_text = "尚未选择来源。".to_string();
            state.is_enumerating = false;
            return;
        }
        state.is_enumerating = true;
        state.candidate_text = "正在扫描来源…".to_string();
        // 全局代数：对话框重建后旧扫描的结果不会写进新对话框（对话框状态里的计数会从 0 重新开始）。
        self.import_candidate_generation = self.import_candidate_generation.wrapping_add(1);
        let generation = self.import_candidate_generation;
        let tx = self.make_poster();
        self.spawn_task("frameshelf-enumerate-import", move || {
            let cancel = CancelToken::new();
            let result = frameshelf_core::services::import::ImportService::new()
                .enumerate_candidates(&sources, true, &cancel)
                .map(|items| {
                    let size: i64 = items.iter().map(|item| item.size_bytes).sum();
                    (items.len(), size)
                })
                .map_err(|e| e.to_string());
            let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                if s.import_candidate_generation != generation {
                    return;
                }
                let Some(DialogState::Import(state)) = s.dialog.as_mut() else {
                    return;
                };
                state.is_enumerating = false;
                match result {
                    Ok((count, size)) => {
                        state.candidate_count = count;
                        state.candidate_size = size;
                        state.candidate_text = if count == 0 {
                            "没有找到可导入的媒体文件。".to_string()
                        } else {
                            format!(
                                "找到 {count} 个候选媒体文件（共 {}）。",
                                format_rules::format_size(size)
                            )
                        };
                    }
                    Err(error) => {
                        state.candidate_count = 0;
                        state.candidate_size = 0;
                        state.candidate_text = format!("无法扫描来源：{error}");
                    }
                }
            })));
        });
    }

    pub fn add_import_sources(&mut self, paths: Vec<String>) {
        let Some(DialogState::Import(state)) = self.dialog.as_mut() else {
            return;
        };
        let mut existing: HashSet<String> = state
            .sources
            .iter()
            .map(|source| source.to_lowercase())
            .collect();
        let mut changed = false;
        for path in paths {
            let trimmed = path.trim().to_string();
            if trimmed.is_empty() {
                continue;
            }
            if existing.insert(trimmed.to_lowercase()) {
                state.sources.push(trimmed);
                changed = true;
            }
        }
        if changed {
            self.enumerate_import_candidates();
        }
    }

    pub fn remove_import_source(&mut self, index: usize) {
        let Some(DialogState::Import(state)) = self.dialog.as_mut() else {
            return;
        };
        if state.is_running || index >= state.sources.len() {
            return;
        }
        state.sources.remove(index);
        state.selected_source = None;
        self.enumerate_import_candidates();
    }

    pub fn remove_selected_import_source(&mut self) {
        let index = match self.dialog.as_ref() {
            Some(DialogState::Import(state)) => state.selected_source,
            _ => None,
        };
        if let Some(index) = index {
            self.remove_import_source(index);
        }
    }

    pub fn clear_import_sources(&mut self) {
        let Some(DialogState::Import(state)) = self.dialog.as_mut() else {
            return;
        };
        if state.is_running {
            return;
        }
        state.sources.clear();
        state.selected_source = None;
        self.enumerate_import_candidates();
    }

    pub fn select_import_source(&mut self, index: usize) {
        if let Some(DialogState::Import(state)) = self.dialog.as_mut()
            && index < state.sources.len()
        {
            state.selected_source = Some(index);
        }
    }

    pub fn set_import_mode(&mut self, mode: ImportMode) {
        let Some(DialogState::Import(state)) = self.dialog.as_mut() else {
            return;
        };
        if state.is_running {
            return;
        }
        state.mode = mode;
    }

    pub fn confirm_import(&mut self) {
        if self.is_busy() {
            self.show_error("无法导入", "有文件操作正在进行，请等待完成后再导入。");
            return;
        }
        let Some(DialogState::Import(state)) = self.dialog.as_ref() else {
            return;
        };
        if state.is_running || state.is_enumerating {
            return;
        }
        if state.sources.is_empty() {
            if let Some(DialogState::Import(state)) = self.dialog.as_mut() {
                state.has_errors = true;
                state.errors = vec!["请先添加要导入的文件或文件夹。".to_string()];
                state.summary_text = "尚未选择来源。".to_string();
            }
            return;
        }
        let mode = state.mode;
        if mode == ImportMode::Move {
            self.confirm(
                "剪切到资源库",
                "剪切会把原位置的文件移动到资源库，原文件将不再保留在原位置。确定继续吗？",
                "继续剪切",
                MessageAction::ConfirmCutImport,
            );
        } else {
            self.start_import(mode);
        }
    }

    fn start_import(&mut self, mode: ImportMode) {
        if self.is_busy() {
            return;
        }
        let Some(services) = self.services() else {
            return;
        };
        let (sources, target, cancel) = {
            let Some(DialogState::Import(state)) = self.dialog.as_mut() else {
                return;
            };
            if state.is_running {
                return;
            }
            let sources = state.sources.clone();
            let target = state.target_folder.clone();
            state.ran_mode = Some(mode);
            state.was_started = true;
            state.is_running = true;
            state.summary_text.clear();
            state.errors.clear();
            state.has_errors = false;
            state.progress_value = 0.0;
            state.current_file_text.clear();
            let verb = ImportDialogState::mode_verb(mode);
            state.progress_text = format!("准备{verb}…");
            let cancel = CancelToken::new();
            state.cancel = Some(cancel.clone());
            (sources, target, cancel)
        };

        let library = services.library.clone();
        let backend = services.backend.clone();
        let tx = self.make_poster();
        let tx_progress = Arc::new(Mutex::new(tx.clone()));
        let file_op = self.begin_file_op();
        self.spawn_task("frameshelf-import", move || {
            let _file_op = file_op;
            let request = ImportRequest {
                source_paths: sources,
                mode,
                target_folder: target,
                recursive: true,
            };
            let progress = {
                let tx_progress = tx_progress.clone();
                move |progress: ImportProgress| {
                    let tx = tx_progress
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .clone();
                    let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                        let Some(DialogState::Import(state)) = s.dialog.as_mut() else {
                            return;
                        };
                        if !state.is_running || state.ran_mode != Some(mode) {
                            return;
                        }
                        let verb = ImportDialogState::mode_verb(mode);
                        state.progress_text = if progress.total_files > 0 {
                            format!(
                                "{verb}中 {}/{}",
                                progress.processed_files, progress.total_files
                            )
                        } else {
                            format!("{verb}中…")
                        };
                        state.progress_value = if progress.total_files > 0 {
                            f64::from(progress.processed_files) * 100.0
                                / f64::from(progress.total_files)
                        } else {
                            0.0
                        };
                        state.current_file_text = progress.current_file.unwrap_or_default();
                    })));
                }
            };
            let result = frameshelf_core::services::import::ImportService::new().import(
                &library,
                backend.as_ref(),
                &request,
                Some(&progress),
                &cancel,
            );
            let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                let Some(DialogState::Import(state)) = s.dialog.as_mut() else {
                    return;
                };
                if state.ran_mode != Some(mode) {
                    return;
                }
                state.is_running = false;
                state.cancel = None;
                match result {
                    Ok(import_result) => {
                        let verb = match mode {
                            ImportMode::Copy => "已复制",
                            ImportMode::Move => "已剪切",
                            ImportMode::Reference => "已登记引用",
                        };
                        let mut summary = format!("{verb} {} 项", import_result.imported_count);
                        if import_result.skipped_count > 0 {
                            summary.push_str(&format!("，跳过 {} 项", import_result.skipped_count));
                        }
                        if import_result.failed_count > 0 {
                            summary.push_str(&format!("，失败 {} 项", import_result.failed_count));
                        }
                        summary.push('。');
                        if mode == ImportMode::Move
                            && import_result.skipped_count == 0
                            && import_result.failed_count == 0
                            && import_result.imported_count > 0
                        {
                            summary.push_str("原文件已从原位置移走。");
                        }
                        state.summary_text = summary;
                        state.errors = import_result.errors.clone();
                        state.has_errors = !state.errors.is_empty();
                        state.progress_value = 100.0;
                        state.progress_text = format!("{}完成", ImportDialogState::mode_verb(mode));
                        state.current_file_text.clear();
                        let status_text = state.summary_text.clone();
                        s.set_status(status_text);
                    }
                    Err(frameshelf_core::Error::Cancelled) => {
                        state.summary_text = format!(
                            "{}已取消，已经导入的媒体会保留在资源库中。",
                            ImportDialogState::mode_verb(mode)
                        );
                        state.progress_text = "已取消".to_string();
                        state.current_file_text.clear();
                    }
                    Err(error) => {
                        let message = error.to_string();
                        state.summary_text =
                            format!("{}失败：{message}", ImportDialogState::mode_verb(mode));
                        state.errors = vec![message];
                        state.has_errors = true;
                    }
                }
                s.reload_library_after_import();
            })));
        });
    }

    fn reload_library_after_import(&mut self) {
        self.refresh_library_async(true);
    }

    pub fn cancel_import(&mut self) {
        let Some(DialogState::Import(state)) = self.dialog.as_mut() else {
            return;
        };
        if !state.is_running {
            return;
        }
        if let Some(cancel) = state.cancel.take() {
            cancel.cancel();
            state.progress_text = "正在取消…".to_string();
        }
    }

    pub fn close_import_dialog(&mut self) {
        if let Some(DialogState::Import(state)) = &self.dialog
            && state.is_running
        {
            return;
        }
        self.dialog = None;
    }

    // ── Move-to dialog ──────────────────────────────────────────────────────

    pub fn open_move_to_dialog(&mut self) {
        if self.is_busy() {
            self.set_status("有文件操作正在进行，请等待完成后再操作。");
            return;
        }
        let selected = self.selected_ids_in_display_order();
        if selected.is_empty() {
            return;
        }
        let selected_set: HashSet<i64> = selected.iter().copied().collect();
        let records: Vec<MediaRecord> = self
            .browse
            .items
            .iter()
            .filter(|item| selected_set.contains(&item.record.id))
            .map(|item| item.record.clone())
            .collect();
        let library_records: Vec<&MediaRecord> = records
            .iter()
            .filter(|record| record.location_kind == MediaLocationKind::Library)
            .collect();
        if library_records.is_empty() {
            self.set_status("外部引用的文件保留在原位置，不能移动。");
            return;
        }
        let primary_id = self
            .browse
            .selection
            .primary
            .unwrap_or(library_records[0].id);
        let source_folder = library_records
            .iter()
            .find(|record| record.id == primary_id)
            .map(|record| record.folder.clone())
            .unwrap_or_else(|| library_records[0].folder.clone());
        let root = self.build_library_root_tree();
        let root_key = FolderKey::library(String::new());
        let source_key = if source_folder.is_empty() {
            root_key.clone()
        } else {
            FolderKey::library(source_folder.clone())
        };
        let mut expanded = HashSet::new();
        expanded.insert(root_key.clone());
        if let Some(node) = folders_tags::find_node(std::slice::from_ref(&root), &source_key) {
            let mut temp = vec![root.clone()];
            let _ = frameshelf_core::rules::folder_tree::expand_ancestors(&mut temp, node);
            for node in frameshelf_core::rules::folder_tree::enumerate(&temp) {
                if node.is_expanded {
                    expanded.insert(node_key(node));
                }
            }
        }
        // MoveTo tree expands root so top-level folders are visible.
        self.dialog = Some(DialogState::MoveTo(MoveToDialogState {
            roots: vec![root],
            expanded,
            selected: Some(source_key),
            media_ids: library_records.iter().map(|r| r.id).collect(),
            error_text: None,
            scroll_pending: true,
        }));
    }

    pub fn move_to_select(&mut self, key: FolderKey) {
        if let Some(DialogState::MoveTo(state)) = self.dialog.as_mut() {
            state.selected = Some(key);
            state.error_text = None;
        }
    }

    pub fn move_to_toggle_expanded(&mut self, key: FolderKey) {
        if let Some(DialogState::MoveTo(state)) = self.dialog.as_mut()
            && !state.expanded.remove(&key)
        {
            state.expanded.insert(key);
        }
    }

    pub fn confirm_move_to(&mut self) {
        if self.is_busy() {
            if let Some(DialogState::MoveTo(state)) = self.dialog.as_mut() {
                state.error_text = Some("有文件操作正在进行，请等待完成后再试。".to_string());
            }
            return;
        }
        let Some(DialogState::MoveTo(state)) = self.dialog.as_ref() else {
            return;
        };
        let Some(target_key) = state.selected.clone() else {
            if let Some(DialogState::MoveTo(state)) = self.dialog.as_mut() {
                state.error_text = Some("请选择目标文件夹。".to_string());
            }
            return;
        };
        let ids = state.media_ids.clone();
        let target = target_key.folder.clone().unwrap_or_default();
        let Some(services) = self.services() else {
            return;
        };
        // Stop playback before moving files so the player releases its handles.
        self.stop_preview_internal();
        let id_set: HashSet<i64> = ids.iter().copied().collect();
        let records: Vec<MediaRecord> = self
            .browse
            .items
            .iter()
            .filter(|item| id_set.contains(&item.record.id))
            .map(|item| item.record.clone())
            .collect();
        self.dialog = None;
        let total = records.len() as i32;
        self.progress.operation = Some(super::StatusProgress::determined("正在移动", 0, total));
        let library = services.library.clone();
        let backend = services.backend.clone();
        let tx = self.make_poster();
        let tx_progress = Arc::new(Mutex::new(tx.clone()));
        let file_op = self.begin_file_op();
        self.spawn_task("frameshelf-move-media", move || {
            let _file_op = file_op;
            let cancel = CancelToken::new();
            let progress = {
                let tx_progress = tx_progress.clone();
                move |progress: MediaOperationProgress| {
                    let tx = tx_progress
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .clone();
                    let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                        s.progress.operation = Some(super::StatusProgress::determined(
                            "正在移动",
                            progress.completed,
                            progress.total,
                        ));
                    })));
                }
            };
            let result = frameshelf_core::services::organizer::move_media(
                &library,
                backend.as_ref(),
                &records,
                Some(&target),
                Some(&progress),
                &cancel,
            );
            let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                s.progress.operation = None;
                match result {
                    Ok(result) => {
                        let mut summary = format!("已移动 {} 项", result.moved_count);
                        if result.skipped_count > 0 {
                            summary.push_str(&format!("，跳过 {} 项", result.skipped_count));
                        }
                        if result.failed_count > 0 {
                            summary.push_str(&format!("，失败 {} 项", result.failed_count));
                        }
                        s.set_status(summary);
                        if result.failed_count > 0 && !result.errors.is_empty() {
                            s.show_error("移动失败", result.errors.join("\n"));
                        }
                        s.refresh_library_async(true);
                    }
                    Err(error) => s.show_error("移动失败", error.to_string()),
                }
            })));
        });
    }

    // ── Text prompt dialog ──────────────────────────────────────────────────

    pub fn open_text_prompt(
        &mut self,
        title: &str,
        label: &str,
        initial: String,
        purpose: TextPromptPurpose,
    ) {
        self.dialog = Some(DialogState::TextPrompt(TextPromptDialogState {
            title: title.to_string(),
            label: label.to_string(),
            edit: TextEdit::new(initial),
            error_text: None,
            purpose,
        }));
    }

    pub fn open_new_folder_dialog(&mut self) {
        if self.is_busy() {
            self.set_status("有文件操作正在进行，请等待完成后再操作。");
            return;
        }
        let parent = self
            .folder_tree
            .selected
            .location_kind
            .filter(|kind| *kind == MediaLocationKind::Library)
            .and(self.folder_tree.selected.folder.clone());
        self.open_text_prompt(
            "新建文件夹",
            "文件夹名称",
            String::new(),
            TextPromptPurpose::NewFolder { parent },
        );
    }

    pub fn open_rename_folder_dialog(&mut self) {
        if self.is_busy() {
            self.set_status("有文件操作正在进行，请等待完成后再操作。");
            return;
        }
        let selected = &self.folder_tree.selected;
        if selected.location_kind != Some(MediaLocationKind::Library)
            || selected.folder.as_deref().is_none_or(|f| f.is_empty())
        {
            self.set_status("请选择要重命名的库内文件夹。");
            return;
        }
        let Some(folder) = selected.folder.clone() else {
            return;
        };
        let label = folder
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(&folder)
            .to_string();
        self.open_text_prompt(
            "重命名文件夹",
            "新名称",
            label,
            TextPromptPurpose::RenameFolder { folder },
        );
    }

    pub fn open_delete_folder_confirm(&mut self) {
        if self.is_busy() {
            self.set_status("有文件操作正在进行，请等待完成后再操作。");
            return;
        }
        let selected = &self.folder_tree.selected;
        if selected.location_kind != Some(MediaLocationKind::Library)
            || selected.folder.as_deref().is_none_or(|f| f.is_empty())
        {
            self.set_status("请选择要删除的库内文件夹。");
            return;
        }
        let Some(folder) = selected.folder.clone() else {
            return;
        };
        let count = self
            .find_folder_node(selected)
            .map(|node| self.folder_recursive_count(node))
            .unwrap_or(0) as usize;
        self.confirm(
            "删除文件夹",
            format!(
                "要将文件夹「{}」及其中的 {} 个媒体移入回收站吗？",
                folder, count
            ),
            "删除",
            MessageAction::DeleteFolder { folder, count },
        );
    }

    pub fn set_text_prompt_error(&mut self, error: String) {
        if let Some(DialogState::TextPrompt(state)) = self.dialog.as_mut() {
            state.error_text = Some(error);
        }
    }

    pub fn confirm_text_prompt(&mut self) {
        let Some(DialogState::TextPrompt(state)) = self.dialog.as_ref() else {
            return;
        };
        let file_purpose = matches!(
            state.purpose,
            TextPromptPurpose::NewFolder { .. }
                | TextPromptPurpose::RenameFolder { .. }
                | TextPromptPurpose::RenameMedia { .. }
        );
        if file_purpose && self.is_busy() {
            self.set_text_prompt_error("有文件操作正在进行，请等待完成后再试。".to_string());
            return;
        }
        let text = state.edit.text.trim().to_string();
        let purpose_is_note = matches!(
            state.purpose,
            TextPromptPurpose::AddMarker { .. } | TextPromptPurpose::EditMarker { .. }
        );
        if text.is_empty() && !purpose_is_note {
            self.set_text_prompt_error("名称不能为空。".to_string());
            return;
        }
        let Some(services) = self.services() else {
            return;
        };
        let backend = services.backend.clone();
        let library = services.library.clone();
        let tx = self.make_poster();
        match &state.purpose {
            TextPromptPurpose::AddMarker {
                media_id,
                position_ms,
            } => {
                let media_id = *media_id;
                let position_ms = *position_ms;
                let note = if text.is_empty() {
                    None
                } else {
                    Some(text.clone())
                };
                self.dialog = None;
                self.spawn_task("frameshelf-add-marker", move || {
                    let result = backend
                        .add_marker(media_id, position_ms, note.as_deref())
                        .map_err(|e| e.to_string());
                    let _ = tx.send(UiMessage::Apply(Box::new(
                        move |s: &mut AppState| match result {
                            Ok(marker) => {
                                if s.preview.media_id == Some(media_id) {
                                    s.preview.markers.push(marker);
                                    s.preview.markers.sort_by_key(|m| (m.position_ms, m.id));
                                }
                                s.set_status("已添加标记");
                            }
                            Err(error) => s.show_error("添加标记失败", error),
                        },
                    )));
                });
            }
            TextPromptPurpose::EditMarker {
                marker_id,
                media_id,
            } => {
                let marker_id = *marker_id;
                let media_id = *media_id;
                let note = text.clone();
                self.dialog = None;
                self.spawn_task("frameshelf-edit-marker", move || {
                    let normalized =
                        frameshelf_core::models::MediaMarker::normalize_note(Some(&note));
                    let result = backend
                        .update_marker_note(
                            marker_id,
                            if normalized.is_empty() {
                                None
                            } else {
                                Some(normalized.as_str())
                            },
                        )
                        .map_err(|e| e.to_string());
                    let _ = tx.send(UiMessage::Apply(Box::new(
                        move |s: &mut AppState| match result {
                            Ok(()) => {
                                if s.preview.media_id == Some(media_id)
                                    && let Some(marker) =
                                        s.preview.markers.iter_mut().find(|m| m.id == marker_id)
                                {
                                    marker.note = normalized;
                                }
                                s.set_status("已更新标记备注");
                            }
                            Err(error) => s.show_error("更新标记失败", error),
                        },
                    )));
                });
            }
            TextPromptPurpose::NewFolder { parent } => {
                let parent = parent.clone();
                let name = text.clone();
                self.dialog = None;
                let file_op = self.begin_file_op();
                self.spawn_task("frameshelf-create-folder", move || {
                    let _file_op = file_op;
                    let cancel = CancelToken::new();
                    let result = frameshelf_core::services::organizer::create_folder(
                        &library,
                        parent.as_deref(),
                        &name,
                        &cancel,
                    );
                    let _ = tx.send(UiMessage::Apply(Box::new(
                        move |s: &mut AppState| match result {
                            Ok(folder) => {
                                s.set_status(format!("已新建文件夹：{folder}"));
                                s.refresh_library_async(true);
                            }
                            Err(error) => {
                                s.set_text_prompt_error(error.to_string());
                                s.open_text_prompt(
                                    "新建文件夹",
                                    "文件夹名称",
                                    name,
                                    TextPromptPurpose::NewFolder { parent },
                                );
                                s.set_text_prompt_error(error.to_string());
                            }
                        },
                    )));
                });
            }
            TextPromptPurpose::RenameFolder { folder } => {
                let folder = folder.clone();
                let new_name = text.clone();
                self.dialog = None;
                self.stop_preview_internal();
                let file_op = self.begin_file_op();
                self.spawn_task("frameshelf-rename-folder", move || {
                    let _file_op = file_op;
                    let cancel = CancelToken::new();
                    let result = frameshelf_core::services::organizer::rename_folder(
                        &library,
                        backend.as_ref(),
                        &folder,
                        &new_name,
                        &cancel,
                    );
                    let _ = tx.send(UiMessage::Apply(Box::new(
                        move |s: &mut AppState| match result {
                            Ok(new_folder) => {
                                s.apply_folder_rename_in_order(&folder, &new_folder);
                                s.save_folder_order_async();
                                s.set_status(format!("已重命名文件夹：{new_folder}"));
                                s.refresh_library_async(true);
                            }
                            Err(error) => {
                                s.open_text_prompt(
                                    "重命名文件夹",
                                    "新名称",
                                    new_name,
                                    TextPromptPurpose::RenameFolder { folder },
                                );
                                s.set_text_prompt_error(error.to_string());
                            }
                        },
                    )));
                });
            }
            TextPromptPurpose::RenameMedia { media_ids } => {
                let ids = media_ids.clone();
                let new_name = text.clone();
                let is_batch = ids.len() > 1;
                let id_set: HashSet<i64> = ids.iter().copied().collect();
                let records: Vec<MediaRecord> = self
                    .browse
                    .items
                    .iter()
                    .filter(|item| id_set.contains(&item.record.id))
                    .map(|item| item.record.clone())
                    .collect();
                if records.is_empty() {
                    self.set_text_prompt_error("所选媒体已不存在。".to_string());
                    return;
                }
                self.dialog = None;
                self.stop_preview_internal();
                let file_op = self.begin_file_op();
                self.spawn_task("frameshelf-rename-media", move || {
                    let _file_op = file_op;
                    let cancel = CancelToken::new();
                    let result = if is_batch {
                        frameshelf_core::services::organizer::rename_media_batch(
                            &library,
                            backend.as_ref(),
                            &records,
                            &new_name,
                            None,
                            &cancel,
                        )
                        .map(|result| {
                            format!(
                                "已重命名 {} 项，跳过 {} 项，失败 {} 项",
                                result.renamed_count, result.skipped_count, result.failed_count
                            )
                        })
                        .map_err(|e| e.to_string())
                    } else {
                        frameshelf_core::services::organizer::rename_media(
                            &library,
                            backend.as_ref(),
                            &records[0],
                            &new_name,
                            &cancel,
                        )
                        .map(|_| "已完成重命名".to_string())
                        .map_err(|e| e.to_string())
                    };
                    let _ = tx.send(UiMessage::Apply(Box::new(
                        move |s: &mut AppState| match result {
                            Ok(message) => {
                                s.set_status(message);
                                s.refresh_library_async(true);
                            }
                            Err(error) => {
                                s.open_text_prompt(
                                    if is_batch {
                                        "批量重命名"
                                    } else {
                                        "重命名文件"
                                    },
                                    "新名称",
                                    new_name,
                                    TextPromptPurpose::RenameMedia { media_ids: ids },
                                );
                                s.set_text_prompt_error(error);
                            }
                        },
                    )));
                });
            }
            TextPromptPurpose::RenameTag { tag_id } => {
                let tag_id = *tag_id;
                let name = text.clone();
                self.dialog = None;
                self.spawn_task("frameshelf-rename-tag", move || {
                    let result = backend.rename_tag(tag_id, &name).map_err(|e| e.to_string());
                    let _ = tx.send(UiMessage::Apply(Box::new(
                        move |s: &mut AppState| match result {
                            Ok(()) => {
                                s.set_status("已重命名标签");
                                s.reload_browse_async(true);
                            }
                            Err(error) => {
                                s.open_text_prompt(
                                    "重命名标签",
                                    "标签名称",
                                    name,
                                    TextPromptPurpose::RenameTag { tag_id },
                                );
                                s.set_text_prompt_error(error);
                            }
                        },
                    )));
                });
            }
            TextPromptPurpose::NewTagGroup => {
                let name = text.clone();
                self.dialog = None;
                self.spawn_task("frameshelf-create-tag-group", move || {
                    let result = backend
                        .create_tag_group(&name)
                        .map(|_| ())
                        .map_err(|e| e.to_string());
                    let _ = tx.send(UiMessage::Apply(Box::new(
                        move |s: &mut AppState| match result {
                            Ok(()) => {
                                s.set_status("已新建标签分组");
                                s.reload_browse_async(true);
                            }
                            Err(error) => {
                                s.open_text_prompt(
                                    "新建标签分组",
                                    "分组名称",
                                    name,
                                    TextPromptPurpose::NewTagGroup,
                                );
                                s.set_text_prompt_error(error);
                            }
                        },
                    )));
                });
            }
            TextPromptPurpose::RenameTagGroup { group_id } => {
                let group_id = *group_id;
                let name = text.clone();
                self.dialog = None;
                self.spawn_task("frameshelf-rename-tag-group", move || {
                    let result = backend
                        .rename_tag_group(group_id, &name)
                        .map_err(|e| e.to_string());
                    let _ = tx.send(UiMessage::Apply(Box::new(
                        move |s: &mut AppState| match result {
                            Ok(()) => {
                                s.set_status("已重命名标签分组");
                                s.reload_browse_async(true);
                            }
                            Err(error) => {
                                s.open_text_prompt(
                                    "重命名标签分组",
                                    "分组名称",
                                    name,
                                    TextPromptPurpose::RenameTagGroup { group_id },
                                );
                                s.set_text_prompt_error(error);
                            }
                        },
                    )));
                });
            }
        }
    }

    pub fn start_rename_tag_dialog(&mut self, tag_id: i64) {
        let Some(tag) = self
            .catalog
            .tags
            .iter()
            .find(|tag| tag.id == tag_id)
            .cloned()
        else {
            return;
        };
        self.open_text_prompt(
            "重命名标签",
            "标签名称",
            tag.name,
            TextPromptPurpose::RenameTag { tag_id },
        );
    }

    pub fn start_rename_tag_group_dialog(&mut self, group_id: i64) {
        let Some(group) = self
            .catalog
            .groups
            .iter()
            .find(|group| group.id == group_id)
            .cloned()
        else {
            return;
        };
        self.open_text_prompt(
            "重命名标签分组",
            "分组名称",
            group.name,
            TextPromptPurpose::RenameTagGroup { group_id },
        );
    }

    pub fn start_new_tag_group_dialog(&mut self) {
        self.open_text_prompt(
            "新建标签分组",
            "分组名称",
            String::new(),
            TextPromptPurpose::NewTagGroup,
        );
    }

    pub fn start_rename_media_dialog(&mut self) {
        if self.is_busy() {
            self.set_status("有文件操作正在进行，请等待完成后再操作。");
            return;
        }
        let ids = self.selected_ids_in_display_order();
        if ids.is_empty() {
            return;
        }
        let initial = if ids.len() > 1 {
            String::new()
        } else {
            self.item_by_id(ids[0])
                .map(|item| {
                    item.record
                        .file_name
                        .rsplit_once('.')
                        .map(|(stem, _)| stem.to_string())
                        .unwrap_or_else(|| item.record.file_name.clone())
                })
                .unwrap_or_default()
        };
        self.open_text_prompt(
            if ids.len() > 1 {
                "批量重命名"
            } else {
                "重命名文件"
            },
            "新名称",
            initial,
            TextPromptPurpose::RenameMedia { media_ids: ids },
        );
    }

    // ── Folder / media file operations ──────────────────────────────────────

    pub fn execute_delete_folder(&mut self, folder: String) {
        if self.is_busy() {
            self.show_error("无法删除文件夹", "有文件操作正在进行，请等待完成后再试。");
            return;
        }
        let Some(services) = self.services() else {
            return;
        };
        let Some(recycle_bin) = services.recycle_bin.clone() else {
            self.show_error("删除文件夹失败", "回收站服务不可用。");
            return;
        };
        let library = services.library.clone();
        let backend = services.backend.clone();
        // Stop playback before deleting a folder so open media handles are released.
        self.stop_preview_internal();
        self.progress.operation = Some(super::StatusProgress::indeterminate("正在删除文件夹…"));
        let tx = self.make_poster();
        let file_op = self.begin_file_op();
        self.spawn_task("frameshelf-delete-folder", move || {
            let _file_op = file_op;
            let cancel = CancelToken::new();
            let result = frameshelf_core::services::organizer::delete_folder(
                &library,
                backend.as_ref(),
                recycle_bin.as_ref(),
                &folder,
                &cancel,
            );
            let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                s.progress.operation = None;
                match result {
                    Ok(count) => {
                        s.apply_folder_removed_from_order(&folder);
                        s.set_status(format!("已删除文件夹，共移除 {count} 项媒体"));
                        s.folder_tree.selected = FolderKey::all_media();
                        s.refresh_library_async(true);
                    }
                    Err(error) => s.show_error("删除文件夹失败", error.to_string()),
                }
            })));
        });
    }

    pub fn execute_remove_media(&mut self, ids: Vec<i64>) {
        if self.is_busy() {
            self.show_error("无法移出资源库", "有文件操作正在进行，请等待完成后再试。");
            return;
        }
        if ids.is_empty() {
            return;
        }
        let Some(services) = self.services() else {
            return;
        };
        let Some(recycle_bin) = services.recycle_bin.clone() else {
            self.show_error("移出资源库失败", "回收站服务不可用，无法移出文件。");
            return;
        };
        let id_set: HashSet<i64> = ids.iter().copied().collect();
        let library = services.library.clone();
        let backend = services.backend.clone();
        // Stop playback before moving files to the recycle bin.
        self.stop_preview_internal();
        self.progress.operation = Some(super::StatusProgress::determined(
            "正在移出",
            0,
            ids.len() as i32,
        ));
        let tx = self.make_poster();
        let tx_progress = Arc::new(Mutex::new(tx.clone()));
        let file_op = self.begin_file_op();
        self.spawn_task("frameshelf-remove-media", move || {
            let _file_op = file_op;
            let records: Vec<MediaRecord> = match backend.query_media(&MediaQuery::default()) {
                Ok(records) => records
                    .into_iter()
                    .filter(|record| id_set.contains(&record.id))
                    .collect(),
                Err(error) => {
                    let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                        s.progress.operation = None;
                        s.show_error("移出资源库失败", format!("无法读取媒体记录：{error}"));
                    })));
                    return;
                }
            };
            if records.is_empty() {
                let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                    s.progress.operation = None;
                    s.set_status("未找到要移出的媒体记录");
                })));
                return;
            }
            let cancel = CancelToken::new();
            let progress = {
                let tx_progress = tx_progress.clone();
                move |progress: MediaOperationProgress| {
                    let tx = tx_progress
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .clone();
                    let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                        s.progress.operation = Some(super::StatusProgress::determined(
                            "正在移出",
                            progress.completed,
                            progress.total,
                        ));
                    })));
                }
            };
            progress(MediaOperationProgress::new(records.len() as i32, 0));
            let result = frameshelf_core::services::organizer::delete_media_files(
                &library,
                backend.as_ref(),
                recycle_bin.as_ref(),
                &records,
                Some(&progress),
                &cancel,
            );
            let _ = tx.send(UiMessage::Apply(Box::new(move |s: &mut AppState| {
                s.progress.operation = None;
                match result {
                    Ok(removal) => {
                        let removed = removal.removable_ids.len();
                        let mut text = format!("已移出 {removed} 项媒体");
                        if !removal.failures.is_empty() {
                            text.push_str(&format!("，{} 项无法删除", removal.failures.len()));
                        }
                        s.set_status(text);
                        if !removal.failures.is_empty() {
                            s.show_error("部分文件未能移出", removal.failures.join("\n"));
                        }
                        s.refresh_library_async(true);
                    }
                    Err(error) => s.show_error("移出资源库失败", error.to_string()),
                }
            })));
        });
    }

    // ── Tag picker helpers ──────────────────────────────────────────────────

    pub fn tag_picker_assigned_map(&self) -> (HashSet<i64>, HashSet<i64>) {
        let Some(DialogState::TagPicker(picker)) = &self.dialog else {
            return (HashSet::new(), HashSet::new());
        };
        let wanted: HashSet<i64> = picker.media_ids.iter().copied().collect();
        let items: Vec<&super::BrowseItem> = self
            .browse
            .items
            .iter()
            .filter(|item| wanted.contains(&item.record.id))
            .collect();
        let total = items.len();
        if total == 0 {
            return (HashSet::new(), HashSet::new());
        }
        let mut counts: std::collections::HashMap<i64, usize> = Default::default();
        for item in items {
            for tag in &item.tags {
                *counts.entry(tag.id).or_insert(0) += 1;
            }
        }
        let assigned = counts
            .iter()
            .filter(|(_, count)| **count == total)
            .map(|(id, _)| *id)
            .collect();
        let partial = counts
            .iter()
            .filter(|(_, count)| **count > 0 && **count < total)
            .map(|(id, _)| *id)
            .collect();
        (assigned, partial)
    }

    pub fn toggle_tag_picker_checked(&mut self, tag_id: i64) {
        if let Some(DialogState::TagPicker(picker)) = self.dialog.as_mut()
            && !picker.checked_new.remove(&tag_id)
        {
            picker.checked_new.insert(tag_id);
        }
    }

    pub fn toggle_tag_picker_section(&mut self, key: i64) {
        if let Some(DialogState::TagPicker(picker)) = self.dialog.as_mut()
            && !picker.collapsed_sections.remove(&key)
        {
            picker.collapsed_sections.insert(key);
        }
    }

    pub fn tag_picker_search_active(&self) -> bool {
        match &self.dialog {
            Some(DialogState::TagPicker(picker)) => !picker.search_edit.text.trim().is_empty(),
            _ => false,
        }
    }
}

fn folder_display_name(path: &str) -> String {
    let trimmed = path.trim_end_matches(['\\', '/']);
    trimmed
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(trimmed)
        .to_string()
}

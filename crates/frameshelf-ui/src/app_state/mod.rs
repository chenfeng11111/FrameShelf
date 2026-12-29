//! Global UI state for FrameShelf (Rune).
//!
//! `AppState` owns all interface state: library session, folder tree, tag
//! dictionary, browse query/selection, preview, detail, dialogs, progress and
//! the duplicate-videos window. Views only read `&AppState`; handlers call
//! `&mut AppState` methods. Blocking work runs in background tasks and posts
//! closures back through the mailbox (see [`UiMessage`]).

use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use frameshelf_core::models::{AppSettings, AppTheme, MediaLocationKind};
use rune::{TextEdit, Tx};

use crate::layout;
use crate::services::{AppServices, LibraryServices};
use crate::thumbs::ThumbStore;

pub mod browse;
pub mod dialogs;
pub mod duplicates;
pub mod folders_tags;
pub mod library;
pub mod preview_detail;
pub mod settings_saver;
pub mod thumbs;
pub mod update;

pub use settings_saver::SettingsSaver;
pub use update::{UpdateDialogState, UpdateDownloadDetail, UpdateInfoState, UpdateUiState};

mod browse_state;
mod dialog_state;
mod duplicate_window_state;
mod library_state;
mod mailbox;
mod preview_state;
mod probes;

pub use browse_state::{
    AnimationPlayback, BrowseItem, BrowseState, CatalogState, FolderKey, FolderTreeState,
    RatingFilter, ScrollTarget, SelectionState,
};
pub use dialog_state::{
    DialogState, ImportDialogState, MessageAction, MessageExtraAction, MessageKind, MessageState,
    MoveToDialogState, NewLibraryDialogState, RatingNoteDialogState, TagPickerDialogState,
    TextPromptDialogState, TextPromptPurpose,
};
pub use duplicate_window_state::{
    DuplicateCounters, DuplicateGroupState, DuplicateRow, DuplicateWindowHandleSlot,
    DuplicateWindowState, LayoutState,
};
pub use library_state::{
    FileOpGuard, FileOpTracker, LibraryState, MetadataIndexUi, ProgressState, StatusProgress,
};
pub use mailbox::{UiAction, UiMessage, UiPoster};
pub use preview_state::PreviewState;
pub use probes::{LayoutProbe, ScrollProbe};

pub const SEARCH_DEBOUNCE: f64 = 0.3;
pub const DROP_DELAY: f64 = 0.001;

pub struct AppState {
    pub settings: AppSettings,
    pub app_services: AppServices,
    pub layout: LayoutState,
    pub layout_probe: Rc<LayoutProbe>,
    pub scroll_probe: Rc<ScrollProbe>,
    pub library: LibraryState,
    pub folder_tree: FolderTreeState,
    pub catalog: CatalogState,
    pub browse: BrowseState,
    pub preview: PreviewState,
    pub progress: ProgressState,
    pub metadata_indexer: Option<frameshelf_core::services::metadata_indexer::MetadataIndexer>,
    pub metadata_indexer_generation: u64,
    pub dialog: Option<DialogState>,
    /// 对话框输入框的 `on_edit` 闭包在对话框变体已不匹配时的丢弃缓冲区（避免按键触发 panic）。
    pub scratch_edit: TextEdit,
    pub message: Option<MessageState>,
    pub duplicate: Option<DuplicateWindowState>,
    pub duplicate_handle: DuplicateWindowHandleSlot,
    /// Identifies the current duplicate-window thumbnail target so results
    /// from a closed/rescanned window are ignored.
    pub duplicate_thumb_generation: u64,
    /// 查重扫描的全局代数：窗口关闭再打开后旧扫描的结果不会写进新窗口。
    pub duplicate_scan_generation: u64,
    /// 导入对话框候选扫描的全局代数：对话框重建后旧扫描的结果不会写进新对话框。
    pub import_candidate_generation: u64,
    /// 串行化的设置保存队列（只保留最新快照）。
    pub settings_saver: SettingsSaver,
    pub thumbs: ThumbStore,
    pub mailbox_tx: UiPoster,
    pub mailbox_wake: Arc<Mutex<Option<rune::Waker>>>,
    pub mailbox_rx: Receiver<UiMessage>,
    pub pending_actions: Vec<UiAction>,
    pub last_action: String,
    pub work_area: (f32, f32),
    pub duplicate_counters: DuplicateCounters,
    pub last_window_title: String,
    pub update: UpdateUiState,
    /// 资源库会话代数：切换/关闭资源库时递增，旧会话的后台回写据此丢弃。
    pub library_session: u64,
    /// 进行中的文件操作计数（退出/安装更新/关窗前必须为 0）。
    pub file_ops: FileOpTracker,
}

impl AppState {
    pub fn new(settings: AppSettings, app_services: AppServices) -> Self {
        let (mailbox_sender, mailbox_rx) = channel();
        let mailbox_wake = Arc::new(Mutex::new(None));
        let mailbox_tx = UiPoster {
            tx: mailbox_sender,
            wake: Arc::clone(&mailbox_wake),
        };
        let left =
            layout::normalize_columns(settings.left_column_ratio, settings.right_column_ratio);
        let items_per_row = layout::clamp_items_per_row(settings.items_per_row as usize);
        let mut preview = PreviewState::new(true);
        preview.volume = settings.playback_volume.clamp(0, 100);
        preview.volume_live.snap(preview.volume as f32 / 100.0);
        preview.is_muted = settings.playback_muted;
        let settings_saver = SettingsSaver::new(mailbox_tx.clone());
        Self {
            layout: LayoutState {
                left_ratio: left.0,
                right_ratio: left.1,
                left_top_ratio: layout::normalize_top(settings.left_top_ratio),
                right_top_ratio: layout::normalize_top(settings.right_top_ratio),
                work_area: (1280.0, 800.0),
                main_window_rect: None,
            },
            layout_probe: Rc::new(LayoutProbe::default()),
            scroll_probe: Rc::new(ScrollProbe::default()),
            settings,
            app_services,
            library: LibraryState::default(),
            folder_tree: FolderTreeState::default(),
            catalog: CatalogState::default(),
            browse: BrowseState {
                items_per_row,
                ..BrowseState::default()
            },
            preview,
            progress: ProgressState::default(),
            metadata_indexer: None,
            metadata_indexer_generation: 0,
            dialog: None,
            scratch_edit: TextEdit::default(),
            message: None,
            duplicate: None,
            duplicate_handle: DuplicateWindowHandleSlot { handle: None },
            duplicate_thumb_generation: 0,
            duplicate_scan_generation: 0,
            import_candidate_generation: 0,
            settings_saver,
            thumbs: ThumbStore::default(),
            mailbox_tx,
            mailbox_wake,
            mailbox_rx,
            pending_actions: Vec::new(),
            last_action: "就绪".to_string(),
            work_area: (1280.0, 800.0),
            duplicate_counters: DuplicateCounters::default(),
            last_window_title: "FrameShelf".to_string(),
            update: UpdateUiState::default(),
            library_session: 0,
            file_ops: FileOpTracker::new(),
        }
    }

    pub fn has_library(&self) -> bool {
        self.library.has_library()
    }

    pub fn is_busy(&self) -> bool {
        // 任何会改动磁盘文件的后台操作进行中时同样视为忙碌，工具栏/关窗门禁随之生效。
        self.library.is_busy || self.file_ops_active() > 0
    }

    /// 登记一次会改动磁盘文件的后台操作；守卫必须移动到任务闭包中。
    pub fn begin_file_op(&self) -> FileOpGuard {
        self.file_ops.begin()
    }

    /// 当前进行中的文件操作数量。
    pub fn file_ops_active(&self) -> usize {
        self.file_ops.active()
    }

    pub fn services(&self) -> Option<Arc<LibraryServices>> {
        self.library.services.clone()
    }

    pub fn status_text(&self) -> String {
        if !self.library.status_text.is_empty() {
            self.library.status_text.clone()
        } else {
            self.last_action.clone()
        }
    }

    pub fn set_status(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.library.status_text = text.clone();
        self.last_action = text;
    }

    pub fn show_error(&mut self, title: impl Into<String>, message: impl Into<String>) {
        self.message = Some(MessageState {
            kind: MessageKind::Error,
            title: title.into(),
            message: message.into(),
            confirm_label: "确定".to_string(),
            action: MessageAction::None,
            extra_action: None,
        });
    }

    /// 显示普通提示弹窗（例如旧版数据读取失败后已丢弃并重建）。
    pub fn show_info(&mut self, title: impl Into<String>, message: impl Into<String>) {
        self.message = Some(MessageState {
            kind: MessageKind::Info,
            title: title.into(),
            message: message.into(),
            confirm_label: "确定".to_string(),
            action: MessageAction::None,
            extra_action: None,
        });
    }

    /// 显示「关于 FrameShelf」对话框：版本、许可证、第三方署名与“检查更新”入口。
    pub fn open_about(&mut self) {
        self.message = Some(MessageState {
            kind: MessageKind::Info,
            title: "关于 FrameShelf".to_string(),
            message: about_text(),
            confirm_label: "确定".to_string(),
            action: MessageAction::None,
            extra_action: Some(MessageExtraAction::CheckUpdate),
        });
    }

    /// 响应消息弹窗上的附加按钮。
    pub fn message_extra_action(&mut self) {
        let Some(message) = self.message.take() else {
            return;
        };
        match message.extra_action {
            Some(MessageExtraAction::CheckUpdate) => self.check_for_update(true),
            None => self.message = Some(message),
        }
    }

    pub fn confirm(
        &mut self,
        title: impl Into<String>,
        message: impl Into<String>,
        confirm_label: impl Into<String>,
        action: MessageAction,
    ) {
        self.message = Some(MessageState {
            kind: MessageKind::Confirm,
            title: title.into(),
            message: message.into(),
            confirm_label: confirm_label.into(),
            action,
            extra_action: None,
        });
    }

    /// Run a closure on the shared Rune task pool.
    pub fn spawn_task(&self, name: impl Into<String>, work: impl FnOnce() + Send + 'static) {
        let _ = self.try_spawn_task(name, work);
    }

    /// Like [`Self::spawn_task`], but reports when no task thread could be
    /// created so callers can roll back bookkeeping tied to the task.
    pub fn try_spawn_task(
        &self,
        name: impl Into<String>,
        work: impl FnOnce() + Send + 'static,
    ) -> std::io::Result<()> {
        rune::task::spawn(name.into(), work)
    }

    /// Install the Rune wake callback used by [`UiPoster`] (called from `AppSpec::setup`).
    pub fn set_waker(&mut self, waker: rune::Waker) {
        if let Ok(mut guard) = self.mailbox_wake.lock() {
            *guard = Some(waker);
        }
    }

    /// Queue a UI-thread state update. Safe to call from background threads.
    pub fn make_poster(&self) -> UiPoster {
        self.mailbox_tx.clone()
    }

    pub fn post_action(&self, action: impl FnOnce(&mut AppState) + Send + 'static) {
        let _ = self.mailbox_tx.send(UiMessage::Apply(Box::new(action)));
    }

    /// Spawn background work that posts a UI update when done.
    pub fn spawn_post(
        &self,
        name: impl Into<String>,
        work: impl FnOnce(UiPoster) + Send + 'static,
    ) {
        let tx = self.mailbox_tx.clone();
        self.spawn_task(name, move || work(tx));
    }

    /// Drain queued background updates. Returns true when state changed.
    pub fn poll_messages(&mut self) -> bool {
        let mut changed = false;
        while let Ok(message) = self.mailbox_rx.try_recv() {
            match message {
                UiMessage::Apply(action) => {
                    action(self);
                    changed = true;
                }
            }
        }
        changed
    }

    /// 当前界面配色主题（来自持久化设置）。
    pub fn theme(&self) -> AppTheme {
        self.settings.theme
    }

    /// 当前是否使用暗色主题。
    pub fn is_dark_theme(&self) -> bool {
        self.settings.theme.is_dark()
    }

    /// 在亮色与暗色主题之间切换，并同步主窗口 / 查重窗口的原生外观后持久化。
    pub fn toggle_theme(&mut self, tx: &mut Tx) {
        self.set_theme(self.settings.theme.toggled(), tx);
    }

    /// 设置界面主题；同时更新 Rune 窗口外观（标题栏、原生菜单）并保存设置。
    pub fn set_theme(&mut self, theme: AppTheme, tx: &mut Tx) {
        let changed = self.settings.theme != theme;
        self.settings.theme = theme;
        self.apply_theme_to_windows(tx);
        if changed {
            self.persist_settings();
        }
    }

    /// 把当前主题同步到原生窗口外观（主窗口走 `Tx`，已打开的查重窗口走窗口句柄）。
    pub fn apply_theme_to_windows(&self, tx: &mut Tx) {
        let scheme = crate::theme::color_scheme(self.settings.theme);
        tx.set_color_scheme(scheme);
        if let Some(handle) = self.duplicate_handle.handle.as_ref() {
            handle.set_color_scheme(scheme);
        }
    }

    /// 提交最新设置快照；由串行保存队列在后台落盘（见 [`SettingsSaver`]）。
    pub fn persist_settings(&self) {
        self.settings_saver.submit(
            self.app_services.settings_store.clone(),
            self.settings.clone(),
        );
    }

    /// 等待已提交的设置快照全部落盘；返回最近一次保存错误（如果有）。
    pub fn flush_settings(&self) -> Option<String> {
        self.settings_saver.flush()
    }

    /// Persist layout ratios into `settings` and save.
    pub fn persist_layout(&mut self) {
        let (left, right) =
            layout::normalize_columns(self.layout.left_ratio, self.layout.right_ratio);
        self.layout.left_ratio = left;
        self.layout.right_ratio = right;
        self.settings.left_column_ratio = left;
        self.settings.right_column_ratio = right;
        self.settings.left_top_ratio = layout::normalize_top(self.layout.left_top_ratio);
        self.settings.right_top_ratio = layout::normalize_top(self.layout.right_top_ratio);
        self.persist_settings();
    }

    pub fn save_layout_snapshot(&mut self) {
        self.persist_layout();
    }

    /// Update in-memory window geometry from Rune's native placement report.
    /// Persistence happens on close/Drop via [`Self::save_layout_snapshot`].
    pub fn apply_window_placement(&mut self, placement: rune::WindowPlacement) {
        let scale = if placement.scale.is_finite() && placement.scale > 0.0 {
            placement.scale
        } else {
            1.0
        };
        if let Some((_, (ow, oh))) = placement.work_area {
            self.layout.work_area = ((ow as f64 / scale) as f32, (oh as f64 / scale) as f32);
        }
        let ((ax, ay), (aw, ah)) = (placement.position, placement.content_size);
        if aw > 0 && ah > 0 && aw <= 100_000 && ah <= 100_000 {
            self.layout.main_window_rect = Some((
                (f64::from(ax) / scale) as f32,
                (f64::from(ay) / scale) as f32,
                (f64::from(aw) / scale) as f32,
                (f64::from(ah) / scale) as f32,
            ));
        }
        let ((px, py), (pw, ph)) = if placement.maximized || placement.minimized {
            placement
                .restore
                .unwrap_or((placement.position, placement.content_size))
        } else {
            (placement.position, placement.content_size)
        };
        if pw > 0 && ph > 0 && pw <= 100_000 && ph <= 100_000 {
            self.settings.window_width = (f64::from(pw) / scale).max(1.0);
            self.settings.window_height = (f64::from(ph) / scale).max(1.0);
            self.settings.window_left = Some(f64::from(px) / scale);
            self.settings.window_top = Some(f64::from(py) / scale);
        }
        self.settings.window_maximized = placement.maximized;
    }

    /// 主窗口当前在逻辑桌面坐标中的 `(x, y, width, height)`。
    pub fn main_window_rect(&self) -> Option<(f32, f32, f32, f32)> {
        if let Some(rect) = self.layout.main_window_rect
            && rect.2 > 0.0
            && rect.3 > 0.0
        {
            return Some(rect);
        }
        let left = self.settings.window_left?;
        let top = self.settings.window_top?;
        let width = self.settings.window_width;
        let height = self.settings.window_height;
        if width > 0.0 && height > 0.0 && width.is_finite() && height.is_finite() {
            Some((left as f32, top as f32, width as f32, height as f32))
        } else {
            None
        }
    }

    /// 计算让弹出窗口中心与主窗口中心重合时，弹出窗口左上角在逻辑桌面坐标中的位置。
    pub fn centered_popup_position(&self, popup_size: (f32, f32)) -> Option<(f64, f64)> {
        self.main_window_rect()
            .map(|rect| layout::centered_popup_position(rect, popup_size))
    }

    pub fn visible_items(&self) -> &[BrowseItem] {
        &self.browse.items
    }

    pub fn primary_item(&self) -> Option<&BrowseItem> {
        let id = self.browse.selection.primary?;
        self.browse.items.iter().find(|item| item.record.id == id)
    }

    pub fn item_by_id(&self, id: i64) -> Option<&BrowseItem> {
        self.browse.items.iter().find(|item| item.record.id == id)
    }

    pub fn selected_items_in_display_order(&self) -> Vec<&BrowseItem> {
        self.browse
            .items
            .iter()
            .filter(|item| self.browse.selection.selected.contains(&item.record.id))
            .collect()
    }

    pub fn selected_ids_in_display_order(&self) -> Vec<i64> {
        self.browse
            .items
            .iter()
            .filter(|item| self.browse.selection.selected.contains(&item.record.id))
            .map(|item| item.record.id)
            .collect()
    }

    /// Poll hook driven by `AppSpec::poll`.
    pub fn poll_ui(&mut self, now: f64, tx: &mut Tx) -> bool {
        let mut changed = self.poll_messages();
        let title = self.library.window_title();
        if title != self.last_window_title {
            self.last_window_title = title.clone();
            tx.set_title(title);
        }
        let mut next_wake: Option<f64> = None;

        // Requested tree reveal: scroll the header row just enough to be visible.
        if let Some(key) = self.folder_tree.reveal_request.take() {
            tx.scroll_into_view(crate::views::left::folder_node_key(&key));
            changed = true;
        }
        // Folder switched: return the middle browse grid to the top instantly.
        if self.browse.pending_scroll_to_top {
            self.browse.pending_scroll_to_top = false;
            self.browse.pending_scroll = None;
            self.scroll_probe.y.set(0.0);
            tx.scroll_to_instant("browse-grid-scroll", 0.0, 0.0);
            tx.instant();
            changed = true;
        }
        // "Move to" dialog: scroll the initially selected source folder row into view.
        if let Some(DialogState::MoveTo(state)) = self.dialog.as_mut()
            && state.scroll_pending
        {
            state.scroll_pending = false;
            if let Some(key) = state.selected.clone() {
                let node_key = if key.location_kind.is_none()
                    || (key.location_kind == Some(MediaLocationKind::Library)
                        && key.folder.as_deref() == Some(""))
                {
                    "move-node-root".to_string()
                } else {
                    format!(
                        "move-node-{}",
                        crate::views::left::encode_key_part(&format!(
                            "{:?}-{}",
                            key.location_kind,
                            key.folder.as_deref().unwrap_or("")
                        ))
                    )
                };
                tx.scroll_into_view(node_key);
                changed = true;
            }
        }

        // Playback events / observed properties and animated-image clocks.
        if self.poll_preview_ui(now, &mut next_wake) {
            changed = true;
        }
        // Re-request any visible cover that was evicted or dropped.
        self.ensure_browse_thumbnails();
        self.ensure_duplicate_thumbnails();

        let consider = |due: f64, next_wake: &mut Option<f64>| match next_wake {
            Some(current) if *current <= due => {}
            _ => *next_wake = Some(due),
        };

        // Delayed background update check after startup.
        if !self.update.auto_check_done {
            let deadline = *self.update.auto_check_deadline.get_or_insert(now + 3.0);
            consider(deadline, &mut next_wake);
            if now >= deadline {
                self.update.auto_check_done = true;
                changed = true;
                if self.settings.auto_check_update && self.app_services.update_backend.is_some() {
                    self.check_for_update(false);
                }
            }
        }

        // Search debounce.
        if let Some(due) = self.browse.search_due {
            consider(due, &mut next_wake);
            if now >= due {
                self.browse.search_due = None;
                self.submit_search_now();
                changed = true;
            }
        }

        // Deferred drag/drop window opening.
        if let Some(due) = self.browse.drop_due_at {
            consider(due, &mut next_wake);
            if now >= due {
                self.browse.drop_due_at = None;
                let sources = std::mem::take(&mut self.browse.pending_drop_sources);
                if !sources.is_empty() && self.has_library() && !self.is_busy() {
                    // Bring the main window to the front in the turn after the
                    // drop event returned, then open the import dialog.
                    if let Some(activator) = self.app_services.window_activator.clone() {
                        activator.bring_to_front();
                    }
                    self.open_import_dialog(sources);
                    changed = true;
                }
            }
        }

        // Delayed drop overlay hide.
        if let Some(due) = self.browse.drop_hide_due {
            consider(due, &mut next_wake);
            if now >= due {
                self.browse.drop_hide_due = None;
                self.browse.drop_over = false;
                self.browse.drop_rejected = false;
                changed = true;
            }
        }

        if let Some(due) = next_wake {
            let remaining = (due - now).max(0.001);
            tx.wake_after(Duration::from_secs_f64(remaining));
        }
        changed
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new(AppSettings::default(), AppServices::default())
    }
}

/// 构建「关于」对话框文本（版本、许可证、第三方组件署名与源码地址）。
pub fn about_text() -> String {
    format!(
        "FrameShelf 版本 {version}\n\
许可证：GPL-2.0-or-later（GNU General Public License v2 或更高版本）\n\
\n\
播放后端与媒体组件：\n\
· libmpv（预编译包来自 shinchiro/mpv-winbuild-cmake）\n\
  源码：https://github.com/mpv-player/mpv\n\
· FFmpeg（GPL-3.0-or-later，组合分发自 libmpv）\n\
  源码：https://github.com/FFmpeg/FFmpeg\n\
  https://github.com/shinchiro/mpv-winbuild-cmake\n\
· MediaInfo（BSD-2-Clause） https://mediaarea.net/MediaInfo\n\
· Rune（MIT） https://github.com/anomalyco/rune\n\
· Skia / skia-safe（BSD-3-Clause） https://skia.org\n\
· rusqlite / SQLite（MIT / Public Domain） https://github.com/rusqlite/rusqlite\n\
· windows-rs（MIT OR Apache-2.0） https://github.com/microsoft/windows-rs\n\
\n\
随发布物提供 THIRD_PARTY_NOTICES.md、licenses/ 与 sources/（mpv/FFmpeg 对应源码包与构建说明）。",
        version = frameshelf_core::version::current_version_text(),
    )
}

impl Drop for AppState {
    fn drop(&mut self) {
        self.stop_metadata_indexing();
        if let Some(cancel) = self.duplicate.as_mut().and_then(|dup| dup.cancel.take()) {
            cancel.cancel();
        }
        // Destroy mpv cores and release file handles before the window/NativeView
        // containers go away.
        self.preview.shutdown_player(None);
        if let Some(duplicate) = self.duplicate.as_mut() {
            duplicate.preview.shutdown_player(None);
        }
        let (left, right) =
            layout::normalize_columns(self.layout.left_ratio, self.layout.right_ratio);
        self.settings.left_column_ratio = left;
        self.settings.right_column_ratio = right;
        self.settings.left_top_ratio = layout::normalize_top(self.layout.left_top_ratio);
        self.settings.right_top_ratio = layout::normalize_top(self.layout.right_top_ratio);
        self.settings.items_per_row = self.browse.items_per_row as i32;
        // 提交最终快照；保存器的 Drop 会等它落盘后再退出。
        self.persist_settings();
    }
}

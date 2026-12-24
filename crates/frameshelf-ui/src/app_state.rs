//! Global UI state for FrameShelf (Rune).
//!
//! `AppState` owns all interface state: library session, folder tree, tag
//! dictionary, browse query/selection, preview, detail, dialogs, progress and
//! the duplicate-videos window. Views only read `&AppState`; handlers call
//! `&mut AppState` methods. Blocking work runs in background tasks and posts
//! closures back through the mailbox (see [`UiMessage`]).

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};
use std::sync::mpsc::{Receiver, SendError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use frameshelf_core::cancel::CancelToken;
use frameshelf_core::models::{
    AppSettings, AppTheme, DuplicateGroup, DuplicateScanResult, FolderSortMode, ImportMode,
    Library, MediaKind, MediaLocationKind, MediaMarker, MediaMetadata, MediaQuery, MediaRecord,
    MediaSortField, Tag, TagGroup, TagMatchMode,
};
use frameshelf_core::rules::folder_tree::FolderNode;
use rune::{Live, LiveText, TextEdit, Tx};

use crate::layout;
use crate::services::{AppServices, LibraryServices, PlaybackController};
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

/// A closure applied on the UI thread after background work completes.
pub type UiAction = Box<dyn FnOnce(&mut AppState) + Send>;

pub enum UiMessage {
    Apply(UiAction),
}

/// Producer half of the UI mailbox. Sending a message also wakes the Rune
/// event loop, so background progress updates are applied and repainted right
/// away instead of waiting for the next input event or timer.
#[derive(Clone)]
pub struct UiPoster {
    tx: Sender<UiMessage>,
    wake: Arc<Mutex<Option<rune::Waker>>>,
}

impl UiPoster {
    pub fn send(&self, message: UiMessage) -> Result<(), SendError<UiMessage>> {
        let result = self.tx.send(message);
        if result.is_ok() {
            let wake = self.wake.lock().ok().and_then(|guard| guard.clone());
            if let Some(wake) = wake {
                wake();
            }
        }
        result
    }
}

pub const SEARCH_DEBOUNCE: f64 = 0.3;
pub const DROP_DELAY: f64 = 0.001;

#[derive(Default)]
pub struct LayoutProbe {
    pub pane_total: Cell<f32>,
    pub column_height: Cell<f32>,
    pub left_avail: Cell<f32>,
    pub right_avail: Cell<f32>,
    pub center_width: Cell<f32>,
    /// Actual laid-out width of the virtual card grid; drives the auto-flow column count.
    pub grid_width: Cell<f32>,
    pub grid_viewport_h: Cell<f32>,
    pub dialog_size: Cell<(f32, f32)>,
    pub window_size: Cell<(f32, f32)>,
    pub duplicate_left_width: Cell<f32>,
    /// Actual rect of the browse tag-filter dropdown button, used to anchor its popup.
    pub tag_filter_rect: Cell<[f32; 4]>,
    /// Actual rect of the browse sort dropdown button, used to anchor its popup.
    pub sort_rect: Cell<[f32; 4]>,
    /// Available image preview area (logical points), used for zoom/pan clamping.
    pub preview_image_size: Cell<(f32, f32)>,
}

#[derive(Default)]
pub struct ScrollProbe {
    pub y: Cell<f64>,
    pub max_y: Cell<f64>,
    pub viewport_h: Cell<f32>,
}

/// Identifies one node in the folder tree.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FolderKey {
    pub location_kind: Option<MediaLocationKind>,
    pub folder: Option<String>,
}

impl FolderKey {
    pub fn all_media() -> Self {
        Self {
            location_kind: None,
            folder: None,
        }
    }

    pub fn referenced_root() -> Self {
        Self {
            location_kind: Some(MediaLocationKind::Referenced),
            folder: None,
        }
    }

    pub fn library(folder: impl Into<String>) -> Self {
        Self {
            location_kind: Some(MediaLocationKind::Library),
            folder: Some(folder.into()),
        }
    }

    pub fn referenced(folder: impl Into<String>) -> Self {
        Self {
            location_kind: Some(MediaLocationKind::Referenced),
            folder: Some(folder.into()),
        }
    }

    pub fn from_node(node: &FolderNode) -> Self {
        match (&node.location_kind, &node.folder) {
            (None, _) => Self::all_media(),
            (Some(kind), None) => Self {
                location_kind: Some(*kind),
                folder: None,
            },
            (Some(kind), Some(folder)) if folder.is_empty() => Self::all_media(),
            (Some(kind), Some(folder)) => Self {
                location_kind: Some(*kind),
                folder: Some(folder.clone()),
            },
        }
    }

    pub fn is_all(&self) -> bool {
        self.location_kind.is_none()
    }

    pub fn is_referenced_root(&self) -> bool {
        self.location_kind == Some(MediaLocationKind::Referenced) && self.folder.is_none()
    }

    pub fn is_library_folder(&self) -> bool {
        self.location_kind == Some(MediaLocationKind::Library)
            && self.folder.as_deref().is_some_and(|f| !f.is_empty())
    }

    pub fn folder_label(&self) -> String {
        if self.is_all() {
            "全部媒体".to_string()
        } else if self.is_referenced_root() {
            "外部引用".to_string()
        } else {
            self.folder.clone().unwrap_or_default()
        }
    }
}

impl Default for FolderKey {
    fn default() -> Self {
        Self::all_media()
    }
}

pub struct FolderTreeState {
    pub roots: Vec<FolderNode>,
    pub selected: FolderKey,
    pub sort_mode: FolderSortMode,
    pub manual_order: Vec<String>,
    pub expanded: HashSet<FolderKey>,
    pub counts: HashMap<FolderKey, i32>,
    pub has_folders: bool,
    pub reveal_request: Option<FolderKey>,
}

impl Default for FolderTreeState {
    fn default() -> Self {
        Self {
            roots: Vec::new(),
            selected: FolderKey::all_media(),
            sort_mode: FolderSortMode::Name,
            manual_order: Vec::new(),
            expanded: HashSet::new(),
            counts: HashMap::new(),
            has_folders: false,
            reveal_request: None,
        }
    }
}

#[derive(Default)]
pub struct CatalogState {
    pub tags: Vec<Tag>,
    pub groups: Vec<TagGroup>,
    pub loaded: bool,
    pub revision: u64,
    pub collapsed_sections: HashSet<i64>,
    pub selected_target_group: Option<i64>,
    pub new_tag_edit: TextEdit,
    pub error_text: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RatingFilter {
    All,
    Unrated,
    AtLeast(i32),
}

impl RatingFilter {
    pub const OPTIONS: [RatingFilter; 7] = [
        RatingFilter::All,
        RatingFilter::Unrated,
        RatingFilter::AtLeast(1),
        RatingFilter::AtLeast(2),
        RatingFilter::AtLeast(3),
        RatingFilter::AtLeast(4),
        RatingFilter::AtLeast(5),
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "不限",
            Self::Unrated => "仅未评分",
            Self::AtLeast(1) => "1 星及以上",
            Self::AtLeast(2) => "2 星及以上",
            Self::AtLeast(3) => "3 星及以上",
            Self::AtLeast(4) => "4 星及以上",
            Self::AtLeast(5) => "5 星及以上",
            _ => "不限",
        }
    }

    pub fn index(self) -> usize {
        Self::OPTIONS
            .iter()
            .position(|option| *option == self)
            .unwrap_or(0)
    }
}

#[derive(Debug, Clone)]
pub struct BrowseItem {
    pub record: MediaRecord,
    pub tags: Vec<Tag>,
    pub metadata: Option<MediaMetadata>,
    pub is_missing: bool,
}

#[derive(Default)]
pub struct SelectionState {
    pub selected: HashSet<i64>,
    pub primary: Option<i64>,
    pub anchor: Option<i64>,
}

impl SelectionState {
    pub fn clear(&mut self) {
        self.selected.clear();
        self.primary = None;
        self.anchor = None;
    }

    pub fn selected_count(&self) -> usize {
        self.selected.len()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollTarget {
    Row(usize),
    Item(i64),
}

pub struct BrowseState {
    pub search_edit: TextEdit,
    pub search_query: String,
    pub search_due: Option<f64>,
    pub sort_field: MediaSortField,
    pub sort_descending: bool,
    pub sort_popup_open: bool,
    pub tag_filter_open: bool,
    pub rating_filter: RatingFilter,
    pub tag_match: TagMatchMode,
    pub checked_tag_ids: BTreeMap<i64, ()>,
    pub random_seed: i32,
    pub items: Vec<BrowseItem>,
    pub selection: SelectionState,
    pub items_per_row: usize,
    pub is_loading: bool,
    pub generation: u64,
    pub error_text: Option<String>,
    pub drop_over: bool,
    pub drop_rejected: bool,
    pub drop_hide_due: Option<f64>,
    pub visible_rows: std::ops::Range<usize>,
    pub pending_scroll: Option<ScrollTarget>,
    /// 切换文件夹后，下一帧把浏览网格滚回顶部。
    pub pending_scroll_to_top: bool,
    pub pending_select_after_reload: Option<i64>,
    pub pending_drop_sources: Vec<String>,
    pub drop_due_at: Option<f64>,
    pub metadata_due: Option<f64>,
    pub metadata_generation: u64,
    pub metadata_loading: Option<i64>,
    /// 当前详情面板读取媒体信息失败时的提示（媒体 id 与文本）。
    pub metadata_error: Option<(i64, String)>,
    /// 详情面板正在进行的元数据读取的取消令牌；切换选择时取消上一个任务。
    pub metadata_cancel: Option<CancelToken>,
    /// 用户每次改动选择都会递增；后台查询返回时据此判断是否恢复请求时的选择集。
    pub selection_revision: u64,
    /// Accumulated precise (trackpad) wheel delta for one-row-per-notch scrolling.
    pub wheel_accum: f32,
}

impl Default for BrowseState {
    fn default() -> Self {
        Self {
            search_edit: TextEdit::default(),
            search_query: String::new(),
            search_due: None,
            sort_field: MediaSortField::FileName,
            sort_descending: false,
            sort_popup_open: false,
            tag_filter_open: false,
            rating_filter: RatingFilter::All,
            tag_match: TagMatchMode::All,
            checked_tag_ids: BTreeMap::new(),
            random_seed: 1,
            items: Vec::new(),
            selection: SelectionState::default(),
            items_per_row: layout::DEFAULT_ITEMS_PER_ROW,
            is_loading: false,
            generation: 0,
            error_text: None,
            drop_over: false,
            drop_rejected: false,
            drop_hide_due: None,
            visible_rows: 0..0,
            pending_scroll: None,
            pending_scroll_to_top: false,
            pending_select_after_reload: None,
            pending_drop_sources: Vec::new(),
            drop_due_at: None,
            metadata_due: None,
            metadata_generation: 0,
            metadata_loading: None,
            metadata_error: None,
            metadata_cancel: None,
            selection_revision: 0,
            wheel_accum: 0.0,
        }
    }
}

/// Playback state of an animated image (GIF / APNG).
pub struct AnimationPlayback {
    pub frames: Vec<rune::Pixels>,
    pub durations_ms: Vec<u32>,
    pub cycle_ms: u64,
    /// Total play count (`None` = infinite).
    pub play_count: Option<u32>,
    pub frame_index: usize,
    pub is_playing: bool,
    pub finished: bool,
    pub elapsed_ms: f64,
    pub started_at: Option<f64>,
}

impl AnimationPlayback {
    pub fn new(
        frames: Vec<rune::Pixels>,
        durations_ms: Vec<u32>,
        cycle_ms: u64,
        play_count: Option<u32>,
    ) -> Self {
        Self {
            frames,
            durations_ms,
            cycle_ms: cycle_ms.max(1),
            play_count,
            frame_index: 0,
            is_playing: true,
            finished: false,
            elapsed_ms: 0.0,
            started_at: None,
        }
    }

    pub fn current_pixels(&self) -> Option<&rune::Pixels> {
        self.frames
            .get(self.frame_index.min(self.frames.len().saturating_sub(1)))
    }

    fn elapsed_at(&self, now: f64) -> f64 {
        let running = self
            .started_at
            .map(|started| (now - started).max(0.0) * 1000.0)
            .unwrap_or(0.0);
        self.elapsed_ms + running
    }

    fn frame_for_elapsed(&self, elapsed: f64) -> Option<usize> {
        if let Some(play_count) = self.play_count {
            let total = self.cycle_ms.saturating_mul(u64::from(play_count.max(1)));
            if elapsed >= total as f64 {
                return None;
            }
        }
        let local = elapsed % self.cycle_ms as f64;
        let mut acc = 0.0f64;
        for (index, duration) in self.durations_ms.iter().enumerate() {
            acc += f64::from(*duration);
            if local < acc {
                return Some(index);
            }
        }
        Some(self.frames.len().saturating_sub(1))
    }

    /// Advance to the frame due at `now`; returns whether the visible frame
    /// changed and the next wake delay in milliseconds.
    pub fn tick(&mut self, now: f64) -> (bool, Option<f64>) {
        if !self.is_playing || self.frames.is_empty() {
            return (false, None);
        }
        if self.started_at.is_none() {
            self.started_at = Some(now);
        }
        let elapsed = self.elapsed_at(now);
        match self.frame_for_elapsed(elapsed) {
            Some(index) => {
                let changed = index != self.frame_index;
                self.frame_index = index;
                let elapsed_in_frame = elapsed % self.cycle_ms as f64;
                let mut acc = 0.0f64;
                let mut remaining = 100.0f64;
                for (i, duration) in self.durations_ms.iter().enumerate() {
                    let next = acc + f64::from(*duration);
                    if elapsed_in_frame < next || i == self.durations_ms.len() - 1 {
                        remaining = (next - elapsed_in_frame).max(5.0);
                        break;
                    }
                    acc = next;
                }
                (changed, Some(remaining.min(1000.0)))
            }
            None => {
                // Finite play count reached: stop on the last frame.
                let changed = self.frame_index != self.frames.len().saturating_sub(1);
                self.frame_index = self.frames.len().saturating_sub(1);
                self.elapsed_ms = 0.0;
                self.started_at = None;
                self.is_playing = false;
                self.finished = true;
                (changed, None)
            }
        }
    }

    /// Pause or resume. `now` is the last poll clock value.
    pub fn toggle(&mut self, now: f64) {
        if self.is_playing {
            self.elapsed_ms = self.elapsed_at(now);
            self.started_at = None;
            self.is_playing = false;
        } else {
            if self.finished {
                self.finished = false;
                self.elapsed_ms = 0.0;
                self.frame_index = 0;
            }
            self.started_at = None;
            self.is_playing = true;
        }
    }
}

/// 把只能在 UI 线程上释放的 `NativeView` 交给后台销毁流程带回 UI 线程。
///
/// `rune::NativeView` 不是 `Send`；这里只做所有权转移（创建与释放都在 UI 线程），
/// 用来在 mpv 销毁期间保住容器槽位。
#[allow(dead_code)]
struct SendNativeView(rune::NativeView);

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
                        drop(native_view);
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
                drop(native_view);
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

#[derive(Debug, Clone, PartialEq)]
pub struct StatusProgress {
    pub text: String,
    pub completed: i32,
    pub total: i32,
    pub is_indeterminate: bool,
}

impl StatusProgress {
    pub fn determined(text: impl Into<String>, completed: i32, total: i32) -> Self {
        Self {
            text: text.into(),
            completed,
            total,
            is_indeterminate: false,
        }
    }

    pub fn indeterminate(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            completed: 0,
            total: 0,
            is_indeterminate: true,
        }
    }

    pub fn percent(&self) -> f64 {
        if self.is_indeterminate || self.total <= 0 {
            0.0
        } else {
            (f64::from(self.completed) * 100.0 / f64::from(self.total)).clamp(0.0, 100.0)
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct MetadataIndexUi {
    pub scope: Option<(MediaLocationKind, String)>,
    pub text: String,
    pub completed: i32,
    pub total: i32,
}

impl MetadataIndexUi {
    pub fn percent(&self) -> f64 {
        if self.total <= 0 {
            0.0
        } else {
            (f64::from(self.completed) * 100.0 / f64::from(self.total)).clamp(0.0, 100.0)
        }
    }

    pub fn clear(&mut self) {
        self.scope = None;
        self.text.clear();
        self.completed = 0;
        self.total = 0;
    }
}

#[derive(Default)]
pub struct ProgressState {
    pub operation: Option<StatusProgress>,
    pub metadata_index: MetadataIndexUi,
}

impl ProgressState {
    pub fn active_status(&self) -> Option<StatusProgress> {
        if let Some(operation) = &self.operation {
            return Some(operation.clone());
        }
        if !self.metadata_index.text.is_empty() {
            return Some(StatusProgress {
                text: self.metadata_index.text.clone(),
                completed: self.metadata_index.completed,
                total: self.metadata_index.total,
                is_indeterminate: self.metadata_index.total <= 0,
            });
        }
        None
    }
}

pub struct LibraryState {
    pub services: Option<Arc<LibraryServices>>,
    pub display_name: String,
    pub is_busy: bool,
    pub status_text: String,
    pub error_text: Option<String>,
    pub total_media_count: usize,
    pub rating_note: String,
    pub generation: u64,
}

/// 进行中的文件操作（移动、重命名、删除、导入、封面写入、资源库重建）计数器。
///
/// 后台任务持有 [`FileOpGuard`]，任务结束（含 panic）时自动减一。退出进程、安装更新与
/// 关闭窗口前必须确认计数为 0，否则会留下“文件已移动、记录未更新”之类的状态。
#[derive(Clone, Default)]
pub struct FileOpTracker {
    active: Arc<AtomicUsize>,
}

impl FileOpTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// 登记一次文件操作；返回的守卫必须随任务一起移动到后台线程。
    pub fn begin(&self) -> FileOpGuard {
        self.active.fetch_add(1, AtomicOrdering::SeqCst);
        FileOpGuard {
            active: Arc::clone(&self.active),
        }
    }

    /// 当前进行中的文件操作数量。
    pub fn active(&self) -> usize {
        self.active.load(AtomicOrdering::SeqCst)
    }
}

/// 一次进行中的文件操作；丢弃时计数减一。
pub struct FileOpGuard {
    active: Arc<AtomicUsize>,
}

impl Drop for FileOpGuard {
    fn drop(&mut self) {
        self.active.fetch_sub(1, AtomicOrdering::SeqCst);
    }
}

impl Default for LibraryState {
    fn default() -> Self {
        Self {
            services: None,
            display_name: String::new(),
            is_busy: false,
            status_text: "就绪".to_string(),
            error_text: None,
            total_media_count: 0,
            rating_note: String::new(),
            generation: 0,
        }
    }
}

impl LibraryState {
    pub fn has_library(&self) -> bool {
        self.services.is_some()
    }

    pub fn library(&self) -> Option<&Library> {
        self.services.as_ref().map(|services| &services.library)
    }

    pub fn window_title(&self) -> String {
        "FrameShelf".to_string()
    }
}

// ── Dialog state ────────────────────────────────────────────────────────────

pub struct NewLibraryDialogState {
    pub folder_path: String,
    pub folder_edit: TextEdit,
    pub name_edit: TextEdit,
    pub error_text: Option<String>,
    pub last_suggested_name: String,
}

pub struct ImportDialogState {
    pub sources: Vec<String>,
    pub selected_source: Option<usize>,
    pub target_folder: Option<String>,
    pub candidate_count: usize,
    pub candidate_size: i64,
    pub candidate_text: String,
    pub is_enumerating: bool,
    pub mode: ImportMode,
    pub ran_mode: Option<ImportMode>,
    pub is_running: bool,
    pub summary_text: String,
    pub progress_text: String,
    pub progress_value: f64,
    pub current_file_text: String,
    pub has_errors: bool,
    pub errors: Vec<String>,
    pub was_started: bool,
    pub cancel: Option<CancelToken>,
}

impl ImportDialogState {
    pub fn new(sources: Vec<String>, target_folder: Option<String>) -> Self {
        Self {
            sources,
            selected_source: None,
            target_folder,
            candidate_count: 0,
            candidate_size: 0,
            candidate_text: "正在统计…".to_string(),
            is_enumerating: false,
            mode: ImportMode::Copy,
            ran_mode: None,
            is_running: false,
            summary_text: String::new(),
            progress_text: String::new(),
            progress_value: 0.0,
            current_file_text: String::new(),
            has_errors: false,
            errors: Vec::new(),
            was_started: false,
            cancel: None,
        }
    }

    pub fn display_mode(&self) -> ImportMode {
        self.ran_mode.unwrap_or(self.mode)
    }

    pub fn mode_verb(mode: ImportMode) -> &'static str {
        match mode {
            ImportMode::Copy => "复制",
            ImportMode::Move => "剪切",
            ImportMode::Reference => "登记引用",
        }
    }

    /// Legacy `ModeBanner`: explains what the currently selected mode will do.
    pub fn mode_banner(&self) -> &'static str {
        match self.mode {
            ImportMode::Move => "本次导入：剪切到资源库，原文件会从原位置移走，无法撤销。",
            ImportMode::Reference => "本次导入：仅登记外部引用，文件保留在原位置。",
            ImportMode::Copy => "本次导入：复制到资源库，原文件保留在原位置。",
        }
    }

    /// Legacy `TargetSummary`: target folder description for the selected mode.
    pub fn target_summary(&self) -> String {
        if self.mode == ImportMode::Reference {
            return "文件保留在原位置，仅登记引用。".to_string();
        }
        let target = match self.target_folder.as_deref().filter(|f| !f.is_empty()) {
            Some(folder) => format!("资源库根目录\\{folder}"),
            None => "资源库根目录".to_string(),
        };
        if self.mode == ImportMode::Move {
            format!("目标文件夹：{target}。原文件会从原位置移走。")
        } else {
            format!("目标文件夹：{target}")
        }
    }

    pub fn progress_percent(&self) -> f64 {
        self.progress_value.clamp(0.0, 100.0)
    }
}

pub struct MoveToDialogState {
    pub roots: Vec<FolderNode>,
    pub expanded: HashSet<FolderKey>,
    pub selected: Option<FolderKey>,
    pub media_ids: Vec<i64>,
    pub error_text: Option<String>,
    /// Set when the dialog opens; the poll hook scrolls the initial source
    /// folder row into view once.
    pub scroll_pending: bool,
}

pub struct TagPickerDialogState {
    pub media_ids: Vec<i64>,
    pub search_edit: TextEdit,
    pub show_assigned: bool,
    pub collapsed_sections: HashSet<i64>,
    pub checked_new: HashSet<i64>,
    pub error_text: Option<String>,
}

pub enum TextPromptPurpose {
    NewFolder { parent: Option<String> },
    RenameFolder { folder: String },
    RenameMedia { media_ids: Vec<i64> },
    RenameTag { tag_id: i64 },
    NewTagGroup,
    RenameTagGroup { group_id: i64 },
    AddMarker { media_id: i64, position_ms: i64 },
    EditMarker { marker_id: i64, media_id: i64 },
}

pub struct TextPromptDialogState {
    pub title: String,
    pub label: String,
    pub edit: TextEdit,
    pub error_text: Option<String>,
    pub purpose: TextPromptPurpose,
}

pub struct RatingNoteDialogState {
    pub edit: TextEdit,
}

pub enum MessageAction {
    None,
    DeleteFolder {
        folder: String,
        count: usize,
    },
    RemoveMedia {
        ids: Vec<i64>,
    },
    ConfirmCutImport,
    DeleteTag {
        tag_id: i64,
        name: String,
        count: i32,
    },
    DeleteTagGroup {
        group_id: i64,
        name: String,
    },
    /// 用户确认丢弃损坏的资源库数据并重建。
    RecreateCorruptLibrary {
        root_path: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageKind {
    Confirm,
    Error,
    Info,
}

/// 普通消息弹窗上的附加操作按钮。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageExtraAction {
    CheckUpdate,
}

pub struct MessageState {
    pub kind: MessageKind,
    pub title: String,
    pub message: String,
    pub confirm_label: String,
    pub action: MessageAction,
    pub extra_action: Option<MessageExtraAction>,
}

#[allow(clippy::large_enum_variant)]
pub enum DialogState {
    NewLibrary(NewLibraryDialogState),
    Import(ImportDialogState),
    MoveTo(MoveToDialogState),
    TagPicker(TagPickerDialogState),
    TextPrompt(TextPromptDialogState),
    RatingNote(RatingNoteDialogState),
    Update(UpdateDialogState),
}

impl DialogState {
    pub fn key(&self) -> &'static str {
        match self {
            Self::NewLibrary(_) => "dialog-new-library",
            Self::Import(_) => "dialog-import",
            Self::MoveTo(_) => "dialog-move-to",
            Self::TagPicker(_) => "dialog-tag-picker",
            Self::TextPrompt(_) => "dialog-text-prompt",
            Self::RatingNote(_) => "dialog-rating-note",
            Self::Update(_) => "dialog-update",
        }
    }

    pub fn title(&self) -> &str {
        match self {
            Self::NewLibrary(_) => "新建资源库",
            Self::Import(_) => "导入媒体",
            Self::MoveTo(_) => "移动到",
            Self::TagPicker(_) => "添加标签",
            Self::TextPrompt(state) => &state.title,
            Self::RatingNote(_) => "评分备注",
            Self::Update(_) => "检查更新",
        }
    }

    pub fn allows_close(&self) -> bool {
        match self {
            Self::Import(state) => !state.is_running,
            Self::Update(state) => state.allows_close(),
            _ => true,
        }
    }
}

pub struct DuplicateGroupState {
    pub group: DuplicateGroup,
    pub is_expanded: bool,
}

/// 查重结果列表里的一行：分组标题，或已展开分组中的一个成员。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuplicateRow {
    Group(usize),
    Item { group: usize, item: usize },
}

pub struct DuplicateWindowState {
    pub is_open: bool,
    pub scope_folder: String,
    pub include_subfolders: bool,
    pub compare_thumbnails: bool,
    pub tolerance_ms: i64,
    pub picture_tolerance_percent: i32,
    pub is_scanning: bool,
    pub scan_text: String,
    pub scan_percent: f64,
    pub cancel: Option<CancelToken>,
    pub result: Option<DuplicateScanResult>,
    pub groups: Vec<DuplicateGroupState>,
    /// 分组与展开状态展平后的行列表，供虚拟列表按行号构建元素。
    /// 每次改动 `groups` 或展开状态之后都必须调用 [`DuplicateWindowState::refresh_rows`]。
    pub rows: Vec<DuplicateRow>,
    /// 虚拟列表最近一次报告的可见行范围；窗口尚未报告时为空。
    pub visible_rows: std::ops::Range<usize>,
    pub manual: frameshelf_core::services::duplicate_scan::ManualGroups,
    pub checked: HashMap<i64, bool>,
    pub selected_ids: HashSet<i64>,
    pub selection_anchor: Option<i64>,
    pub current_item: Option<i64>,
    pub preview: PreviewState,
    pub preview_ratio: f64,
    pub scan_error: Option<String>,
    pub scan_cancelled: bool,
    pub pending_remove_ids: Vec<i64>,
    pub pending_reveal_id: Option<i64>,
    /// Decoded thumbnails owned by the duplicate window. Kept separate from
    /// the main browse cache so bulk loading duplicate results cannot evict
    /// covers that are already displayed in the main window.
    pub thumbs: ThumbStore,
}

#[derive(Clone)]
pub struct LayoutState {
    pub left_ratio: f64,
    pub right_ratio: f64,
    pub left_top_ratio: f64,
    pub right_top_ratio: f64,
    pub work_area: (f32, f32),
    /// 主窗口当前外框在逻辑桌面坐标中的 `(x, y, width, height)`。
    pub main_window_rect: Option<(f32, f32, f32, f32)>,
}

pub struct DuplicateWindowHandleSlot {
    pub handle: Option<rune::WindowHandle>,
}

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
    /// 进行中的文件操作计数（退出/安装更新/关窗前必须为 0）。
    pub file_ops: FileOpTracker,
}

#[derive(Default)]
pub struct DuplicateCounters {
    pub scans_started: u64,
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
        if let Some(((ox, oy), (ow, oh))) = placement.work_area {
            self.layout.work_area = ((ow as f64 / scale) as f32, (oh as f64 / scale) as f32);
            let _ = ox;
            let _ = oy;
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
                if !sources.is_empty() && self.has_library() {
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

/// Keep `PathBuf` import used by helper modules under `cfg(test)` etc.
#[allow(dead_code)]
pub(crate) fn _path_buf_marker() -> PathBuf {
    PathBuf::new()
}

#[allow(dead_code)]
pub(crate) fn _keep_types(_: MediaKind, _: MediaQuery, _: TagGroup, _: Tag) {}

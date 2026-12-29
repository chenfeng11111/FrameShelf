use crate::layout;
use frameshelf_core::cancel::CancelToken;
use frameshelf_core::models::{
    FolderSortMode, MediaLocationKind, MediaMetadata, MediaRecord, MediaSortField, Tag, TagGroup,
    TagMatchMode,
};
use frameshelf_core::rules::folder_tree::FolderNode;
use rune::TextEdit;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

/// 基于当前时间生成随机排序种子（纳秒精度，并做位混合避免低位规律性）。
pub(crate) fn time_seed() -> i32 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0);
    let mut mix = nanos ^ (nanos >> 32);
    mix = (mix ^ (mix >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    mix = (mix ^ (mix >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (mix ^ (mix >> 31)) as i32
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
    /// 虚拟网格报告的可见项索引范围（已由网格行范围展开到项索引）。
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
            random_seed: super::browse_state::time_seed(),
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

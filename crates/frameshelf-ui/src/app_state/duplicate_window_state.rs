use crate::thumbs::ThumbStore;
use frameshelf_core::cancel::CancelToken;
use frameshelf_core::models::{DuplicateGroup, DuplicateScanResult};
use std::collections::{HashMap, HashSet};

use super::preview_state::PreviewState;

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

#[derive(Default)]
pub struct DuplicateCounters {
    pub scans_started: u64,
}

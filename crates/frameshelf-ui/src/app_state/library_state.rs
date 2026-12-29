use crate::services::LibraryServices;
use frameshelf_core::models::{Library, MediaLocationKind};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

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

use crate::models::{DuplicateScanProgress, DuplicateScanStage};

/// 调用可选的进度回调。
pub(super) fn report_progress(
    progress: Option<&dyn Fn(DuplicateScanProgress)>,
    stage: DuplicateScanStage,
    completed: usize,
    total: usize,
) {
    if let Some(report) = progress {
        report(DuplicateScanProgress::new(
            stage,
            completed as i32,
            total as i32,
        ));
    }
}

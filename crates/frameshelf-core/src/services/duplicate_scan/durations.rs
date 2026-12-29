use std::thread;
use std::time::Duration;

use crate::cancel::CancelToken;
use crate::error::Result;
use crate::models::{DuplicateScanProgress, DuplicateScanStage, Library, MediaQuery};
use crate::services::metadata::ensure_video_metadata;
use crate::services::playback::MediaPlaybackCoordinator;
use crate::traits::{LibraryBackend, MetadataReader};

use super::progress::report_progress;

/// 每次数据库往返所获取的视频数量。
const BATCH_SIZE: i64 = 24;

/// 两个文件之间的停顿，好让其他读取方仍能分到自己的磁盘份额。
const PAUSE_BETWEEN_FILES: Duration = Duration::from_millis(10);

/// 读取 `scope` 中从未分析过的视频时长。游标按媒体 id 前进，因此在同一次运行中，
/// 不得不留到之后处理的文件不会被再次读取，也永远不会遮挡它后面的记录。
pub(super) fn measure_missing_durations(
    library: &Library,
    store: &dyn LibraryBackend,
    scope: &MediaQuery,
    reader: &dyn MetadataReader,
    playback: Option<&MediaPlaybackCoordinator>,
    progress: Option<&dyn Fn(DuplicateScanProgress)>,
    cancel: &CancelToken,
) -> Result<()> {
    let total = store.count_videos_without_metadata(scope)?;

    if total == 0 {
        return Ok(());
    }

    report_progress(progress, DuplicateScanStage::MeasuringDurations, 0, total);

    let mut completed = 0usize;
    let mut cursor = 0i64;

    loop {
        cancel.check()?;

        let batch = store.query_videos_without_metadata(scope, cursor, BATCH_SIZE)?;
        let Some(last) = batch.last() else {
            break;
        };
        cursor = last.id;

        for record in batch {
            cancel.check()?;

            ensure_video_metadata(&record, library, store, reader, cancel, playback)?;

            completed += 1;
            report_progress(
                progress,
                DuplicateScanStage::MeasuringDurations,
                completed,
                total.max(completed),
            );

            // 同步睡眠不能像旧版 Task.Delay 那样在等待期间立即响应取消，因此醒来后再检查一次。
            thread::sleep(PAUSE_BETWEEN_FILES);
            cancel.check()?;
        }
    }

    Ok(())
}

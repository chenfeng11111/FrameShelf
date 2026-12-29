use crate::cancel::CancelToken;
use crate::error::Result;
use crate::models::{DuplicateScanProgress, DuplicateScanStage, Library, VideoDurationEntry};
use crate::traits::{ThumbnailFingerprinter, ThumbnailProvider};

use super::progress::report_progress;

/// 对候选视频的缩略图计算哈希，以便比较它们的画面。
///
/// 所用缩略图就是浏览区显示（并缓存在资源库内）的那一张，因此用户已经看过的视频只需解码；
/// 从未显示过的视频会向 [`ThumbnailProvider`] 请求，它可能先生成缩略图。没有缩略图的视频
/// 哈希保持为 `None`，并被记为「画面未知」，而不会让扫描失败。
pub(super) fn compare_thumbnails(
    library: &Library,
    candidates: &mut [&mut VideoDurationEntry],
    enabled: bool,
    thumbnails: &dyn ThumbnailProvider,
    fingerprinter: &dyn ThumbnailFingerprinter,
    progress: Option<&dyn Fn(DuplicateScanProgress)>,
    cancel: &CancelToken,
) -> Result<(i32, i32)> {
    if !enabled || candidates.is_empty() {
        return Ok((0, 0));
    }

    let total = candidates.len();
    report_progress(progress, DuplicateScanStage::ComparingThumbnails, 0, total);

    let mut hashed = 0i32;
    let mut missing = 0i32;

    for (index, entry) in candidates.iter_mut().enumerate() {
        cancel.check()?;

        let path = thumbnails.thumbnail_path(library, &entry.record, cancel);
        // 旧版里缩略图服务收到取消会抛 OperationCanceledException 并被重新抛出；
        // Rust 的 trait 只返回 Option，因此在这里主动检查，避免把取消误记成缺失缩略图。
        cancel.check()?;

        let fingerprint = path
            .as_deref()
            .filter(|path| !path.to_string_lossy().trim().is_empty())
            .and_then(|path| fingerprinter.fingerprint(path));

        match fingerprint {
            Some(hash) => {
                entry.visual_hash = Some(hash);
                hashed += 1;
            }
            None => missing += 1,
        }

        report_progress(
            progress,
            DuplicateScanStage::ComparingThumbnails,
            index + 1,
            total,
        );
    }

    Ok((hashed, missing))
}

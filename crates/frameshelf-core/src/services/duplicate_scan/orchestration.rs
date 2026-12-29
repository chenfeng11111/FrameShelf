use crate::cancel::CancelToken;
use crate::error::Result;
use crate::models::{
    DuplicateScanOptions, DuplicateScanProgress, DuplicateScanResult, DuplicateScanStage, Library,
    MediaQuery,
};
use crate::rules::duplicate_grouping::{
    max_tolerance_ms, pictures_that_could_be_comparable, regroup_with_picture_tolerance,
    resolve_picture_tolerance,
};
use crate::services::playback::MediaPlaybackCoordinator;
use crate::traits::{LibraryBackend, MetadataReader, ThumbnailFingerprinter, ThumbnailProvider};

use super::durations::measure_missing_durations;
use super::fingerprints::compare_thumbnails;
use super::progress::report_progress;

/// 按视频时长比较 `scope` 中的视频，并返回疑似重复的分组。
///
/// 四步流程：
///
/// 1. 逐个读取 `scope` 中从未分析过的视频时长并存入资源库；全部采集完成后才开始比对；
/// 2. 查询范围内每个视频的已存时长，过滤掉磁盘上已缺失的文件与没有可用时长的视频；
/// 3. 对可能进入分组的候选视频计算缩略图指纹（除非关闭 `compare_thumbnails`）；
/// 4. 做时长分组与画面二级分组。
///
/// 所有失败都会在结果中报告而不会抛出异常，因此即使某个文件夹中含有损坏的视频，那些能够
/// 读取的视频仍会得到分组结果。取消时返回 [`crate::Error::Cancelled`]，已测量的内容保留在资源库中。
///
/// `scope` 决定要比较的文件夹以及是否包含子文件夹；`options` 提供容差与是否比对画面。
#[allow(clippy::too_many_arguments)]
pub fn scan(
    library: &Library,
    store: &dyn LibraryBackend,
    scope: &MediaQuery,
    options: &DuplicateScanOptions,
    thumbnails: &dyn ThumbnailProvider,
    fingerprinter: &dyn ThumbnailFingerprinter,
    reader: &dyn MetadataReader,
    playback: Option<&MediaPlaybackCoordinator>,
    progress: Option<&dyn Fn(DuplicateScanProgress)>,
    cancel: &CancelToken,
) -> Result<DuplicateScanResult> {
    cancel.check()?;

    measure_missing_durations(library, store, scope, reader, playback, progress, cancel)?;
    // 旧版在后续的数据库查询开始时也会检查取消令牌；采集完所有时长后先检查一次，
    // 避免在取消后仍返回一轮完整结果。
    cancel.check()?;

    let entries = store.query_video_durations(scope)?;
    let video_count = entries.len();
    let mut comparable = Vec::with_capacity(entries.len());
    let mut missing = 0usize;

    for entry in entries {
        cancel.check()?;

        if !crate::services::path_guard::resolve_record_path(library, &entry.record)
            .is_some_and(|path| path.is_file())
        {
            missing += 1;
            continue;
        }

        // 没有时长的视频（从未分析过，或分析后没有得到可用结果）无法参与比较；
        // 它会被记为不可读，而不是悄悄消失。
        if entry.duration_ms > 0 {
            comparable.push(entry);
        }
    }

    let compared_count = comparable.len();
    let unreadable_count = video_count - missing - compared_count;

    // 长度与其他任何视频都不同的视频永远不可能进入某个分组，因此它根本不需要画面；
    // 这样可避免长度各异的文件夹生成缩略图。
    let mut could_be_compared =
        pictures_that_could_be_comparable(&mut comparable, max_tolerance_ms());

    let (fingerprinted, fingerprint_missing) = compare_thumbnails(
        library,
        &mut could_be_compared,
        options.compare_thumbnails,
        thumbnails,
        fingerprinter,
        progress,
        cancel,
    )?;
    drop(could_be_compared);
    cancel.check()?;

    // 此时所有时长都已确定，所有可用的缩略图都已计算哈希：分组是纯内存操作，
    // 因此界面可以一直显示进度直到完成。
    report_progress(progress, DuplicateScanStage::Grouping, 0, 0);

    let picture_tolerance_percent =
        resolve_picture_tolerance(options.picture_tolerance_percent).percent;
    let (groups, candidates) = regroup_with_picture_tolerance(
        &comparable,
        options.tolerance_ms,
        options.compare_thumbnails,
        picture_tolerance_percent,
    );

    Ok(DuplicateScanResult {
        groups,
        candidates,
        video_count: video_count as i32,
        compared_count: compared_count as i32,
        unreadable_count: unreadable_count as i32,
        missing_count: missing as i32,
        fingerprinted_count: fingerprinted,
        fingerprint_missing_count: fingerprint_missing,
        compared_thumbnails: options.compare_thumbnails,
        tolerance_ms: options.tolerance_ms,
        picture_tolerance_percent,
        include_subfolders: options.include_subfolders,
    })
}

//! 基于时长的查重扫描与手动分组规则。
//!
//! 对应旧版 `Services/DuplicateScanService.cs`（以及 `IDuplicateScanService.cs`），并把
//! `ViewModels/DuplicateVideosDialogViewModel.cs` 中与界面无关的手动分组规则下沉为纯逻辑。
//!
//! 查重先补齐范围内从未分析过的视频时长，再读取候选视频的缩略图指纹，最后做时长与画面两级
//! 分组。所有失败都会在结果中报告而不会让扫描失败：损坏的视频不影响其他视频的分组；取消时
//! 已测量的内容会保留在资源库中，并返回 [`crate::Error::Cancelled`]。
//!
//! 服务是同步阻塞 API：取消通过 [`CancelToken`] 轮询，进度通过回调报告。

use std::collections::{HashMap, HashSet};
use std::thread;
use std::time::Duration;

use crate::cancel::CancelToken;
use crate::error::Result;
use crate::models::{
    DuplicateCandidate, DuplicateGroup, DuplicateGroupVisualKind, DuplicateScanOptions,
    DuplicateScanProgress, DuplicateScanResult, DuplicateScanStage, Library, MediaQuery,
    VideoDurationEntry,
};
use crate::rules::duplicate_scan::{
    default_picture_tolerance_percent, max_tolerance_ms, pick_suggested_keep,
    pictures_that_could_be_comparable, regroup_with_picture_tolerance, resolve_picture_tolerance,
};
use crate::rules::thumbnail_fingerprint;
use crate::services::metadata::ensure_video_metadata;
use crate::services::playback::MediaPlaybackCoordinator;
use crate::traits::{LibraryBackend, MetadataReader, ThumbnailFingerprinter, ThumbnailProvider};

/// 每次数据库往返所获取的视频数量。
const BATCH_SIZE: i64 = 24;

/// 两个文件之间的停顿，好让其他读取方仍能分到自己的磁盘份额。
const PAUSE_BETWEEN_FILES: Duration = Duration::from_millis(10);

/// 手动分组中表示「尚未选择保留项」的 `keep_id`。
const NO_KEEP_ID: i64 = 0;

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

/// 读取 `scope` 中从未分析过的视频时长。游标按媒体 id 前进，因此在同一次运行中，
/// 不得不留到之后处理的文件不会被再次读取，也永远不会遮挡它后面的记录。
fn measure_missing_durations(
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

/// 对候选视频的缩略图计算哈希，以便比较它们的画面。
///
/// 所用缩略图就是浏览区显示（并缓存在资源库内）的那一张，因此用户已经看过的视频只需解码；
/// 从未显示过的视频会向 [`ThumbnailProvider`] 请求，它可能先生成缩略图。没有缩略图的视频
/// 哈希保持为 `None`，并被记为「画面未知」，而不会让扫描失败。
fn compare_thumbnails(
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

/// 调用可选的进度回调。
fn report_progress(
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

/// 一个手动合并的分组。
///
/// 对应旧版 `DuplicateVideosDialogViewModel.ManualGroup`：按媒体 id 保存，以便在重新查重后
/// 仍然存在。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ManualGroup {
    /// 组内成员的媒体 id，按加入顺序保存；应用时按提交去重并重新排序。
    pub media_ids: Vec<i64>,
    /// 要保留的副本 id；0 表示「尚未选择」，重建分组时会给出建议。
    pub keep_id: i64,
}

/// 用户手动合并的分组；在取消合并之前，它们优先于自动分组。
///
/// 这是纯数据结构，对应旧版 `DuplicateVideosDialogViewModel` 中与界面无关的手动分组规则：
/// 合并所选、设为保留、取消合并，以及把手动分组应用到自动分组结果上。调整容差或重新扫描后
/// 手动组仍保留，并按组内最短时长重新定位。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ManualGroups {
    groups: Vec<ManualGroup>,
}

impl ManualGroups {
    /// 创建空的手动分组集合。
    pub fn new() -> Self {
        Self::default()
    }

    /// 是否没有任何手动分组。
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    /// 手动分组的数量。
    pub fn len(&self) -> usize {
        self.groups.len()
    }

    /// 只读访问当前手动分组。
    pub fn groups(&self) -> &[ManualGroup] {
        &self.groups
    }

    /// 返回包含给定媒体 id 的手动分组。
    pub fn group_for(&self, media_id: i64) -> Option<&ManualGroup> {
        self.groups
            .iter()
            .find(|group| group.media_ids.contains(&media_id))
    }

    /// 把选中的媒体合并成一个手动分组，不考虑它们的时长。
    ///
    /// 选中不足两项时不做任何事并返回 `false`。选中的 id 会从其他手动分组中移除；成员少于
    /// 两个的分组会随之消失。若选中的项原本全部属于同一个手动分组（例如对同一个分组再次合并
    /// 或选择其中的一部分），且该分组此前选定的保留项仍在这次选中的 id 中，则保留该选择；
    /// 否则保留项清为「尚未选择」，由重建分组时给出建议。成功合并返回 `true`。
    pub fn merge_selected(&mut self, selected_ids: &[i64]) -> bool {
        if selected_ids.len() < 2 {
            return false;
        }

        let mut ids = Vec::with_capacity(selected_ids.len());
        for &id in selected_ids {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }

        // 扩展现有的手动分组时，保留用户此前在该分组中已选定的副本。
        let existing_index = self
            .groups
            .iter()
            .position(|group| ids.iter().all(|id| group.media_ids.contains(id)));
        let previous_keep = existing_index.map(|index| self.groups[index].keep_id);

        let mut retained = Vec::with_capacity(self.groups.len());
        let mut target_index = None;

        for (index, mut group) in std::mem::take(&mut self.groups).into_iter().enumerate() {
            group.media_ids.retain(|id| !ids.contains(id));

            if group.media_ids.len() < 2 {
                continue;
            }

            if Some(index) == existing_index {
                target_index = Some(retained.len());
            }

            retained.push(group);
        }

        self.groups = retained;

        let target_index = match target_index {
            Some(index) => index,
            None => {
                self.groups.push(ManualGroup::default());
                self.groups.len() - 1
            }
        };

        let target = &mut self.groups[target_index];

        for &id in &ids {
            if !target.media_ids.contains(&id) {
                target.media_ids.push(id);
            }
        }

        // 0 表示「尚未选择」：重建分组时会建议组内文件最大的那个。
        target.keep_id = match previous_keep {
            Some(keep) if ids.contains(&keep) => keep,
            _ => NO_KEEP_ID,
        };

        true
    }

    /// 取消合并所有包含选中行的手动分组；有分组被移除时返回 `true`。
    pub fn unmerge(&mut self, selected_ids: &[i64]) -> bool {
        if selected_ids.is_empty() {
            return false;
        }

        let before = self.groups.len();
        self.groups
            .retain(|group| !group.media_ids.iter().any(|id| selected_ids.contains(id)));
        self.groups.len() != before
    }

    /// 把给定媒体设为其所属手动分组的保留项。
    ///
    /// 只有手动合并的分组允许这样做：自动分组使用文件最大的那个作为建议保留项。媒体不属于
    /// 任何手动分组时不做任何事并返回 `false`。
    pub fn set_keep(&mut self, media_id: i64) -> bool {
        let Some(group) = self
            .groups
            .iter_mut()
            .find(|group| group.media_ids.contains(&media_id))
        else {
            return false;
        };

        group.keep_id = media_id;
        true
    }

    /// 把手动分组应用到自动分组结果上，并返回合并后的分组列表。
    ///
    /// 手动分组按「组内最短时长」排进自动分组之间（即所选文件中最上面那一行的位置），并把
    /// 它们的成员从原属的自动分组中移除。已不属于本次查重的 id（文件夹变了）会被丢弃，成员
    /// 少于两个的分组会消失。手动分组的保留项是用户选择的那一个；尚未选择或已不在组内时为
    /// 文件最大的那个。自动分组被取走成员后会在剩余成员中重新挑选保留项；只剩一个成员的分组
    /// 记为 [`DuplicateGroupVisualKind::SinglePicture`] 且不再带保留项。
    ///
    /// 手动分组优先于自动分组的所有规则；本方法也会同步清理并更新 [`ManualGroups`] 中的状态。
    pub fn apply_to(
        &mut self,
        automatic_groups: &[DuplicateGroup],
        candidates: &[DuplicateCandidate],
    ) -> Vec<DuplicateGroup> {
        if self.groups.is_empty() {
            return automatic_groups.to_vec();
        }

        let candidates_by_id: HashMap<i64, &DuplicateCandidate> = candidates
            .iter()
            .map(|candidate| (candidate.record.id, candidate))
            .collect();

        for manual in &mut self.groups {
            manual
                .media_ids
                .retain(|id| candidates_by_id.contains_key(id));
        }

        self.groups.retain(|manual| manual.media_ids.len() >= 2);

        let mut claimed = HashSet::new();
        let mut manual_groups = Vec::new();

        for manual in &mut self.groups {
            let mut seen = HashSet::new();
            let mut items = Vec::new();

            for &id in &manual.media_ids {
                if !seen.insert(id) {
                    continue;
                }

                if let Some(candidate) = candidates_by_id.get(&id).copied() {
                    items.push(candidate.clone());
                }
            }

            items.sort_by(|left, right| {
                left.duration_ms.cmp(&right.duration_ms).then_with(|| {
                    compare_file_names(&left.record.file_name, &right.record.file_name)
                })
            });

            if items.len() < 2 {
                continue;
            }

            let keep_id = items
                .iter()
                .find(|item| item.record.id == manual.keep_id)
                .map(|item| item.record.id)
                .or_else(|| pick_suggested_keep(&items).map(|item| item.record.id));

            let Some(keep_id) = keep_id else {
                continue;
            };

            for item in &mut items {
                item.is_suggested_keep = item.record.id == keep_id;
            }

            manual.keep_id = keep_id;
            claimed.extend(items.iter().map(|item| item.record.id));

            manual_groups.push(DuplicateGroup {
                items,
                visual_kind: DuplicateGroupVisualKind::Manual,
            });
        }

        let mut automatic_leftovers = Vec::new();

        for group in automatic_groups {
            let mut remaining: Vec<DuplicateCandidate> = group
                .items
                .iter()
                .filter(|item| !claimed.contains(&item.record.id))
                .cloned()
                .collect();

            if remaining.is_empty() {
                continue;
            }

            if remaining.len() == group.items.len() {
                automatic_leftovers.push(group.clone());
                continue;
            }

            // 该分组有成员被手动分组取走：在剩余成员中重新挑选保留项。
            if remaining.len() == 1 {
                // 只剩一个成员时，组内已没有与它对应的副本，因此它不能作为保留项。
                remaining[0].is_suggested_keep = false;

                automatic_leftovers.push(DuplicateGroup {
                    items: remaining,
                    visual_kind: DuplicateGroupVisualKind::SinglePicture,
                });
                continue;
            }

            let keep_id = remaining
                .iter()
                .find(|item| item.is_suggested_keep)
                .map(|item| item.record.id)
                .or_else(|| pick_suggested_keep(&remaining).map(|item| item.record.id));

            if let Some(keep_id) = keep_id {
                for item in &mut remaining {
                    item.is_suggested_keep = item.record.id == keep_id;
                }
            }

            automatic_leftovers.push(DuplicateGroup {
                items: remaining,
                visual_kind: group.visual_kind,
            });
        }

        // 按组内最短时长排序，让手动组落在“所选文件中最上面那一行”的位置（结果列表本身按
        // 时长升序），而不是固定排到最前面。时长相同的组保持原顺序，手动组排在自动组之前。
        let mut groups: Vec<DuplicateGroup> = manual_groups
            .into_iter()
            .chain(automatic_leftovers)
            .collect();

        groups.sort_by(|left, right| {
            left.anchor_ms()
                .cmp(&right.anchor_ms())
                .then_with(|| manual_rank(left).cmp(&manual_rank(right)))
        });

        groups
    }
}

/// 手动分组排在同时长的自动分组之前。
fn manual_rank(group: &DuplicateGroup) -> u8 {
    if group.visual_kind == DuplicateGroupVisualKind::Manual {
        0
    } else {
        1
    }
}

/// 对应旧版 `StringComparer.OrdinalIgnoreCase`。与规则模块保持同一实现：按 Unicode 大写映射后
/// 的序数比较；对常用文件名（包括 ASCII）与 .NET 一致。
fn compare_file_names(left: &str, right: &str) -> std::cmp::Ordering {
    left.to_lowercase().cmp(&right.to_lowercase())
}

/// 该行与所属分组保留项的画面相似百分比。
///
/// 对应旧版 `DuplicateItemViewModel.ImageSimilarityPercent`：单独列出的画面（或画面未知、
/// 分组为空）返回 `None`；否则与组内建议保留项（没有标记时取第一项）的指纹比较。
pub fn image_similarity_percent(
    group: &DuplicateGroup,
    candidate: &DuplicateCandidate,
) -> Option<i32> {
    if group.visual_kind == DuplicateGroupVisualKind::SinglePicture {
        return None;
    }

    let keep = group
        .items
        .iter()
        .find(|item| item.is_suggested_keep)
        .or_else(|| group.items.first())?;
    let hash = candidate.visual_hash?;
    let keep_hash = keep.visual_hash?;

    Some(thumbnail_fingerprint::similarity_percent(hash, keep_hash))
}

/// 该行的画面是否已知且与组内保留项明显不同（低于给定相似度容差）。
///
/// 对应旧版 `DuplicateItemViewModel.IsVisuallyDifferent`，但阈值改为按设置传入。
pub fn is_visually_different_with_tolerance(
    group: &DuplicateGroup,
    candidate: &DuplicateCandidate,
    picture_tolerance_percent: i32,
) -> bool {
    let threshold = resolve_picture_tolerance(picture_tolerance_percent).percent;
    image_similarity_percent(group, candidate).is_some_and(|percent| percent < threshold)
}

/// 使用默认 90% 画面相似度容差判断该行是否与组内保留项明显不同。
pub fn is_visually_different(group: &DuplicateGroup, candidate: &DuplicateCandidate) -> bool {
    is_visually_different_with_tolerance(group, candidate, default_picture_tolerance_percent())
}

/// 该行是否应显示红色的「画面不同」标记。
///
/// 对应旧版 `DuplicateItemViewModel.ShowVisuallyDifferentBadge`：手动合并的分组不显示，
/// 因为用户合并这些视频时已经知道它们的封面并不一致。
pub fn shows_visually_different_badge_with_tolerance(
    group: &DuplicateGroup,
    candidate: &DuplicateCandidate,
    picture_tolerance_percent: i32,
) -> bool {
    group.visual_kind != DuplicateGroupVisualKind::Manual
        && is_visually_different_with_tolerance(group, candidate, picture_tolerance_percent)
}

/// 使用默认 90% 画面相似度容差判断该行是否应显示「画面不同」标记。
pub fn shows_visually_different_badge(
    group: &DuplicateGroup,
    candidate: &DuplicateCandidate,
) -> bool {
    shows_visually_different_badge_with_tolerance(
        group,
        candidate,
        default_picture_tolerance_percent(),
    )
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Condvar, Mutex};
    use std::thread;
    use std::time::{Duration, Instant};

    use super::{
        ManualGroups, image_similarity_percent, is_visually_different,
        is_visually_different_with_tolerance, scan, shows_visually_different_badge,
        shows_visually_different_badge_with_tolerance,
    };
    use crate::cancel::CancelToken;
    use crate::error::{Error, Result};
    use crate::models::{
        DuplicateCandidate, DuplicateGroup, DuplicateGroupVisualKind, DuplicateScanOptions,
        DuplicateScanProgress, DuplicateScanStage, Library, MediaKind, MediaLocationKind,
        MediaMetadata, MediaQuery, MediaRecord,
    };
    use crate::rules::duplicate_scan::{group, group_with_picture_tolerance};
    use crate::rules::thumbnail_fingerprint;
    use crate::services::library::{create, open_store};
    use crate::store::SqliteLibraryStore;
    use crate::traits::{
        LibraryBackend, MetadataReader, ThumbnailFingerprinter, ThumbnailProvider,
    };
    use tempfile::TempDir;

    const DEFAULT_TIME: &str = "2024-01-01T00:00:00.0000000+00:00";

    fn combine(parts: &[&str]) -> String {
        parts.join("\\")
    }

    fn folder_of(stored_path: &str) -> String {
        stored_path
            .rsplit_once('\\')
            .map(|(folder, _)| folder.to_string())
            .unwrap_or_default()
    }

    fn library_video(stored_path: &str, file_name: &str) -> MediaRecord {
        MediaRecord {
            id: 0,
            location_kind: MediaLocationKind::Library,
            stored_path: stored_path.to_string(),
            folder: folder_of(stored_path),
            file_name: file_name.to_string(),
            kind: MediaKind::Video,
            size_bytes: 100,
            last_write_time: DEFAULT_TIME.to_string(),
            imported_at: DEFAULT_TIME.to_string(),
            rating: 0,
        }
    }

    fn root_text(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    fn create_test_library(workspace: &TempDir) -> Library {
        let root = workspace.path().join("Library");
        create(&root_text(&root), "测试资源库").unwrap()
    }

    fn write_library_file(library: &Library, relative: &str, contents: &str) {
        let path = Path::new(library.root_path()).join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, contents).unwrap();
    }

    fn save_duration(store: &dyn LibraryBackend, media_id: i64, duration_ms: i64) {
        store
            .save_metadata(
                media_id,
                &MediaMetadata {
                    duration_ms: Some(duration_ms),
                    ..Default::default()
                },
            )
            .unwrap();
    }

    fn folder_scope(folder: &str, include_subfolders: bool) -> MediaQuery {
        MediaQuery {
            location_kind: Some(MediaLocationKind::Library),
            folder: Some(folder.to_string()),
            include_subfolders,
            ..Default::default()
        }
    }

    /// 记录请求并按回调返回结果的假元数据读取器。
    struct FakeReader<F> {
        handler: F,
        requested: Mutex<Vec<String>>,
    }

    impl<F> FakeReader<F>
    where
        F: Fn(&Path) -> Result<Option<MediaMetadata>> + Send + Sync,
    {
        fn new(handler: F) -> Self {
            Self {
                handler,
                requested: Mutex::new(Vec::new()),
            }
        }

        fn requested(&self) -> Vec<String> {
            self.requested.lock().unwrap().clone()
        }

        fn call_count(&self) -> usize {
            self.requested.lock().unwrap().len()
        }
    }

    impl<F> MetadataReader for FakeReader<F>
    where
        F: Fn(&Path) -> Result<Option<MediaMetadata>> + Send + Sync,
    {
        fn extract(
            &self,
            file_path: &Path,
            _kind: MediaKind,
            cancel: &CancelToken,
        ) -> Result<Option<MediaMetadata>> {
            cancel.check()?;

            let name = file_path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            self.requested.lock().unwrap().push(name);

            (self.handler)(file_path)
        }
    }

    /// 持有第二次分析，以便测试在扫描运行期间将其取消。
    #[derive(Default)]
    struct BlockingReaderState {
        started: bool,
        release: bool,
    }

    struct BlockingReader {
        calls: AtomicUsize,
        state: Mutex<BlockingReaderState>,
        cond: Condvar,
    }

    impl BlockingReader {
        fn new() -> Self {
            Self {
                calls: AtomicUsize::new(0),
                state: Mutex::new(BlockingReaderState::default()),
                cond: Condvar::new(),
            }
        }

        fn wait_started(&self) {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut state = self.state.lock().unwrap();

            while !state.started {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    panic!("元数据读取器没有在超时前被调用");
                }

                let (next, timeout) = self.cond.wait_timeout(state, remaining).unwrap();
                state = next;

                if timeout.timed_out() && !state.started {
                    panic!("元数据读取器没有在超时前被调用");
                }
            }
        }

        fn release(&self) {
            self.state.lock().unwrap().release = true;
            self.cond.notify_all();
        }
    }

    impl MetadataReader for BlockingReader {
        fn extract(
            &self,
            _file_path: &Path,
            _kind: MediaKind,
            _cancel: &CancelToken,
        ) -> Result<Option<MediaMetadata>> {
            let call = self.calls.fetch_add(1, Ordering::SeqCst);

            if call == 0 {
                return Ok(Some(MediaMetadata {
                    duration_ms: Some(1_000),
                    ..Default::default()
                }));
            }

            if call == 1 {
                let mut state = self.state.lock().unwrap();
                state.started = true;
                self.cond.notify_all();

                while !state.release {
                    state = self.cond.wait(state).unwrap();
                }

                // 与旧版 BlockingMetadataService 一样，不观察取消令牌而直接返回结果。
                return Ok(Some(MediaMetadata {
                    duration_ms: Some(2_000),
                    ..Default::default()
                }));
            }

            Ok(None)
        }
    }

    struct NullThumbnails;

    impl ThumbnailProvider for NullThumbnails {
        fn thumbnail_path(
            &self,
            _library: &Library,
            _record: &MediaRecord,
            _cancel: &CancelToken,
        ) -> Option<PathBuf> {
            None
        }
    }

    struct FakeThumbnails<F> {
        handler: F,
    }

    impl<F> FakeThumbnails<F>
    where
        F: Fn(&Library, &MediaRecord, &CancelToken) -> Option<PathBuf> + Send + Sync,
    {
        fn new(handler: F) -> Self {
            Self { handler }
        }
    }

    impl<F> ThumbnailProvider for FakeThumbnails<F>
    where
        F: Fn(&Library, &MediaRecord, &CancelToken) -> Option<PathBuf> + Send + Sync,
    {
        fn thumbnail_path(
            &self,
            library: &Library,
            record: &MediaRecord,
            cancel: &CancelToken,
        ) -> Option<PathBuf> {
            cancel.check().ok()?;
            (self.handler)(library, record, cancel)
        }
    }

    struct NullFingerprinter;

    impl ThumbnailFingerprinter for NullFingerprinter {
        fn fingerprint(&self, _thumbnail_path: &Path) -> Option<u64> {
            None
        }
    }

    struct FakeFingerprinter<F> {
        handler: F,
    }

    impl<F> FakeFingerprinter<F>
    where
        F: Fn(&Path) -> Option<u64> + Send + Sync,
    {
        fn new(handler: F) -> Self {
            Self { handler }
        }
    }

    impl<F> ThumbnailFingerprinter for FakeFingerprinter<F>
    where
        F: Fn(&Path) -> Option<u64> + Send + Sync,
    {
        fn fingerprint(&self, thumbnail_path: &Path) -> Option<u64> {
            (self.handler)(thumbnail_path)
        }
    }

    fn file_names(group: &DuplicateGroup) -> Vec<&str> {
        group
            .items
            .iter()
            .map(|item| item.record.file_name.as_str())
            .collect()
    }

    #[test]
    fn groups_videos_of_the_folder_and_counts_what_it_had_to_skip() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_store(&library).unwrap();

        for name in ["a.mp4", "b.mp4", "c.mp4", "broken.mp4"] {
            write_library_file(&library, &combine(&["旅行", name]), name);
        }

        let inserted = store
            .add_media(&[
                library_video(&combine(&["旅行", "a.mp4"]), "a.mp4"),
                library_video(&combine(&["旅行", "b.mp4"]), "b.mp4"),
                library_video(&combine(&["旅行", "c.mp4"]), "c.mp4"),
                library_video(&combine(&["旅行", "broken.mp4"]), "broken.mp4"),
                // 已登记但文件从不在磁盘上：它无法参与比较，只能被上报，而不会被读取。
                library_video(&combine(&["旅行", "gone.mp4"]), "gone.mp4"),
            ])
            .unwrap();

        let ids: HashMap<String, i64> = inserted
            .iter()
            .map(|record| (record.file_name.clone(), record.id))
            .collect();

        save_duration(store.as_ref(), ids["a.mp4"], 10_000);
        save_duration(store.as_ref(), ids["b.mp4"], 10_200);
        save_duration(store.as_ref(), ids["c.mp4"], 60_000);

        let metadata = FakeReader::new(|_path: &Path| Ok(None));
        let result = scan(
            &library,
            store.as_ref(),
            &folder_scope("旅行", false),
            &DuplicateScanOptions {
                tolerance_ms: 1_000,
                ..Default::default()
            },
            &NullThumbnails,
            &NullFingerprinter,
            &metadata,
            None,
            None,
            &CancelToken::new(),
        )
        .unwrap();

        let group = result.groups.first().expect("应有一个分组");
        assert_eq!(result.groups.len(), 1);
        assert_eq!(file_names(group), ["a.mp4", "b.mp4"]);
        assert_eq!(result.video_count, 5);
        assert_eq!(result.compared_count, 3);
        assert_eq!(result.unreadable_count, 1);
        assert_eq!(result.missing_count, 1);

        // 损坏的文件会被打开一次并记录；缺失的文件则完全不会被打开。
        assert_eq!(metadata.requested(), ["broken.mp4"]);
    }

    #[test]
    fn measures_durations_that_were_never_read_and_stores_them() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_store(&library).unwrap();

        for name in ["a.mp4", "b.mp4"] {
            write_library_file(&library, name, name);
        }

        let inserted = store
            .add_media(&[
                library_video("a.mp4", "a.mp4"),
                library_video("b.mp4", "b.mp4"),
            ])
            .unwrap();

        let metadata = FakeReader::new(|_path: &Path| {
            Ok(Some(MediaMetadata {
                duration_ms: Some(42_000),
                ..Default::default()
            }))
        });
        let progress_values = Arc::new(Mutex::new(Vec::new()));
        let progress_sink = Arc::clone(&progress_values);
        let progress = move |value: DuplicateScanProgress| {
            progress_sink.lock().unwrap().push(value);
        };

        let result = scan(
            &library,
            store.as_ref(),
            &folder_scope("", false),
            &DuplicateScanOptions::default(),
            &NullThumbnails,
            &NullFingerprinter,
            &metadata,
            None,
            Some(&progress),
            &CancelToken::new(),
        )
        .unwrap();

        let group = result.groups.first().expect("应有一个分组");
        assert_eq!(result.groups.len(), 1);
        assert_eq!(group.items.len(), 2);
        assert_eq!(metadata.requested(), ["a.mp4", "b.mp4"]);
        assert_eq!(group.items[0].duration_ms, 42_000);
        assert_eq!(
            store
                .get_metadata(inserted[0].id)
                .unwrap()
                .unwrap()
                .duration_ms,
            Some(42_000)
        );

        let values = progress_values.lock().unwrap().clone();

        // 首先上报测量阶段，然后是缩略图处理阶段，最后切换到分组。
        assert_eq!(values[0].stage, DuplicateScanStage::MeasuringDurations);
        assert_eq!(
            *values
                .iter()
                .rev()
                .find(|value| { value.stage == DuplicateScanStage::MeasuringDurations })
                .unwrap(),
            DuplicateScanProgress::new(DuplicateScanStage::MeasuringDurations, 2, 2)
        );
        assert!(
            values
                .iter()
                .any(|value| value.stage == DuplicateScanStage::ComparingThumbnails)
        );
        assert_eq!(values.last().unwrap().stage, DuplicateScanStage::Grouping);

        // 这里没有缩略图服务能生成图像，因此画面保持未知。
        assert_eq!(result.fingerprint_missing_count, 2);
        assert_eq!(result.fingerprinted_count, 0);
    }

    #[test]
    fn does_not_read_videos_that_already_have_a_duration_or_lie_outside_the_scope() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_store(&library).unwrap();

        write_library_file(&library, &combine(&["旅行", "inside.mp4"]), "inside");
        write_library_file(&library, &combine(&["其他", "outside.mp4"]), "outside");

        let inserted = store
            .add_media(&[
                library_video(&combine(&["旅行", "inside.mp4"]), "inside.mp4"),
                library_video(&combine(&["其他", "outside.mp4"]), "outside.mp4"),
            ])
            .unwrap();

        save_duration(store.as_ref(), inserted[0].id, 30_000);

        let metadata = FakeReader::new(|_path: &Path| {
            Ok(Some(MediaMetadata {
                duration_ms: Some(30_000),
                ..Default::default()
            }))
        });

        let result = scan(
            &library,
            store.as_ref(),
            &folder_scope("旅行", false),
            &DuplicateScanOptions::default(),
            &NullThumbnails,
            &NullFingerprinter,
            &metadata,
            None,
            None,
            &CancelToken::new(),
        )
        .unwrap();

        assert!(result.groups.is_empty());
        assert_eq!(metadata.call_count(), 0);
        assert_eq!(result.compared_count, 1);
    }

    #[test]
    fn subfolders_only_take_part_when_asked_for() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_store(&library).unwrap();

        write_library_file(&library, &combine(&["旅行", "top.mp4"]), "top");
        write_library_file(&library, &combine(&["旅行", "2024", "deep.mp4"]), "deep");

        let inserted = store
            .add_media(&[
                library_video(&combine(&["旅行", "top.mp4"]), "top.mp4"),
                library_video(&combine(&["旅行", "2024", "deep.mp4"]), "deep.mp4"),
            ])
            .unwrap();

        save_duration(store.as_ref(), inserted[0].id, 10_000);
        save_duration(store.as_ref(), inserted[1].id, 10_100);

        let metadata = FakeReader::new(|_path: &Path| Ok(None));

        let flat = scan(
            &library,
            store.as_ref(),
            &folder_scope("旅行", false),
            &DuplicateScanOptions::default(),
            &NullThumbnails,
            &NullFingerprinter,
            &metadata,
            None,
            None,
            &CancelToken::new(),
        )
        .unwrap();

        assert!(flat.groups.is_empty());
        assert_eq!(flat.compared_count, 1);

        let recursive = scan(
            &library,
            store.as_ref(),
            &folder_scope("旅行", true),
            &DuplicateScanOptions {
                include_subfolders: true,
                ..Default::default()
            },
            &NullThumbnails,
            &NullFingerprinter,
            &metadata,
            None,
            None,
            &CancelToken::new(),
        )
        .unwrap();

        let group = recursive.groups.first().expect("应有一个分组");
        assert_eq!(recursive.groups.len(), 1);
        assert_eq!(file_names(group), ["top.mp4", "deep.mp4"]);
        assert!(recursive.include_subfolders);
    }

    #[test]
    fn cancelling_stops_the_scan_and_keeps_measured_durations() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_store(&library).unwrap();

        for index in 0..3 {
            let name = format!("v{index}.mp4");
            write_library_file(&library, &name, &name);
        }

        let inserted = store
            .add_media(&[
                library_video("v0.mp4", "v0.mp4"),
                library_video("v1.mp4", "v1.mp4"),
                library_video("v2.mp4", "v2.mp4"),
            ])
            .unwrap();

        let ids: HashMap<String, i64> = inserted
            .iter()
            .map(|record| (record.file_name.clone(), record.id))
            .collect();

        let reader = Arc::new(BlockingReader::new());
        let cancel = CancelToken::new();

        let scan_library = library.clone();
        let scan_store: Arc<SqliteLibraryStore> = Arc::clone(&store);
        let scan_reader = Arc::clone(&reader);
        let scan_cancel = cancel.clone();
        let scope = folder_scope("", false);
        let options = DuplicateScanOptions::default();

        let handle = thread::spawn(move || {
            scan(
                &scan_library,
                scan_store.as_ref(),
                &scope,
                &options,
                &NullThumbnails,
                &NullFingerprinter,
                scan_reader.as_ref(),
                None,
                None,
                &scan_cancel,
            )
        });

        reader.wait_started();
        cancel.cancel();
        reader.release();

        let result = handle.join().unwrap();

        assert!(matches!(result, Err(Error::Cancelled)));
        // 取消前已经测量并写入的时长仍保留在资源库中。
        assert_eq!(
            store
                .get_metadata(ids["v0.mp4"])
                .unwrap()
                .unwrap()
                .duration_ms,
            Some(1_000)
        );
    }

    #[test]
    fn fingerprints_the_thumbnails_so_the_pictures_can_be_compared() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_store(&library).unwrap();

        for name in ["a.mp4", "b.mp4", "c.mp4"] {
            write_library_file(&library, name, name);
        }

        let inserted = store
            .add_media(&[
                library_video("a.mp4", "a.mp4"),
                library_video("b.mp4", "b.mp4"),
                library_video("c.mp4", "c.mp4"),
            ])
            .unwrap();

        for record in &inserted {
            save_duration(store.as_ref(), record.id, 10_000);
        }

        // a 和 b 显示相同的画面，c 显示不同的画面。
        let requested = Arc::new(Mutex::new(Vec::new()));
        let requested_sink = Arc::clone(&requested);
        let thumbnails = FakeThumbnails::new(
            move |_library: &Library, record: &MediaRecord, _cancel: &CancelToken| {
                requested_sink
                    .lock()
                    .unwrap()
                    .push(record.file_name.clone());
                Some(PathBuf::from(format!("thumbs/{}.png", record.file_name)))
            },
        );
        let fingerprinter = FakeFingerprinter::new(|path: &Path| {
            if path.to_string_lossy().contains("c.mp4") {
                Some(u64::MAX)
            } else {
                Some(0)
            }
        });

        let result = scan(
            &library,
            store.as_ref(),
            &folder_scope("", false),
            &DuplicateScanOptions::default(),
            &thumbnails,
            &fingerprinter,
            &FakeReader::new(|_path: &Path| Ok(None)),
            None,
            None,
            &CancelToken::new(),
        )
        .unwrap();

        assert!(result.compared_thumbnails);
        assert_eq!(result.fingerprinted_count, 3);
        assert_eq!(result.fingerprint_missing_count, 0);
        assert_eq!(requested.lock().unwrap().len(), 3);

        // a 和 b 显示相同的画面，c 显示不同的画面，因此
        // 时长分组被拆成重复的一对和单独的那张不同画面。
        assert_eq!(result.groups.len(), 2);

        let same_picture = &result.groups[0];
        assert_eq!(
            same_picture.visual_kind,
            DuplicateGroupVisualKind::SamePicture
        );
        assert_eq!(file_names(same_picture), ["a.mp4", "b.mp4"]);

        let lone = &result.groups[1];
        assert_eq!(lone.visual_kind, DuplicateGroupVisualKind::SinglePicture);
        assert_eq!(lone.items.len(), 1);
        assert_eq!(lone.items[0].record.file_name, "c.mp4");

        let hashes: HashMap<&str, u64> = same_picture
            .items
            .iter()
            .chain(lone.items.iter())
            .map(|item| {
                (
                    item.record.file_name.as_str(),
                    item.visual_hash.expect("指纹应已计算"),
                )
            })
            .collect();
        assert_eq!(hashes["a.mp4"], hashes["b.mp4"]);
        assert_ne!(hashes["a.mp4"], hashes["c.mp4"]);
        assert!(thumbnail_fingerprint::distance(hashes["a.mp4"], hashes["c.mp4"]) > 10);
    }

    #[test]
    fn a_video_with_a_unique_length_never_needs_a_thumbnail() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_store(&library).unwrap();

        for name in ["a.mp4", "b.mp4", "unique.mp4"] {
            write_library_file(&library, name, name);
        }

        let inserted = store
            .add_media(&[
                library_video("a.mp4", "a.mp4"),
                library_video("b.mp4", "b.mp4"),
                library_video("unique.mp4", "unique.mp4"),
            ])
            .unwrap();

        save_duration(store.as_ref(), inserted[0].id, 10_000);
        save_duration(store.as_ref(), inserted[1].id, 10_200);
        save_duration(store.as_ref(), inserted[2].id, 60_000);

        let requested = Arc::new(Mutex::new(Vec::new()));
        let requested_sink = Arc::clone(&requested);
        let thumbnails = FakeThumbnails::new(
            move |_library: &Library, record: &MediaRecord, _cancel: &CancelToken| {
                requested_sink
                    .lock()
                    .unwrap()
                    .push(record.file_name.clone());
                Some(PathBuf::from(format!("thumbs/{}.png", record.file_name)))
            },
        );
        let fingerprinter = FakeFingerprinter::new(|_path: &Path| Some(0));

        let result = scan(
            &library,
            store.as_ref(),
            &folder_scope("", false),
            &DuplicateScanOptions::default(),
            &thumbnails,
            &fingerprinter,
            &FakeReader::new(|_path: &Path| Ok(None)),
            None,
            None,
            &CancelToken::new(),
        )
        .unwrap();

        assert_eq!(*requested.lock().unwrap(), ["a.mp4", "b.mp4"]);
        assert_eq!(result.fingerprinted_count, 2);

        let group = result.groups.first().expect("应有一个分组");
        assert_eq!(result.groups.len(), 1);
        assert!(group.items.iter().all(|item| item.visual_hash.is_some()));
    }

    #[test]
    fn pictures_are_not_hashed_when_the_option_is_off() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_store(&library).unwrap();

        for name in ["a.mp4", "b.mp4"] {
            write_library_file(&library, name, name);
        }

        let inserted = store
            .add_media(&[
                library_video("a.mp4", "a.mp4"),
                library_video("b.mp4", "b.mp4"),
            ])
            .unwrap();

        for record in &inserted {
            save_duration(store.as_ref(), record.id, 10_000);
        }

        let requested = Arc::new(Mutex::new(Vec::new()));
        let requested_sink = Arc::clone(&requested);
        let thumbnails = FakeThumbnails::new(
            move |_library: &Library, record: &MediaRecord, _cancel: &CancelToken| {
                requested_sink
                    .lock()
                    .unwrap()
                    .push(record.file_name.clone());
                Some(PathBuf::from(format!("thumbs/{}.png", record.file_name)))
            },
        );
        let fingerprinter = FakeFingerprinter::new(|_path: &Path| Some(0));
        let progress_values = Arc::new(Mutex::new(Vec::new()));
        let progress_sink = Arc::clone(&progress_values);
        let progress = move |value: DuplicateScanProgress| {
            progress_sink.lock().unwrap().push(value);
        };

        let result = scan(
            &library,
            store.as_ref(),
            &folder_scope("", false),
            &DuplicateScanOptions {
                compare_thumbnails: false,
                ..Default::default()
            },
            &thumbnails,
            &fingerprinter,
            &FakeReader::new(|_path: &Path| Ok(None)),
            None,
            Some(&progress),
            &CancelToken::new(),
        )
        .unwrap();

        assert!(!result.compared_thumbnails);
        assert!(requested.lock().unwrap().is_empty());
        assert_eq!(result.fingerprinted_count, 0);
        assert_eq!(result.groups.len(), 1);
        assert!(
            result.groups[0]
                .items
                .iter()
                .all(|item| item.visual_hash.is_none())
        );
        assert!(
            progress_values
                .lock()
                .unwrap()
                .iter()
                .all(|value| value.stage != DuplicateScanStage::ComparingThumbnails)
        );
    }

    #[test]
    fn videos_without_thumbnails_are_reported_as_unknown_picture() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_store(&library).unwrap();

        for name in ["a.mp4", "b.mp4", "c.mp4"] {
            write_library_file(&library, name, name);
        }

        let inserted = store
            .add_media(&[
                library_video("a.mp4", "a.mp4"),
                library_video("b.mp4", "b.mp4"),
                library_video("c.mp4", "c.mp4"),
            ])
            .unwrap();

        save_duration(store.as_ref(), inserted[0].id, 10_000);
        save_duration(store.as_ref(), inserted[1].id, 10_100);
        save_duration(store.as_ref(), inserted[2].id, 10_150);

        let thumbnails = FakeThumbnails::new(
            |_library: &Library, record: &MediaRecord, _cancel: &CancelToken| {
                if record.file_name == "c.mp4" {
                    None
                } else {
                    Some(PathBuf::from(format!("thumbs/{}.png", record.file_name)))
                }
            },
        );
        let fingerprinter = FakeFingerprinter::new(|_path: &Path| Some(0));

        let result = scan(
            &library,
            store.as_ref(),
            &folder_scope("", false),
            &DuplicateScanOptions::default(),
            &thumbnails,
            &fingerprinter,
            &FakeReader::new(|_path: &Path| Ok(None)),
            None,
            None,
            &CancelToken::new(),
        )
        .unwrap();

        assert!(result.compared_thumbnails);
        assert_eq!(result.fingerprinted_count, 2);
        assert_eq!(result.fingerprint_missing_count, 1);
        assert_eq!(result.groups.len(), 2);

        let same_picture = &result.groups[0];
        assert_eq!(
            same_picture.visual_kind,
            DuplicateGroupVisualKind::SamePicture
        );
        assert_eq!(file_names(same_picture), ["a.mp4", "b.mp4"]);

        let unknown = &result.groups[1];
        assert_eq!(unknown.visual_kind, DuplicateGroupVisualKind::SinglePicture);
        assert_eq!(unknown.items.len(), 1);
        assert_eq!(unknown.items[0].record.file_name, "c.mp4");
        assert!(unknown.items[0].visual_hash.is_none());
    }

    #[test]
    fn picture_tolerance_option_controls_visual_grouping_and_is_reported() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_store(&library).unwrap();

        for name in ["a.mp4", "b.mp4"] {
            write_library_file(&library, name, name);
        }

        let inserted = store
            .add_media(&[
                library_video("a.mp4", "a.mp4"),
                library_video("b.mp4", "b.mp4"),
            ])
            .unwrap();
        for record in &inserted {
            save_duration(store.as_ref(), record.id, 10_000);
        }

        let thumbnails = FakeThumbnails::new(
            |_library: &Library, record: &MediaRecord, _cancel: &CancelToken| {
                Some(PathBuf::from(format!("thumbs/{}.png", record.file_name)))
            },
        );
        // 0 与 0x7 相差 3 位，相似度 95%。
        let fingerprinter = FakeFingerprinter::new(|path: &Path| {
            if path.to_string_lossy().contains("b.mp4") {
                Some(0x7)
            } else {
                Some(0)
            }
        });
        let reader = FakeReader::new(|_path: &Path| Ok(None));

        let exact = scan(
            &library,
            store.as_ref(),
            &folder_scope("", false),
            &DuplicateScanOptions {
                picture_tolerance_percent: 100,
                ..Default::default()
            },
            &thumbnails,
            &fingerprinter,
            &reader,
            None,
            None,
            &CancelToken::new(),
        )
        .unwrap();
        assert_eq!(exact.picture_tolerance_percent, 100);
        assert_eq!(exact.groups.len(), 2);
        assert!(
            exact
                .groups
                .iter()
                .all(|group| group.visual_kind == DuplicateGroupVisualKind::SinglePicture)
        );

        let near = scan(
            &library,
            store.as_ref(),
            &folder_scope("", false),
            &DuplicateScanOptions {
                picture_tolerance_percent: 95,
                ..Default::default()
            },
            &thumbnails,
            &fingerprinter,
            &reader,
            None,
            None,
            &CancelToken::new(),
        )
        .unwrap();
        assert_eq!(near.picture_tolerance_percent, 95);
        assert_eq!(near.groups.len(), 1);
        assert_eq!(
            near.groups[0].visual_kind,
            DuplicateGroupVisualKind::SamePicture
        );
        assert_eq!(file_names(&near.groups[0]), ["a.mp4", "b.mp4"]);
    }

    #[test]
    fn reader_failure_does_not_interrupt_the_scan_and_leaves_the_file_pending() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_store(&library).unwrap();

        for name in ["a.mp4", "b.mp4", "broken.mp4"] {
            write_library_file(&library, name, name);
        }

        let inserted = store
            .add_media(&[
                library_video("a.mp4", "a.mp4"),
                library_video("b.mp4", "b.mp4"),
                library_video("broken.mp4", "broken.mp4"),
            ])
            .unwrap();

        let ids: HashMap<String, i64> = inserted
            .iter()
            .map(|record| (record.file_name.clone(), record.id))
            .collect();

        save_duration(store.as_ref(), ids["a.mp4"], 10_000);
        save_duration(store.as_ref(), ids["b.mp4"], 10_100);

        let metadata = FakeReader::new(|path: &Path| {
            if path.to_string_lossy().contains("broken.mp4") {
                Err(Error::Other("无法读取损坏的视频".to_string()))
            } else {
                Ok(None)
            }
        });

        let result = scan(
            &library,
            store.as_ref(),
            &folder_scope("", false),
            &DuplicateScanOptions::default(),
            &NullThumbnails,
            &NullFingerprinter,
            &metadata,
            None,
            None,
            &CancelToken::new(),
        )
        .unwrap();

        let group = result.groups.first().expect("应有一个分组");
        assert_eq!(result.groups.len(), 1);
        assert_eq!(file_names(group), ["a.mp4", "b.mp4"]);
        assert_eq!(result.video_count, 3);
        assert_eq!(result.compared_count, 2);
        assert_eq!(result.unreadable_count, 1);
        assert_eq!(result.missing_count, 0);
        assert_eq!(metadata.requested(), ["broken.mp4"]);
        // 读取器失败属于基础设施故障：不写空行，文件保持待处理，下次扫描会重试。
        assert!(store.get_metadata(ids["broken.mp4"]).unwrap().is_none());
    }

    #[test]
    fn all_durations_are_measured_before_thumbnails_or_grouping() {
        let workspace = tempfile::tempdir().unwrap();
        let library = create_test_library(&workspace);
        let store = open_store(&library).unwrap();

        for name in ["a.mp4", "b.mp4"] {
            write_library_file(&library, name, name);
        }

        store
            .add_media(&[
                library_video("a.mp4", "a.mp4"),
                library_video("b.mp4", "b.mp4"),
            ])
            .unwrap();

        #[derive(Default)]
        struct Probe {
            progress: Mutex<Vec<DuplicateScanProgress>>,
            thumbnail_requests: Mutex<Vec<String>>,
            violations: Mutex<Vec<String>>,
        }

        let probe = Arc::new(Probe::default());

        let reader_probe = Arc::clone(&probe);
        let reader = FakeReader::new(move |path: &Path| {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();

            {
                let progress = reader_probe.progress.lock().unwrap();
                if progress
                    .iter()
                    .any(|value| value.stage != DuplicateScanStage::MeasuringDurations)
                {
                    reader_probe
                        .violations
                        .lock()
                        .unwrap()
                        .push(format!("{name}: 采集期间出现其他阶段进度"));
                }
            }

            if !reader_probe.thumbnail_requests.lock().unwrap().is_empty() {
                reader_probe
                    .violations
                    .lock()
                    .unwrap()
                    .push(format!("{name}: 采集期间请求了缩略图"));
            }

            let duration_ms = if name == "a.mp4" { 10_000 } else { 10_100 };

            Ok(Some(MediaMetadata {
                duration_ms: Some(duration_ms),
                ..Default::default()
            }))
        });

        let provider_probe = Arc::clone(&probe);
        let thumbnails = FakeThumbnails::new(
            move |_library: &Library, record: &MediaRecord, _cancel: &CancelToken| {
                provider_probe
                    .thumbnail_requests
                    .lock()
                    .unwrap()
                    .push(record.file_name.clone());
                None
            },
        );

        let progress_probe = Arc::clone(&probe);
        let progress = move |value: DuplicateScanProgress| {
            progress_probe.progress.lock().unwrap().push(value);
        };

        let result = scan(
            &library,
            store.as_ref(),
            &folder_scope("", false),
            &DuplicateScanOptions::default(),
            &thumbnails,
            &NullFingerprinter,
            &reader,
            None,
            Some(&progress),
            &CancelToken::new(),
        )
        .unwrap();

        assert!(probe.violations.lock().unwrap().is_empty());

        let events = probe.progress.lock().unwrap().clone();
        assert_eq!(events[0].stage, DuplicateScanStage::MeasuringDurations);

        let last_measure = events
            .iter()
            .rposition(|value| value.stage == DuplicateScanStage::MeasuringDurations)
            .expect("应有测量阶段进度");
        assert_eq!(
            events[last_measure],
            DuplicateScanProgress::new(DuplicateScanStage::MeasuringDurations, 2, 2)
        );
        assert!(
            events[..last_measure]
                .iter()
                .all(|value| value.stage == DuplicateScanStage::MeasuringDurations)
        );
        assert!(
            events[last_measure + 1..]
                .iter()
                .all(|value| value.stage != DuplicateScanStage::MeasuringDurations)
        );
        assert!(
            events
                .iter()
                .any(|value| value.stage == DuplicateScanStage::ComparingThumbnails)
        );
        assert_eq!(events.last().unwrap().stage, DuplicateScanStage::Grouping);

        let requested = probe.thumbnail_requests.lock().unwrap().clone();
        assert_eq!(requested, ["a.mp4", "b.mp4"]);
        assert_eq!(result.video_count, 2);
        assert_eq!(result.compared_count, 2);
    }

    // ---------------------------------------------------------------------
    // 手动分组规则（移植自 DuplicateVideosDialogViewModelTests.cs 中不依赖界面的用例）
    // ---------------------------------------------------------------------

    fn candidate(
        id: i64,
        file_name: &str,
        duration_ms: i64,
        size_bytes: i64,
        hash: Option<u64>,
    ) -> DuplicateCandidate {
        let mut record = library_video(&combine(&["旅行", file_name]), file_name);
        record.id = id;
        record.size_bytes = size_bytes;

        DuplicateCandidate {
            record,
            duration_ms,
            width: None,
            height: None,
            visual_hash: hash,
            is_suggested_keep: false,
        }
    }

    /// 四个时长相近的视频：两个海洋片段的副本和两个森林片段的副本。
    fn four_videos() -> Vec<DuplicateCandidate> {
        vec![
            candidate(1, "sea.mp4", 10_000, 900, Some(0)),
            candidate(2, "sea - copy.mp4", 10_100, 800, Some(0)),
            candidate(3, "forest.mp4", 10_200, 700, Some(u64::MAX)),
            candidate(4, "forest - copy.mp4", 10_300, 600, Some(u64::MAX)),
        ]
    }

    fn rebuild(
        manual: &mut ManualGroups,
        candidates: &mut [DuplicateCandidate],
        tolerance_ms: i64,
        compare_pictures: bool,
    ) -> Vec<DuplicateGroup> {
        let automatic = group(&mut *candidates, tolerance_ms, compare_pictures);
        manual.apply_to(&automatic, &*candidates)
    }

    fn manual_group(groups: &[DuplicateGroup]) -> &DuplicateGroup {
        let found: Vec<_> = groups
            .iter()
            .filter(|group| group.visual_kind == DuplicateGroupVisualKind::Manual)
            .collect();
        assert_eq!(found.len(), 1, "应恰好有一个手动分组");
        found[0]
    }

    fn item_by_name<'a>(group: &'a DuplicateGroup, name: &str) -> &'a DuplicateCandidate {
        group
            .items
            .iter()
            .find(|item| item.record.file_name == name)
            .expect("分组中应包含指定文件")
    }

    #[test]
    fn a_manual_group_stays_at_the_position_of_its_topmost_row() {
        let mut candidates = four_videos();
        let mut manual = ManualGroups::new();

        // 第二行（10.1 秒）与第三行（10.2 秒）合并：合并组应停在第二行的位置，即第一条剩余项之后。
        assert!(manual.merge_selected(&[2, 3]));

        let groups = rebuild(&mut manual, &mut candidates, 1_000, true);

        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].items[0].record.file_name, "sea.mp4");
        assert!(groups[1].visual_kind == DuplicateGroupVisualKind::Manual);
        assert_eq!(file_names(&groups[1]), ["sea - copy.mp4", "forest.mp4"]);
        assert_eq!(groups[2].items[0].record.file_name, "forest - copy.mp4");
        assert_eq!(manual.groups()[0].keep_id, 2);
    }

    #[test]
    fn merging_the_first_rows_keeps_the_group_at_the_top() {
        let mut candidates = four_videos();
        let mut manual = ManualGroups::new();

        // 第一行参与合并时，合并组回到列表最上面。
        assert!(manual.merge_selected(&[1, 3]));

        let groups = rebuild(&mut manual, &mut candidates, 1_000, true);

        assert_eq!(groups.len(), 3);
        assert!(groups[0].visual_kind == DuplicateGroupVisualKind::Manual);
        assert_eq!(file_names(&groups[0]), ["sea.mp4", "forest.mp4"]);
        assert_eq!(manual.groups()[0].keep_id, 1);
    }

    #[test]
    fn merging_rows_makes_one_manual_group_out_of_different_pictures() {
        let mut candidates = four_videos();
        let mut manual = ManualGroups::new();

        let automatic = group(&mut candidates, 1_000, true);
        assert_eq!(automatic.len(), 2);

        assert!(manual.merge_selected(&[2, 3]));
        let groups = manual.apply_to(&automatic, &candidates);

        let merged = manual_group(&groups);
        assert_eq!(merged.visual_kind, DuplicateGroupVisualKind::Manual);
        assert_eq!(file_names(merged), ["sea - copy.mp4", "forest.mp4"]);

        // 较大的文件会被保留；另一个即使封面不同，也会保留其副本身份。
        let keep = merged
            .items
            .iter()
            .find(|item| item.is_suggested_keep)
            .expect("应有一个保留项");
        assert_eq!(keep.record.file_name, "sea - copy.mp4");

        let copy = merged
            .items
            .iter()
            .find(|item| !item.is_suggested_keep)
            .expect("应有一个非保留项");
        assert_eq!(copy.record.file_name, "forest.mp4");

        // 两者封面明显不同，但手动组内不再显示「画面不同」标记。
        assert_eq!(image_similarity_percent(merged, copy), Some(0));
        assert!(is_visually_different(merged, copy));
        assert!(!shows_visually_different_badge(merged, copy));
        assert!(!shows_visually_different_badge(merged, keep));

        let same_items_without_manual_kind = DuplicateGroup {
            items: merged.items.clone(),
            visual_kind: DuplicateGroupVisualKind::NotCompared,
        };
        assert!(shows_visually_different_badge(
            &same_items_without_manual_kind,
            copy
        ));

        // 两个画面配对剩下的条目仍然可见，各自独立且不带「保留」标记：
        // 它们的组里已经没有副本了。
        assert_eq!(groups.len(), 3);
        let singles: Vec<_> = groups
            .iter()
            .filter(|group| group.visual_kind == DuplicateGroupVisualKind::SinglePicture)
            .collect();
        assert_eq!(singles.len(), 2);
        assert!(singles.iter().all(|single| {
            single.items.len() == 1 && single.items.iter().all(|item| !item.is_suggested_keep)
        }));
    }

    #[test]
    fn choosing_another_copy_to_keep_swaps_which_one_is_removed() {
        let mut candidates = four_videos();
        let mut manual = ManualGroups::new();

        assert!(manual.merge_selected(&[2, 3]));
        let groups = rebuild(&mut manual, &mut candidates, 1_000, true);
        let merged = manual_group(&groups);
        assert_eq!(item_by_name(merged, "sea - copy.mp4").record.id, {
            let keep = merged
                .items
                .iter()
                .find(|item| item.is_suggested_keep)
                .unwrap();
            keep.record.id
        });

        // 自动分组里的成员不能设为保留项；只有手动分组的成员可以。
        assert!(!manual.set_keep(1));
        assert!(manual.set_keep(3));
        assert!(!manual.set_keep(999));

        let groups = rebuild(&mut manual, &mut candidates, 1_000, true);
        let merged = manual_group(&groups);
        let keep = merged
            .items
            .iter()
            .find(|item| item.is_suggested_keep)
            .expect("应有一个保留项");
        let removed = merged
            .items
            .iter()
            .find(|item| !item.is_suggested_keep)
            .expect("应有一个非保留项");

        assert_eq!(keep.record.file_name, "forest.mp4");
        assert_eq!(removed.record.file_name, "sea - copy.mp4");
        assert_eq!(manual.groups()[0].keep_id, 3);
    }

    #[test]
    fn dissolving_a_manual_group_restores_the_automatic_groups() {
        let mut candidates = four_videos();
        let mut manual = ManualGroups::new();

        assert!(manual.merge_selected(&[2, 3]));
        let groups = rebuild(&mut manual, &mut candidates, 1_000, true);
        let merged = manual_group(&groups);
        let selected_id = merged.items[0].record.id;

        assert!(manual.unmerge(&[selected_id]));
        assert!(manual.is_empty());
        assert!(!manual.unmerge(&[selected_id]));

        let groups = rebuild(&mut manual, &mut candidates, 1_000, true);
        assert_eq!(groups.len(), 2);
        assert!(
            groups
                .iter()
                .all(|group| { group.visual_kind == DuplicateGroupVisualKind::SamePicture })
        );
        assert!(
            !groups
                .iter()
                .any(|group| group.visual_kind == DuplicateGroupVisualKind::Manual)
        );
    }

    #[test]
    fn a_manual_group_survives_a_tolerance_change() {
        let mut candidates = four_videos();
        let mut manual = ManualGroups::new();

        assert!(manual.merge_selected(&[2, 3]));
        rebuild(&mut manual, &mut candidates, 1_000, true);

        // 严格容差不会按任何时长分组，但手动创建的分组依然保留。
        let groups = rebuild(&mut manual, &mut candidates, 0, true);

        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].visual_kind, DuplicateGroupVisualKind::Manual);
        assert_eq!(groups[0].items.len(), 2);
        assert_eq!(groups[0].items[0].record.file_name, "sea - copy.mp4");
        assert_eq!(groups[0].items[1].record.file_name, "forest.mp4");
    }

    #[test]
    fn a_manual_group_survives_a_rescan_and_repositions_with_the_new_candidates() {
        let mut candidates = four_videos();
        let mut manual = ManualGroups::new();

        assert!(manual.merge_selected(&[2, 3]));
        let groups = rebuild(&mut manual, &mut candidates, 1_000, true);
        assert_eq!(manual_group(&groups).anchor_ms(), 10_100);

        // 重新扫描得到一批新的候选：手动组按媒体 id 保留，位置与保留项不变。
        let mut rescanned = four_videos();
        let automatic = group(&mut rescanned, 1_000, true);
        let groups = manual.apply_to(&automatic, &rescanned);
        assert_eq!(groups.len(), 3);
        let merged = manual_group(&groups);
        assert_eq!(merged.anchor_ms(), 10_100);
        assert_eq!(file_names(merged), ["sea - copy.mp4", "forest.mp4"]);
        assert_eq!(manual.groups()[0].keep_id, 2);

        // 构造一个包含三项、并明确指定了保留项的手动组，然后重新扫描时让原保留项消失：
        // 分组仍应保留，并按规则重新挑选保留项，同时按组内新的最短时长重新定位到最上面。
        let mut manual = ManualGroups::new();
        let mut candidates = four_videos();
        assert!(manual.merge_selected(&[1, 2, 3]));
        rebuild(&mut manual, &mut candidates, 1_000, true);
        assert_eq!(manual.groups()[0].keep_id, 1);
        assert!(manual.set_keep(2));
        rebuild(&mut manual, &mut candidates, 1_000, true);
        assert_eq!(manual.groups()[0].keep_id, 2);

        let mut without_copy = four_videos();
        without_copy.retain(|item| item.record.id != 2);
        let automatic = group(&mut without_copy, 1_000, true);
        let groups = manual.apply_to(&automatic, &without_copy);

        assert_eq!(groups.len(), 2);
        let merged = manual_group(&groups);
        assert_eq!(merged.anchor_ms(), 10_000);
        assert_eq!(file_names(merged), ["sea.mp4", "forest.mp4"]);
        assert_eq!(manual.groups()[0].keep_id, 1);
        assert!(item_by_name(merged, "sea.mp4").is_suggested_keep);
        assert!(!item_by_name(merged, "forest.mp4").is_suggested_keep);

        let leftover = groups
            .iter()
            .find(|group| group.visual_kind == DuplicateGroupVisualKind::SinglePicture)
            .expect("另一个画面剩余一项");
        assert_eq!(file_names(leftover), ["forest - copy.mp4"]);
        assert!(!leftover.items[0].is_suggested_keep);

        // 候选进一步减少到手动组只剩一个成员时，这种分组会消失。
        let mut without_forest = four_videos();
        without_forest.retain(|item| item.record.id != 3);
        let automatic = group(&mut without_forest, 1_000, true);
        let groups = manual.apply_to(&automatic, &without_forest);
        assert!(manual.is_empty());
        assert!(
            !groups
                .iter()
                .any(|group| group.visual_kind == DuplicateGroupVisualKind::Manual)
        );
        assert_eq!(groups.len(), 2);
    }

    #[test]
    fn merging_again_preserves_a_chosen_keep_inside_the_selection() {
        let mut candidates = four_videos();
        let mut manual = ManualGroups::new();

        assert!(!manual.merge_selected(&[1]));
        assert!(manual.is_empty());

        assert!(manual.merge_selected(&[2, 3]));
        rebuild(&mut manual, &mut candidates, 1_000, true);
        assert!(manual.set_keep(3));
        rebuild(&mut manual, &mut candidates, 1_000, true);
        assert_eq!(manual.groups()[0].keep_id, 3);

        // 对同一组选中的行再次合并，保留用户此前选定的副本。
        assert!(manual.merge_selected(&[2, 3]));
        let groups = rebuild(&mut manual, &mut candidates, 1_000, true);
        let merged = manual_group(&groups);
        assert!(item_by_name(merged, "forest.mp4").is_suggested_keep);
        assert!(!item_by_name(merged, "sea - copy.mp4").is_suggested_keep);
        assert_eq!(manual.groups()[0].keep_id, 3);
    }

    #[test]
    fn unmerging_removes_only_groups_containing_the_selected_rows() {
        let mut candidates = four_videos();
        let mut manual = ManualGroups::new();

        assert!(manual.merge_selected(&[1, 2]));
        assert!(manual.merge_selected(&[3, 4]));
        assert_eq!(manual.len(), 2);

        let groups = rebuild(&mut manual, &mut candidates, 1_000, true);
        assert_eq!(groups.len(), 2);
        assert!(
            groups
                .iter()
                .all(|group| { group.visual_kind == DuplicateGroupVisualKind::Manual })
        );

        assert!(manual.unmerge(&[1]));
        assert_eq!(manual.len(), 1);
        assert_eq!(manual.groups()[0].media_ids, vec![3, 4]);

        let groups = rebuild(&mut manual, &mut candidates, 1_000, true);
        assert_eq!(groups.len(), 2);
        assert_eq!(manual_group(&groups).anchor_ms(), 10_200);
        let automatic = groups
            .iter()
            .find(|group| group.visual_kind != DuplicateGroupVisualKind::Manual)
            .expect("自动分组应恢复");
        assert_eq!(file_names(automatic), ["sea.mp4", "sea - copy.mp4"]);
        assert_eq!(automatic.visual_kind, DuplicateGroupVisualKind::SamePicture);
    }

    #[test]
    fn visual_difference_badge_follows_the_selected_picture_tolerance() {
        // 相差 6 位：相似度 91%，在 90% 容差下算相似，在 95% / 完全相同下算不同。
        let mut candidates = vec![
            candidate(1, "keep.mp4", 10_000, 900, Some(0)),
            candidate(2, "copy.mp4", 10_050, 800, Some(0x3F)),
        ];
        let automatic = group_with_picture_tolerance(&mut candidates, 1_000, true, 90);
        let same = automatic
            .iter()
            .find(|group| group.visual_kind == DuplicateGroupVisualKind::SamePicture)
            .expect("90% 下应成组");
        let keep = item_by_name(same, "keep.mp4");
        let copy = item_by_name(same, "copy.mp4");
        assert_eq!(image_similarity_percent(same, copy), Some(91));
        assert!(!is_visually_different_with_tolerance(same, copy, 90));
        assert!(is_visually_different_with_tolerance(same, copy, 95));
        assert!(is_visually_different_with_tolerance(same, copy, 100));
        assert!(!shows_visually_different_badge_with_tolerance(
            same, keep, 95
        ));
        assert!(shows_visually_different_badge_with_tolerance(
            same, copy, 100
        ));

        // 手动分组永远不显示「画面不同」标记，即使阈值收紧。
        let manual = DuplicateGroup {
            items: same.items.clone(),
            visual_kind: DuplicateGroupVisualKind::Manual,
        };
        assert!(!shows_visually_different_badge_with_tolerance(
            &manual, copy, 100
        ));
    }

    #[test]
    fn apply_to_without_manual_groups_returns_the_automatic_groups() {
        let mut candidates = four_videos();
        let automatic = group(&mut candidates, 1_000, true);
        let mut manual = ManualGroups::new();

        let groups = manual.apply_to(&automatic, &candidates);

        assert_eq!(groups, automatic);
    }
}

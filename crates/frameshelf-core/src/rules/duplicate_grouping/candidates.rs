use crate::models::{DuplicateCandidate, DuplicateGroup, DuplicateScanOptions, VideoDurationEntry};

use super::picture::group_with_picture_tolerance;

/// 返回那些与至少一个其他视频的时长差在 `max_tolerance_ms` 之内的视频，也就是唯一可能进入
/// 分组的视频。只有它们需要缩略图指纹；因此若一个文件夹里所有视频时长都不同，就不会产生任何
/// 缩略图开销，而被计算过指纹的视频对弹窗提供的每种容差都依然有效。
///
/// 旧版按引用比较条目并返回原条目引用（调用方随后把指纹写回这些条目）；这里接收可变切片并
/// 返回对应元素的可变引用，顺序与输入一致。返回的引用可用来写回 `visual_hash`。
pub fn pictures_that_could_be_comparable(
    entries: &mut [VideoDurationEntry],
    max_tolerance_ms: i64,
) -> Vec<&mut VideoDurationEntry> {
    let mut ordered: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.duration_ms > 0)
        .map(|(index, _)| index)
        .collect();

    ordered.sort_by(|&left, &right| {
        entries[left]
            .duration_ms
            .cmp(&entries[right].duration_ms)
            .then_with(|| entries[left].record.id.cmp(&entries[right].record.id))
    });

    let mut needed = vec![false; entries.len()];

    // 已按时长升序排序：某个视频与“时长差在容差内”的另一个视频相邻，当且仅当它与紧邻的
    // 前一项或后一项的时长差不超过容差。只需比较相邻两项；两两比较在时长全部相同的
    // 资源库里是 O(n²)（一万个视频约五千万次比较）。
    for pair in ordered.windows(2) {
        let (current, next) = (pair[0], pair[1]);
        if entries[next].duration_ms - entries[current].duration_ms <= max_tolerance_ms {
            needed[current] = true;
            needed[next] = true;
        }
    }

    entries
        .iter_mut()
        .enumerate()
        .filter(|(index, _)| needed[*index])
        .map(|(_, entry)| entry)
        .collect()
}

/// 基于一次查重结果构建候选，并用另一个容差重新分组，不访问磁盘。用于用户更改已打开弹窗的
/// 容差时。
///
/// 返回 `(分组, 候选)`，对应旧版的返回值和 `out candidates` 参数。返回的候选包含所有可用
/// 时长大于 0 的条目，其 `is_suggested_keep` 与最终分组一致。
pub fn regroup(
    entries: &[VideoDurationEntry],
    tolerance_ms: i64,
    compare_pictures: bool,
) -> (Vec<DuplicateGroup>, Vec<DuplicateCandidate>) {
    regroup_with_picture_tolerance(
        entries,
        tolerance_ms,
        compare_pictures,
        DuplicateScanOptions::DEFAULT_PICTURE_TOLERANCE_PERCENT,
    )
}

/// 与 [`regroup`] 相同，但可以指定画面相似度容差百分比（100 / 95 / 90）。
pub fn regroup_with_picture_tolerance(
    entries: &[VideoDurationEntry],
    tolerance_ms: i64,
    compare_pictures: bool,
    picture_tolerance_percent: i32,
) -> (Vec<DuplicateGroup>, Vec<DuplicateCandidate>) {
    let mut built: Vec<DuplicateCandidate> = entries
        .iter()
        .filter(|entry| entry.duration_ms > 0)
        .map(|entry| DuplicateCandidate {
            record: entry.record.clone(),
            duration_ms: entry.duration_ms,
            width: entry.width,
            height: entry.height,
            visual_hash: entry.visual_hash,
            is_suggested_keep: false,
        })
        .collect();

    let groups = group_with_picture_tolerance(
        &mut built,
        tolerance_ms,
        compare_pictures,
        picture_tolerance_percent,
    );

    (groups, built)
}

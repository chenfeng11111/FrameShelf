use std::cmp::Ordering;

use crate::models::{DuplicateCandidate, DuplicateGroup, DuplicateGroupVisualKind};

use super::keep::pick_keep_index;

/// 按时长给候选分组。分组从最短的成员开始，只纳入与该基准相差不超过 `tolerance_ms` 的视频，
/// 因此一串相邻时长差值都小于容差的视频不会连锁成一个大分组。没有可用时长的候选不会进入任何
/// 分组。分组至少需要两个成员；每个分组按时长排序，并带有建议保留的项。
///
/// 与旧版一样，本函数会先清除所有候选的 `is_suggested_keep`，再为最终分组中被建议保留的候选
/// 置为 `true`；分组中的成员是候选的克隆，标志与输入保持一致。负容差按 0 处理。
pub fn group_by_duration(
    candidates: &mut [DuplicateCandidate],
    tolerance_ms: i64,
) -> Vec<DuplicateGroup> {
    let partitions = partition_by_duration(candidates, tolerance_ms);

    partitions
        .iter()
        .map(|indices| {
            materialize_group(candidates, indices, DuplicateGroupVisualKind::NotCompared)
        })
        .collect()
}

pub(super) fn partition_by_duration(
    candidates: &mut [DuplicateCandidate],
    tolerance_ms: i64,
) -> Vec<Vec<usize>> {
    for candidate in candidates.iter_mut() {
        candidate.is_suggested_keep = false;
    }

    let tolerance = tolerance_ms.max(0);
    let mut ordered: Vec<usize> = candidates
        .iter()
        .enumerate()
        .filter(|(_, candidate)| candidate.duration_ms > 0)
        .map(|(index, _)| index)
        .collect();

    ordered.sort_by(|&left, &right| {
        candidates[left]
            .duration_ms
            .cmp(&candidates[right].duration_ms)
            .then_with(|| {
                compare_file_names(
                    &candidates[left].record.file_name,
                    &candidates[right].record.file_name,
                )
            })
            .then_with(|| candidates[left].record.id.cmp(&candidates[right].record.id))
    });

    let mut groups = Vec::new();
    let mut members: Vec<usize> = Vec::new();
    let mut anchor_ms = 0_i64;

    for index in ordered {
        if members.is_empty() {
            members.push(index);
            anchor_ms = candidates[index].duration_ms;
            continue;
        }

        if candidates[index].duration_ms - anchor_ms <= tolerance {
            members.push(index);
            continue;
        }

        flush_duration_members(candidates, &mut members, &mut groups);
        members.push(index);
        anchor_ms = candidates[index].duration_ms;
    }

    flush_duration_members(candidates, &mut members, &mut groups);
    groups
}

fn flush_duration_members(
    candidates: &mut [DuplicateCandidate],
    members: &mut Vec<usize>,
    groups: &mut Vec<Vec<usize>>,
) {
    if members.len() < 2 {
        members.clear();
        return;
    }

    if let Some(keep) = pick_keep_index(candidates, members.iter().copied()) {
        candidates[keep].is_suggested_keep = true;
    }

    groups.push(std::mem::take(members));
}

pub(super) fn materialize_group(
    candidates: &[DuplicateCandidate],
    indices: &[usize],
    visual_kind: DuplicateGroupVisualKind,
) -> DuplicateGroup {
    DuplicateGroup {
        items: indices
            .iter()
            .map(|&index| candidates[index].clone())
            .collect(),
        visual_kind,
    }
}

/// 对应旧版 `StringComparer.OrdinalIgnoreCase`。这里是按 Unicode 大写映射后的序数比较；
/// 与 .NET 逐 UTF-16 码元忽略大小写的比较在极端 Unicode 字符上可能有细微差异，对常用文件名
/// （包括 ASCII）一致。
fn compare_file_names(left: &str, right: &str) -> Ordering {
    left.to_uppercase().cmp(&right.to_uppercase())
}

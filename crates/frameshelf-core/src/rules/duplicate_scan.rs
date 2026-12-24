//! 按时长查重的规则（对应旧版 `ViewModels/DuplicateScanRules.cs`）。
//!
//! 这里是纯逻辑，因此分组逻辑无需资源库即可测试，弹窗在容差变化时也能对已有的候选重新分组，
//! 不必再次读取任何文件。

use std::cmp::Ordering;
use std::collections::HashMap;

use crate::models::{
    DuplicateCandidate, DuplicateGroup, DuplicateGroupVisualKind, DuplicateScanOptions,
    MediaLocationKind, VideoDurationEntry,
};

/// 与 `thumbnail_fingerprint::DEFAULT_SIMILARITY_THRESHOLD_PERCENT`（90%）保持一致。
/// 按约定规则模块之间不互相引用，因此这里保留同一数值。
const DEFAULT_PICTURE_TOLERANCE_PERCENT: i32 = 90;

/// 画面相似度容差选择框中的一个选项：最低相似度百分比与其显示文字。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PictureToleranceOption {
    /// 两个画面至少需要达到的相似度百分比。
    pub percent: i32,
    /// 显示在选择框中的文字。
    pub label: &'static str,
}

/// 画面相似度容差选项，按严格程度从高到低排列：完全相同、95%、90%。
pub const PICTURE_TOLERANCE_OPTIONS: [PictureToleranceOption; 3] = [
    PictureToleranceOption {
        percent: 100,
        label: "完全相同",
    },
    PictureToleranceOption {
        percent: 95,
        label: "95%",
    },
    PictureToleranceOption {
        percent: 90,
        label: "90%",
    },
];

/// 画面比对中仍算作相似的最低相似度百分比；默认 90%。
pub fn default_picture_tolerance_percent() -> i32 {
    DEFAULT_PICTURE_TOLERANCE_PERCENT
}

/// 弹窗初始使用的画面容差选项：与
/// [`DuplicateScanOptions::DEFAULT_PICTURE_TOLERANCE_PERCENT`] 匹配的选项。
pub fn default_picture_tolerance() -> PictureToleranceOption {
    PICTURE_TOLERANCE_OPTIONS
        .iter()
        .copied()
        .find(|option| option.percent == DuplicateScanOptions::DEFAULT_PICTURE_TOLERANCE_PERCENT)
        .unwrap_or(PICTURE_TOLERANCE_OPTIONS[PICTURE_TOLERANCE_OPTIONS.len() - 1])
}

/// 返回与给定百分比匹配的画面容差选项；没有完全匹配时返回不超过它的最大选项，
/// 小于最小选项时回退到最小选项（90%）。
pub fn resolve_picture_tolerance(percent: i32) -> PictureToleranceOption {
    if let Some(exact) = PICTURE_TOLERANCE_OPTIONS
        .iter()
        .copied()
        .find(|option| option.percent == percent)
    {
        return exact;
    }

    let mut best: Option<PictureToleranceOption> = None;

    for option in PICTURE_TOLERANCE_OPTIONS {
        if option.percent <= percent
            && best.map_or(true, |current| option.percent > current.percent)
        {
            best = Some(option);
        }
    }

    best.unwrap_or_else(|| {
        PICTURE_TOLERANCE_OPTIONS
            .iter()
            .copied()
            .min_by_key(|option| option.percent)
            .unwrap_or(PictureToleranceOption {
                percent: DEFAULT_PICTURE_TOLERANCE_PERCENT,
                label: "90%",
            })
    })
}

/// 容差选择框中的一个选项：允许的时长差与其显示文字。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DuplicateToleranceOption {
    /// 分组内最短与最长成员之间允许的最大差值（毫秒）。
    pub tolerance_ms: i64,
    /// 显示在选择框中的文字。
    pub label: &'static str,
}

/// 弹窗提供的容差选项，按容差升序排列；最大的一项为默认值。
pub const TOLERANCE_OPTIONS: [DuplicateToleranceOption; 6] = [
    DuplicateToleranceOption {
        tolerance_ms: 0,
        label: "严格相同",
    },
    DuplicateToleranceOption {
        tolerance_ms: 50,
        label: "±0.05 秒",
    },
    DuplicateToleranceOption {
        tolerance_ms: 100,
        label: "±0.1 秒",
    },
    DuplicateToleranceOption {
        tolerance_ms: 200,
        label: "±0.2 秒",
    },
    DuplicateToleranceOption {
        tolerance_ms: 500,
        label: "±0.5 秒",
    },
    DuplicateToleranceOption {
        tolerance_ms: 1_000,
        label: "±1 秒（推荐）",
    },
];

/// 弹窗初始使用的选项：与 [`DuplicateScanOptions::DEFAULT_TOLERANCE_MS`] 匹配的选项。
pub fn default_tolerance() -> DuplicateToleranceOption {
    TOLERANCE_OPTIONS
        .iter()
        .copied()
        .find(|option| option.tolerance_ms == DuplicateScanOptions::DEFAULT_TOLERANCE_MS)
        .unwrap_or(TOLERANCE_OPTIONS[0])
}

/// 弹窗提供的最大容差。若某个视频的时长与其他所有视频的差都超过该值，它永远进不了任何分组，
/// 因此其画面也无需比对。
pub fn max_tolerance_ms() -> i64 {
    TOLERANCE_OPTIONS
        .iter()
        .map(|option| option.tolerance_ms)
        .max()
        .unwrap_or(0)
}

/// 返回与给定容差匹配的选项；没有完全匹配时返回不超过它的最大选项。
///
/// 负值与其他小于最小容差的值回退到第一个选项（0 毫秒）。
pub fn resolve_tolerance(tolerance_ms: i64) -> DuplicateToleranceOption {
    if let Some(exact) = TOLERANCE_OPTIONS
        .iter()
        .copied()
        .find(|option| option.tolerance_ms == tolerance_ms)
    {
        return exact;
    }

    let mut best = TOLERANCE_OPTIONS[0];

    for option in TOLERANCE_OPTIONS {
        if option.tolerance_ms <= tolerance_ms && option.tolerance_ms >= best.tolerance_ms {
            best = option;
        }
    }

    best
}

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

/// 弹窗建议保留的组内成员：文件最大的那个，因为重新编码过的副本通常比原始文件小。大小相同时
/// 优先资源库内的副本而非外部引用，其次优先更早导入的那个，以保证选择稳定；最后按 id 升序。
///
/// 旧版在组为空时抛 `ArgumentException`；这里返回 `None`。
pub fn pick_suggested_keep(group: &[DuplicateCandidate]) -> Option<&DuplicateCandidate> {
    pick_keep_index(group, 0..group.len()).map(|index| &group[index])
}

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

/// 先按时长给候选分组，若比对过画面，再把每个时长分组按画面真正相互匹配的情况拆分。这样两个
/// 恰好时长相同但内容不同的片段会分成两个分组而不是一个，画面与任何其他视频都对不上的视频也
/// 会单独列出（[`DuplicateGroupVisualKind::SinglePicture`]），而不会消失。
///
/// 与旧版一样会更新候选的 `is_suggested_keep` 标记；返回的分组拥有成员的克隆。
///
/// 画面比对使用默认的 90% 相似度容差；需要指定容差时使用
/// [`group_with_picture_tolerance`]。
pub fn group(
    candidates: &mut [DuplicateCandidate],
    tolerance_ms: i64,
    compare_pictures: bool,
) -> Vec<DuplicateGroup> {
    group_with_picture_tolerance(
        candidates,
        tolerance_ms,
        compare_pictures,
        DEFAULT_PICTURE_TOLERANCE_PERCENT,
    )
}

/// 与 [`group`] 相同，但可以指定画面相似度容差百分比（100 / 95 / 90）。
pub fn group_with_picture_tolerance(
    candidates: &mut [DuplicateCandidate],
    tolerance_ms: i64,
    compare_pictures: bool,
    picture_tolerance_percent: i32,
) -> Vec<DuplicateGroup> {
    let duration_groups = partition_by_duration(candidates, tolerance_ms);

    if !compare_pictures {
        return duration_groups
            .iter()
            .map(|indices| {
                materialize_group(candidates, indices, DuplicateGroupVisualKind::NotCompared)
            })
            .collect();
    }

    let picture_tolerance_percent = resolve_picture_tolerance(picture_tolerance_percent).percent;
    let mut groups = Vec::new();

    for indices in duration_groups {
        if indices.len() < 2
            || indices
                .iter()
                .all(|&index| candidates[index].visual_hash.is_none())
        {
            groups.push(materialize_group(
                candidates,
                &indices,
                DuplicateGroupVisualKind::NotCompared,
            ));
            continue;
        }

        for &index in &indices {
            candidates[index].is_suggested_keep = false;
        }

        let (clusters, unknown) = cluster_hashed_indices(
            &indices,
            |index| candidates[index].visual_hash,
            picture_tolerance_percent,
        );

        for cluster in clusters {
            if cluster.len() >= 2 {
                if let Some(keep) = pick_keep_index(candidates, cluster.iter().copied()) {
                    candidates[keep].is_suggested_keep = true;
                }

                groups.push(materialize_group(
                    candidates,
                    &cluster,
                    DuplicateGroupVisualKind::SamePicture,
                ));
            } else {
                groups.push(materialize_group(
                    candidates,
                    &cluster,
                    DuplicateGroupVisualKind::SinglePicture,
                ));
            }
        }

        for index in unknown {
            groups.push(materialize_group(
                candidates,
                &[index],
                DuplicateGroupVisualKind::SinglePicture,
            ));
        }
    }

    groups
}

/// 把一个时长分组拆成若干画面簇。每个簇的第一个成员是它的基准，只有指纹与该基准相似的视频
/// 才会加入，因此「每个都跟下一个有点像」这种链式关系不会把不同场景并进同一个簇。没有指纹的
/// 成员无法比对，会单独列出。若某个时长分组里没有任何成员能算出指纹，则原样返回该分组，这样
/// 在完全没有缩略图可用时，打开画面比对也不会隐藏按时长判定的重复。
///
/// 成对的分组（真正的副本）排在前面，未能匹配的单张画面排在后面；未知指纹的画面也各自作为
/// 单张画面排在最后。
pub fn split_by_picture(group: DuplicateGroup) -> Vec<DuplicateGroup> {
    split_by_picture_with_tolerance(group, DEFAULT_PICTURE_TOLERANCE_PERCENT)
}

/// 与 [`split_by_picture`] 相同，但可以指定画面相似度容差百分比。
pub fn split_by_picture_with_tolerance(
    mut group: DuplicateGroup,
    picture_tolerance_percent: i32,
) -> Vec<DuplicateGroup> {
    if group.items.len() < 2 || group.items.iter().all(|item| item.visual_hash.is_none()) {
        return vec![group];
    }

    let picture_tolerance_percent = resolve_picture_tolerance(picture_tolerance_percent).percent;
    let mut items = std::mem::take(&mut group.items);

    for item in &mut items {
        item.is_suggested_keep = false;
    }

    let indices: Vec<usize> = (0..items.len()).collect();
    let (clusters, unknown) = cluster_hashed_indices(
        &indices,
        |index| items[index].visual_hash,
        picture_tolerance_percent,
    );

    for cluster in &clusters {
        if cluster.len() >= 2
            && let Some(keep) = pick_keep_index(&items, cluster.iter().copied())
        {
            items[keep].is_suggested_keep = true;
        }
    }

    let mut groups = Vec::with_capacity(clusters.len() + unknown.len());

    for cluster in clusters {
        let visual_kind = if cluster.len() >= 2 {
            DuplicateGroupVisualKind::SamePicture
        } else {
            DuplicateGroupVisualKind::SinglePicture
        };
        let group_items = cluster
            .into_iter()
            .map(|index| items[index].clone())
            .collect();

        groups.push(DuplicateGroup {
            items: group_items,
            visual_kind,
        });
    }

    for index in unknown {
        groups.push(DuplicateGroup {
            items: vec![items[index].clone()],
            visual_kind: DuplicateGroupVisualKind::SinglePicture,
        });
    }

    groups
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
        DEFAULT_PICTURE_TOLERANCE_PERCENT,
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

fn partition_by_duration(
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

fn materialize_group(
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

fn cluster_hashed_indices(
    indices: &[usize],
    hash_of: impl Fn(usize) -> Option<u64>,
    picture_tolerance_percent: i32,
) -> (Vec<Vec<usize>>, Vec<usize>) {
    let mut clusters: Vec<Vec<usize>> = Vec::new();
    let mut unknown = Vec::new();

    // 每个簇的锚点（首个成员）哈希，以及按“位段”建立的桶：把 64 位切成
    // `最大汉明距离 + 1` 段，汉明距离不超过该值的两个哈希至少有一段完全相同（抽屉原理），
    // 因此只需比较同桶里的锚点，而不是线性扫描全部簇。成员按创建顺序追加，所以桶内
    // 的簇下标升序；取“相似且下标最小”的簇与线性扫描 `position` 的结果完全一致。
    let block_count = max_hamming_distance(picture_tolerance_percent) + 1;
    let mut anchors: Vec<u64> = Vec::new();
    let mut buckets: HashMap<(usize, u64), Vec<usize>> = HashMap::new();

    for &item in indices {
        let Some(hash) = hash_of(item) else {
            unknown.push(item);
            continue;
        };

        let mut matching_cluster: Option<usize> = None;

        for key in block_keys(hash, block_count) {
            let Some(candidates) = buckets.get(&key) else {
                continue;
            };

            for &cluster_index in candidates {
                if matching_cluster.is_some_and(|best| cluster_index >= best) {
                    break;
                }
                if visual_hashes_are_similar(
                    anchors[cluster_index],
                    hash,
                    picture_tolerance_percent,
                ) {
                    matching_cluster = Some(cluster_index);
                    break;
                }
            }
        }

        if let Some(cluster_index) = matching_cluster {
            clusters[cluster_index].push(item);
        } else {
            let cluster_index = clusters.len();
            clusters.push(vec![item]);
            anchors.push(hash);
            for key in block_keys(hash, block_count) {
                buckets.entry(key).or_default().push(cluster_index);
            }
        }
    }

    // 成对的分组（真正的副本）排在前面；稳定排序保留相同大小的簇的创建顺序。
    clusters.sort_by_key(|cluster| std::cmp::Reverse(cluster.len()));

    (clusters, unknown)
}

/// 在给定相似度阈值下仍算相似的最大汉明距离（0–64）。
fn max_hamming_distance(threshold_percent: i32) -> usize {
    (0..=64usize)
        .take_while(|&distance| {
            let right = if distance == 0 {
                0
            } else {
                u64::MAX >> (64 - distance)
            };
            visual_hashes_are_similar(0, right, threshold_percent)
        })
        .last()
        .unwrap_or(0)
}

/// 把哈希切成 `block_count` 个互不重叠的位段，返回 `(段序号, 段值)`。
fn block_keys(hash: u64, block_count: usize) -> impl Iterator<Item = (usize, u64)> {
    (0..block_count).map(move |block| {
        let start = block * 64 / block_count;
        let end = (block + 1) * 64 / block_count;
        let width = end - start;
        let value = if width >= 64 {
            hash
        } else {
            (hash >> start) & ((1u64 << width) - 1)
        };
        (block, value)
    })
}

/// 按与 `thumbnail_fingerprint::similarity_percent` 相同的四舍五入规则把汉明距离换算为
/// 相似度百分比，再与容差阈值比较。规则模块之间不互相引用，因此这里保留同一公式。
fn visual_hashes_are_similar(left: u64, right: u64, threshold_percent: i32) -> bool {
    let matching_bits = 64 - (left ^ right).count_ones();
    let percent = (matching_bits * 100 + 32) / 64;
    percent as i32 >= threshold_percent
}

fn pick_keep_index(
    candidates: &[DuplicateCandidate],
    indices: impl IntoIterator<Item = usize>,
) -> Option<usize> {
    let mut iterator = indices.into_iter();
    let mut best = iterator.next()?;

    for index in iterator {
        if compare_keep_priority(&candidates[index], &candidates[best]) == Ordering::Less {
            best = index;
        }
    }

    Some(best)
}

/// 返回建议保留的优先顺序：`Less` 表示左侧更应保留。
///
/// 对应旧版 `OrderByDescending(SizeBytes).ThenBy(LocationKind == Referenced ? 1 : 0)
/// .ThenBy(ImportedAt).ThenBy(Id)`；完全相等时保留原先排在前面的元素。
fn compare_keep_priority(left: &DuplicateCandidate, right: &DuplicateCandidate) -> Ordering {
    right
        .record
        .size_bytes
        .cmp(&left.record.size_bytes)
        .then_with(|| location_rank(left).cmp(&location_rank(right)))
        .then_with(|| compare_imported_at(&left.record.imported_at, &right.record.imported_at))
        .then_with(|| left.record.id.cmp(&right.record.id))
}

fn location_rank(candidate: &DuplicateCandidate) -> u8 {
    match candidate.record.location_kind {
        MediaLocationKind::Library => 0,
        MediaLocationKind::Referenced => 1,
    }
}

/// 对应旧版 `StringComparer.OrdinalIgnoreCase`。这里是按 Unicode 大写映射后的序数比较；
/// 与 .NET 逐 UTF-16 码元忽略大小写的比较在极端 Unicode 字符上可能有细微差异，对常用文件名
/// （包括 ASCII）一致。
fn compare_file_names(left: &str, right: &str) -> Ordering {
    left.to_uppercase().cmp(&right.to_uppercase())
}

/// 比较两个 RFC 3339 时间戳表示的瞬时时刻（早者在前）。
///
/// 旧版字段为 `DateTimeOffset`，可直接按时间比较；Rust 侧保留 RFC 3339 文本，因此这里解析
/// 日期、时间、小数秒与偏移量后比较 UTC 时刻。无法解析的字符串退回按字符串序数比较。
fn compare_imported_at(left: &str, right: &str) -> Ordering {
    match (parse_timestamp(left), parse_timestamp(right)) {
        (Some(left), Some(right)) => left.cmp(&right),
        _ => left.cmp(right),
    }
}

/// 解析 RFC 3339 时间戳为 `(UTC 秒, 纳秒)`。
fn parse_timestamp(text: &str) -> Option<(i64, u32)> {
    let bytes = text.as_bytes();

    if bytes.len() < 19
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !matches!(bytes[10], b'T' | b't' | b' ')
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }

    let year = parse_ascii_digits(bytes, 0, 4)? as i64;
    let month = parse_ascii_digits(bytes, 5, 2)?;
    let day = parse_ascii_digits(bytes, 8, 2)?;
    let hour = parse_ascii_digits(bytes, 11, 2)?;
    let minute = parse_ascii_digits(bytes, 14, 2)?;
    let second = parse_ascii_digits(bytes, 17, 2)?;

    if !(1..=12).contains(&month)
        || day == 0
        || day > days_in_month(year, month)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }

    let mut index = 19;
    let mut nanos = 0_u32;

    if let Some(&byte) = bytes.get(index)
        && (byte == b'.' || byte == b',')
    {
        index += 1;
        let start = index;
        let mut scale = 100_000_000_u32;

        while let Some(&digit) = bytes.get(index) {
            if !digit.is_ascii_digit() {
                break;
            }

            if scale > 0 {
                nanos += u32::from(digit - b'0') * scale;
                scale /= 10;
            }

            index += 1;
        }

        if index == start {
            return None;
        }
    }

    let offset_seconds = match bytes.get(index).copied() {
        Some(b'Z') | Some(b'z') => {
            index += 1;

            if index != bytes.len() {
                return None;
            }

            0_i64
        }
        Some(sign) if sign == b'+' || sign == b'-' => {
            index += 1;
            let hours = parse_ascii_digits(bytes, index, 2)?;
            index += 2;

            if bytes.get(index) != Some(&b':') {
                return None;
            }

            index += 1;
            let minutes = parse_ascii_digits(bytes, index, 2)?;
            index += 2;

            if index != bytes.len() || hours > 23 || minutes > 59 {
                return None;
            }

            let sign = if sign == b'+' { 1_i64 } else { -1_i64 };
            sign * (i64::from(hours) * 3600 + i64::from(minutes) * 60)
        }
        _ => return None,
    };

    let days = days_from_civil(year, month, day);
    let seconds_of_day = i64::from(hour) * 3600 + i64::from(minute) * 60 + i64::from(second);
    let utc_seconds = days * 86_400 + seconds_of_day - offset_seconds;

    Some((utc_seconds, nanos))
}

fn parse_ascii_digits(bytes: &[u8], start: usize, length: usize) -> Option<u32> {
    let slice = bytes.get(start..start.checked_add(length)?)?;
    let mut value = 0_u32;

    for &byte in slice {
        if !byte.is_ascii_digit() {
            return None;
        }

        value = value * 10 + u32::from(byte - b'0');
    }

    Some(value)
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        _ => 0,
    }
}

/// 公历日期到 1970-01-01 起的天数（Howard Hinnant 算法，支持 0000–9999 年）。
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = year - if month <= 2 { 1 } else { 0 };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month = i64::from(month);
    let day = i64::from(day);
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;

    era * 146_097 + day_of_era - 719_468
}

#[cfg(test)]
mod tests {
    use super::{
        PICTURE_TOLERANCE_OPTIONS, TOLERANCE_OPTIONS, cluster_hashed_indices,
        default_picture_tolerance, default_picture_tolerance_percent, default_tolerance, group,
        group_by_duration, group_with_picture_tolerance, max_tolerance_ms, pick_suggested_keep,
        pictures_that_could_be_comparable, regroup, regroup_with_picture_tolerance,
        resolve_picture_tolerance, resolve_tolerance, split_by_picture, visual_hashes_are_similar,
    };
    use crate::models::{
        DuplicateCandidate, DuplicateGroup, DuplicateGroupVisualKind, DuplicateScanOptions,
        MediaKind, MediaLocationKind, MediaRecord, VideoDurationEntry,
    };

    const DEFAULT_TIME: &str = "2024-01-01T00:00:00.0000000+00:00";

    fn record_with(
        id: i64,
        file_name: &str,
        size_bytes: i64,
        location_kind: MediaLocationKind,
        imported_at: &str,
    ) -> MediaRecord {
        MediaRecord {
            id,
            location_kind,
            stored_path: file_name.to_owned(),
            folder: String::new(),
            file_name: file_name.to_owned(),
            kind: MediaKind::Video,
            size_bytes,
            last_write_time: DEFAULT_TIME.to_owned(),
            imported_at: imported_at.to_owned(),
            rating: 0,
        }
    }

    fn library_record(file_name: &str, size_bytes: i64) -> MediaRecord {
        record_with(
            0,
            file_name,
            size_bytes,
            MediaLocationKind::Library,
            DEFAULT_TIME,
        )
    }

    fn candidate(file_name: &str, duration_ms: i64) -> DuplicateCandidate {
        candidate_with(file_name, duration_ms, 100, None, None)
    }

    fn candidate_with(
        file_name: &str,
        duration_ms: i64,
        size_bytes: i64,
        record: Option<MediaRecord>,
        hash: Option<u64>,
    ) -> DuplicateCandidate {
        DuplicateCandidate {
            record: record.unwrap_or_else(|| library_record(file_name, size_bytes)),
            duration_ms,
            width: None,
            height: None,
            visual_hash: hash,
            is_suggested_keep: false,
        }
    }

    fn entry(file_name: &str, duration_ms: i64, size_bytes: i64) -> VideoDurationEntry {
        VideoDurationEntry {
            record: library_record(file_name, size_bytes),
            duration_ms,
            width: None,
            height: None,
            visual_hash: None,
        }
    }

    fn file_names(group: &DuplicateGroup) -> Vec<&str> {
        group
            .items
            .iter()
            .map(|item| item.record.file_name.as_str())
            .collect()
    }

    fn suggested_keep_names(group: &DuplicateGroup) -> Vec<&str> {
        group
            .items
            .iter()
            .filter(|item| item.is_suggested_keep)
            .map(|item| item.record.file_name.as_str())
            .collect()
    }

    #[test]
    fn groups_lengths_within_the_tolerance() {
        let mut candidates = vec![
            candidate("a.mp4", 600_000),
            candidate("b.mp4", 600_400),
            candidate("c.mp4", 601_200),
            candidate("d.mp4", 700_000),
        ];

        let groups = group_by_duration(&mut candidates, 1_000);

        // c（与锚点相差 1.2 s）不能自成一组，d 同样也是单独一个。
        assert_eq!(groups.len(), 1);
        assert_eq!(file_names(&groups[0]), ["a.mp4", "b.mp4"]);
        assert_eq!(groups[0].max_delta_ms(), 400);
    }

    #[test]
    fn does_not_chain_neighbours_into_one_group() {
        // 每个相邻项与前一个相差 0.9 s，但最后一个与锚点相差 1.8 s。
        let mut candidates = vec![
            candidate("a.mp4", 10_000),
            candidate("b.mp4", 10_900),
            candidate("c.mp4", 11_800),
        ];

        let groups = group_by_duration(&mut candidates, 1_000);

        assert_eq!(groups.len(), 1);
        assert_eq!(file_names(&groups[0]), ["a.mp4", "b.mp4"]);
        assert!(groups[0].max_delta_ms() <= 1_000);
    }

    #[test]
    fn difference_exactly_at_the_tolerance_belongs_to_the_group() {
        let mut candidates = vec![candidate("a.mp4", 10_000), candidate("b.mp4", 11_000)];

        let groups = group_by_duration(&mut candidates, 1_000);

        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].max_delta_ms(), 1_000);
        assert_eq!(groups[0].items.len(), 2);
    }

    #[test]
    fn zero_tolerance_only_groups_identical_lengths() {
        let mut candidates = vec![
            candidate("a.mp4", 10_000),
            candidate("b.mp4", 10_000),
            candidate("c.mp4", 10_001),
            candidate("d.mp4", 10_001),
        ];

        let groups = group_by_duration(&mut candidates, 0);

        assert_eq!(groups.len(), 2);
        assert!(groups.iter().all(|group| group.max_delta_ms() == 0));
        assert_eq!(file_names(&groups[0]), ["a.mp4", "b.mp4"]);
        assert_eq!(file_names(&groups[1]), ["c.mp4", "d.mp4"]);
    }

    #[test]
    fn videos_without_duration_and_lone_videos_are_left_out() {
        let mut candidates = vec![
            candidate("unknown.mp4", 0),
            candidate("alone.mp4", 50_000),
            candidate("a.mp4", 10_000),
            candidate("b.mp4", 10_100),
        ];

        let groups = group_by_duration(&mut candidates, 1_000);

        assert_eq!(groups.len(), 1);
        assert_eq!(file_names(&groups[0]), ["a.mp4", "b.mp4"]);
    }

    #[test]
    fn groups_are_ordered_by_length_and_members_of_a_group_too() {
        let mut candidates = vec![
            candidate("late-b.mp4", 90_000),
            candidate("early-b.mp4", 10_100),
            candidate("late-a.mp4", 90_200),
            candidate("early-a.mp4", 10_000),
        ];

        let groups = group_by_duration(&mut candidates, 1_000);

        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].anchor_ms(), 10_000);
        assert_eq!(groups[1].anchor_ms(), 90_000);
        assert_eq!(file_names(&groups[0]), ["early-a.mp4", "early-b.mp4"]);
        assert_eq!(file_names(&groups[1]), ["late-b.mp4", "late-a.mp4"]);
    }

    #[test]
    fn the_largest_file_is_suggested_to_keep() {
        let mut candidates = vec![
            candidate_with("small.mp4", 10_000, 100, None, None),
            candidate_with("large.mp4", 10_100, 900, None, None),
            candidate_with("middle.mp4", 10_200, 500, None, None),
        ];

        let groups = group_by_duration(&mut candidates, 1_000);

        assert_eq!(groups.len(), 1);
        assert_eq!(suggested_keep_names(&groups[0]), ["large.mp4"]);
    }

    #[test]
    fn equal_sizes_prefer_the_library_copy_and_then_the_oldest_import() {
        let imported_later = record_with(
            2,
            "lib-later.mp4",
            500,
            MediaLocationKind::Library,
            "2024-05-01T00:00:00.0000000+00:00",
        );
        let imported_earlier = record_with(
            3,
            "lib-earlier.mp4",
            500,
            MediaLocationKind::Library,
            "2024-02-01T00:00:00.0000000+00:00",
        );
        let referenced = record_with(
            4,
            "ref.mp4",
            500,
            MediaLocationKind::Referenced,
            "2023-01-01T00:00:00.0000000+00:00",
        );

        let mut candidates = vec![
            candidate_with("lib-later.mp4", 10_000, 500, Some(imported_later), None),
            candidate_with("lib-earlier.mp4", 10_100, 500, Some(imported_earlier), None),
            candidate_with("ref.mp4", 10_200, 500, Some(referenced), None),
        ];

        let groups = group_by_duration(&mut candidates, 1_000);

        assert_eq!(groups.len(), 1);
        assert_eq!(suggested_keep_names(&groups[0]), ["lib-earlier.mp4"]);
        let keep = groups[0]
            .items
            .iter()
            .find(|item| item.is_suggested_keep)
            .expect("one item should be suggested to keep");
        assert_eq!(keep.record.id, 3);
        assert_eq!(keep.record.location_kind, MediaLocationKind::Library);
    }

    #[test]
    fn imported_timestamps_compare_as_instants_and_ties_use_id() {
        let offset_utc = record_with(
            7,
            "a.mp4",
            500,
            MediaLocationKind::Library,
            "2024-02-01T00:00:00.0000000+00:00",
        );
        let same_instant = record_with(
            6,
            "b.mp4",
            500,
            MediaLocationKind::Library,
            "2024-02-01T08:00:00.0000000+08:00",
        );

        let group = vec![
            candidate_with("a.mp4", 10_000, 500, Some(offset_utc), None),
            candidate_with("b.mp4", 10_100, 500, Some(same_instant), None),
        ];

        let keep = pick_suggested_keep(&group).expect("non-empty group has a keep");
        assert_eq!(keep.record.id, 6);
    }

    #[test]
    fn respect_for_fractional_seconds_in_imported_timestamps() {
        let earlier_fraction = record_with(
            2,
            "a.mp4",
            500,
            MediaLocationKind::Library,
            "2024-02-01T00:00:00.4000000+00:00",
        );
        let later_fraction = record_with(
            1,
            "b.mp4",
            500,
            MediaLocationKind::Library,
            "2024-02-01T00:00:00.5000000+00:00",
        );

        let group = vec![
            candidate_with("a.mp4", 10_000, 500, Some(earlier_fraction), None),
            candidate_with("b.mp4", 10_100, 500, Some(later_fraction), None),
        ];

        let keep = pick_suggested_keep(&group).expect("non-empty group has a keep");
        assert_eq!(keep.record.id, 2);
    }

    #[test]
    fn regrouping_resets_the_suggested_keep_of_the_previous_run() {
        let entries = vec![entry("a.mp4", 10_000, 100), entry("b.mp4", 10_500, 900)];

        let (strict, strict_candidates) = regroup(&entries, 0, false);
        assert!(strict.is_empty());
        assert_eq!(strict_candidates.len(), 2);
        assert!(strict_candidates.iter().all(|item| !item.is_suggested_keep));

        let (loose, candidates) = regroup(&entries, 1_000, false);
        assert_eq!(candidates.len(), 2);
        assert_eq!(loose.len(), 1);
        assert_eq!(suggested_keep_names(&loose[0]), ["b.mp4"]);
        assert_eq!(
            candidates
                .iter()
                .filter(|item| item.is_suggested_keep)
                .map(|item| item.record.file_name.as_str())
                .collect::<Vec<_>>(),
            ["b.mp4"]
        );
    }

    #[test]
    fn resolve_tolerance_falls_back_to_the_closest_option_below() {
        assert_eq!(resolve_tolerance(1_000).tolerance_ms, 1_000);
        assert_eq!(resolve_tolerance(2_000).tolerance_ms, 1_000);
        assert_eq!(resolve_tolerance(-5).tolerance_ms, 0);
        assert_eq!(resolve_tolerance(50).tolerance_ms, 50);
        assert_eq!(resolve_tolerance(100).tolerance_ms, 100);
        assert_eq!(resolve_tolerance(75).tolerance_ms, 50);
        assert_eq!(resolve_tolerance(200).tolerance_ms, 200);
        assert_eq!(resolve_tolerance(300).tolerance_ms, 200);
        assert_eq!(resolve_tolerance(60_000).tolerance_ms, 1_000);
    }

    #[test]
    fn default_tolerance_is_one_second() {
        assert_eq!(
            DuplicateScanOptions::DEFAULT_TOLERANCE_MS,
            default_tolerance().tolerance_ms
        );
        assert_eq!(TOLERANCE_OPTIONS.len(), 6);
        assert_eq!(
            TOLERANCE_OPTIONS
                .iter()
                .map(|option| option.tolerance_ms)
                .collect::<Vec<_>>(),
            [0, 50, 100, 200, 500, 1_000]
        );
        assert_eq!(max_tolerance_ms(), 1_000);
        assert_eq!(
            TOLERANCE_OPTIONS
                .iter()
                .map(|option| option.tolerance_ms)
                .max(),
            Some(max_tolerance_ms())
        );
    }

    /// 线性扫描全部簇的参考实现（优化前的算法）。
    fn naive_cluster_hashed_indices(
        indices: &[usize],
        hash_of: impl Fn(usize) -> Option<u64>,
        picture_tolerance_percent: i32,
    ) -> (Vec<Vec<usize>>, Vec<usize>) {
        let mut clusters: Vec<Vec<usize>> = Vec::new();
        let mut unknown = Vec::new();

        for &item in indices {
            let Some(hash) = hash_of(item) else {
                unknown.push(item);
                continue;
            };

            let matching_cluster = clusters.iter().position(|cluster| {
                hash_of(cluster[0]).is_some_and(|anchor_hash| {
                    visual_hashes_are_similar(anchor_hash, hash, picture_tolerance_percent)
                })
            });

            match matching_cluster {
                Some(cluster_index) => clusters[cluster_index].push(item),
                None => clusters.push(vec![item]),
            }
        }

        clusters.sort_by_key(|cluster| std::cmp::Reverse(cluster.len()));
        (clusters, unknown)
    }

    /// 两两比较的参考实现（优化前的算法）。
    fn naive_comparable(entries: &[VideoDurationEntry], max_tolerance_ms: i64) -> Vec<bool> {
        let mut needed = vec![false; entries.len()];
        for left in 0..entries.len() {
            for right in (left + 1)..entries.len() {
                if entries[left].duration_ms > 0
                    && entries[right].duration_ms > 0
                    && (entries[left].duration_ms - entries[right].duration_ms).abs()
                        <= max_tolerance_ms
                {
                    needed[left] = true;
                    needed[right] = true;
                }
            }
        }
        needed
    }

    fn next_random(state: &mut u64) -> u64 {
        let mut value = *state;
        value ^= value >> 12;
        value ^= value << 25;
        value ^= value >> 27;
        *state = value;
        value.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    #[test]
    fn bucketed_clustering_matches_the_linear_scan() {
        for seed in 1..=300u64 {
            let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
            let count = (next_random(&mut state) % 48) as usize;
            // 少量“基准画面”加 0–8 个随机位翻转：既有近似重复，也有完全不同的画面。
            let bases: Vec<u64> = (0..4).map(|_| next_random(&mut state)).collect();
            let hashes: Vec<Option<u64>> = (0..count)
                .map(|_| {
                    if next_random(&mut state).is_multiple_of(6) {
                        return None;
                    }
                    let mut hash = bases[(next_random(&mut state) % 4) as usize];
                    for _ in 0..(next_random(&mut state) % 9) {
                        hash ^= 1u64 << (next_random(&mut state) % 64);
                    }
                    Some(hash)
                })
                .collect();
            let indices: Vec<usize> = (0..count).collect();

            for tolerance in [100, 95, 90] {
                let expected =
                    naive_cluster_hashed_indices(&indices, |index| hashes[index], tolerance);
                let actual = cluster_hashed_indices(&indices, |index| hashes[index], tolerance);
                assert_eq!(actual, expected, "seed {seed}, tolerance {tolerance}");
            }
        }
    }

    #[test]
    fn neighbour_scan_matches_the_pairwise_comparison() {
        for seed in 1..=200u64 {
            let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
            let count = (next_random(&mut state) % 40) as usize;
            let durations: Vec<i64> = (0..count)
                .map(|_| {
                    let roll = next_random(&mut state);
                    if roll.is_multiple_of(9) {
                        0
                    } else if roll.is_multiple_of(3) {
                        10_000
                    } else {
                        9_000 + (roll % 2_000) as i64
                    }
                })
                .collect();

            for tolerance in [0, 50, 1_000, -1] {
                let entries: Vec<VideoDurationEntry> = durations
                    .iter()
                    .enumerate()
                    .map(|(index, &duration_ms)| entry(&format!("v{index}.mp4"), duration_ms, 100))
                    .collect();
                let expected = naive_comparable(&entries, tolerance);

                let mut actual_entries = entries.clone();
                let needed_names: Vec<String> =
                    pictures_that_could_be_comparable(&mut actual_entries, tolerance)
                        .iter()
                        .map(|item| item.record.file_name.clone())
                        .collect();
                let needed: Vec<bool> = actual_entries
                    .iter()
                    .map(|candidate| needed_names.contains(&candidate.record.file_name))
                    .collect();

                assert_eq!(needed, expected, "seed {seed}, tolerance {tolerance}");
            }
        }
    }

    #[test]
    fn only_lengths_that_could_pair_within_the_largest_tolerance_need_a_picture() {
        let mut entries = vec![
            entry("a.mp4", 10_000, 100),
            entry("b.mp4", 10_500, 100),
            entry("lonely.mp4", 30_000, 100),
            entry("c.mp4", 60_000, 100),
            entry("d.mp4", 60_200, 100),
        ];

        let needed = pictures_that_could_be_comparable(&mut entries, max_tolerance_ms());
        let names: Vec<String> = needed
            .iter()
            .map(|entry| entry.record.file_name.clone())
            .collect();
        assert_eq!(names, ["a.mp4", "b.mp4", "c.mp4", "d.mp4"]);
        drop(needed);

        // 更窄的容差窗口只覆盖相差 0.2 s 的那一对。
        let narrow = pictures_that_could_be_comparable(&mut entries, 250);
        let names: Vec<String> = narrow
            .iter()
            .map(|entry| entry.record.file_name.clone())
            .collect();
        assert_eq!(names, ["c.mp4", "d.mp4"]);
    }

    #[test]
    fn a_long_group_is_split_into_groups_of_matching_pictures() {
        // 四个时长相近的视频，但分成两对：两个不同的片段，各自重复了一次。
        let mut candidates = vec![
            candidate_with("a1.mp4", 10_000, 100, None, Some(0)),
            candidate_with("a2.mp4", 10_100, 100, None, Some(0)),
            candidate_with("b1.mp4", 10_200, 100, None, Some(u64::MAX)),
            candidate_with("b2.mp4", 10_300, 100, None, Some(u64::MAX)),
        ];

        let groups = group(&mut candidates, 1_000, true);

        assert_eq!(groups.len(), 2);
        assert!(
            groups
                .iter()
                .all(|group| group.visual_kind == DuplicateGroupVisualKind::SamePicture)
        );
        assert_eq!(file_names(&groups[0]), ["a1.mp4", "a2.mp4"]);
        assert_eq!(file_names(&groups[1]), ["b1.mp4", "b2.mp4"]);
        assert!(
            groups
                .iter()
                .all(|group| suggested_keep_names(group).len() == 1)
        );
        assert!(
            groups
                .iter()
                .all(|group| (0..=1_000).contains(&group.max_delta_ms()))
        );
    }

    #[test]
    fn a_picture_that_matches_nothing_gets_its_own_group_and_is_not_suggested() {
        let mut candidates = vec![
            candidate_with("a1.mp4", 10_000, 100, None, Some(0)),
            candidate_with("a2.mp4", 10_100, 100, None, Some(0)),
            candidate_with("odd.mp4", 10_200, 100, None, Some(u64::MAX)),
            candidate_with("unknown.mp4", 10_300, 100, None, None),
        ];

        let groups = group(&mut candidates, 1_000, true);

        assert_eq!(groups.len(), 3);

        assert_eq!(groups[0].visual_kind, DuplicateGroupVisualKind::SamePicture);
        assert_eq!(groups[0].items.len(), 2);

        assert_eq!(
            groups[1].visual_kind,
            DuplicateGroupVisualKind::SinglePicture
        );
        assert_eq!(groups[1].items.len(), 1);
        assert_eq!(groups[1].items[0].record.file_name, "odd.mp4");
        assert!(!groups[1].items[0].is_suggested_keep);

        assert_eq!(
            groups[2].visual_kind,
            DuplicateGroupVisualKind::SinglePicture
        );
        assert_eq!(groups[2].items.len(), 1);
        assert_eq!(groups[2].items[0].record.file_name, "unknown.mp4");
        assert!(!groups[2].items[0].is_suggested_keep);
    }

    #[test]
    fn without_any_picture_the_length_group_is_kept_together() {
        let mut candidates = vec![
            candidate("a.mp4", 10_000),
            candidate("b.mp4", 10_100),
            candidate("c.mp4", 10_200),
        ];

        let groups = group(&mut candidates, 1_000, true);

        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].visual_kind, DuplicateGroupVisualKind::NotCompared);
        assert_eq!(groups[0].items.len(), 3);
        // 旧版原样返回按时长构建的分组，保留其建议保留项。
        assert_eq!(
            groups[0]
                .items
                .iter()
                .filter(|item| item.is_suggested_keep)
                .count(),
            1
        );
    }

    #[test]
    fn turning_the_picture_comparison_off_keeps_one_length_group() {
        let mut candidates = vec![
            candidate_with("a.mp4", 10_000, 100, None, Some(0)),
            candidate_with("b.mp4", 10_100, 100, None, Some(u64::MAX)),
        ];

        let groups = group(&mut candidates, 1_000, false);

        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].visual_kind, DuplicateGroupVisualKind::NotCompared);
        assert_eq!(groups[0].items.len(), 2);
    }

    #[test]
    fn negative_tolerance_behaves_like_zero() {
        let mut candidates = vec![
            candidate("a.mp4", 10_000),
            candidate("b.mp4", 10_000),
            candidate("c.mp4", 10_001),
        ];

        let groups = group_by_duration(&mut candidates, -5);

        assert_eq!(groups.len(), 1);
        assert_eq!(file_names(&groups[0]), ["a.mp4", "b.mp4"]);
    }

    #[test]
    fn equal_durations_sort_by_file_name_ignoring_case_then_id() {
        let mut candidates = vec![
            candidate_with(
                "A.mp4",
                10_000,
                100,
                Some(record_with(
                    2,
                    "A.mp4",
                    100,
                    MediaLocationKind::Library,
                    DEFAULT_TIME,
                )),
                None,
            ),
            candidate_with(
                "a.mp4",
                10_000,
                100,
                Some(record_with(
                    1,
                    "a.mp4",
                    100,
                    MediaLocationKind::Library,
                    DEFAULT_TIME,
                )),
                None,
            ),
            candidate_with(
                "b.mp4",
                10_000,
                100,
                Some(record_with(
                    3,
                    "b.mp4",
                    100,
                    MediaLocationKind::Library,
                    DEFAULT_TIME,
                )),
                None,
            ),
        ];

        let groups = group_by_duration(&mut candidates, 0);

        assert_eq!(groups.len(), 1);
        assert_eq!(file_names(&groups[0]), ["a.mp4", "A.mp4", "b.mp4"]);
    }

    #[test]
    fn empty_inputs_produce_no_groups_and_no_keep() {
        let mut empty: Vec<DuplicateCandidate> = Vec::new();
        assert!(group_by_duration(&mut empty, 1_000).is_empty());
        assert!(group(&mut empty, 1_000, true).is_empty());
        assert!(pick_suggested_keep(&[]).is_none());

        let (groups, candidates) = regroup(&[], 1_000, true);
        assert!(groups.is_empty());
        assert!(candidates.is_empty());
    }

    #[test]
    fn picture_clusters_match_the_anchor_and_do_not_chain() {
        // 0（a1）与 0x7（a2）相差 3 位（95%），可入同一簇；0xFFF（a3）与簇基准 0 相差
        // 12 位，虽然与 a2 只差 9 位，也不能链式并入。
        let mut candidates = vec![
            candidate_with("a1.mp4", 10_000, 100, None, Some(0)),
            candidate_with("a2.mp4", 10_100, 100, None, Some(0x7)),
            candidate_with("a3.mp4", 10_200, 100, None, Some(0xFFF)),
        ];

        let groups = group(&mut candidates, 1_000, true);

        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].visual_kind, DuplicateGroupVisualKind::SamePicture);
        assert_eq!(file_names(&groups[0]), ["a1.mp4", "a2.mp4"]);
        assert_eq!(suggested_keep_names(&groups[0]), ["a1.mp4"]);
        assert_eq!(
            groups[1].visual_kind,
            DuplicateGroupVisualKind::SinglePicture
        );
        assert_eq!(file_names(&groups[1]), ["a3.mp4"]);
        assert!(!groups[1].items[0].is_suggested_keep);
    }

    #[test]
    fn picture_tolerance_options_offer_identical_95_and_90_percent() {
        assert_eq!(default_picture_tolerance_percent(), 90);
        assert_eq!(
            DuplicateScanOptions::DEFAULT_PICTURE_TOLERANCE_PERCENT,
            default_picture_tolerance().percent
        );
        assert_eq!(
            PICTURE_TOLERANCE_OPTIONS
                .iter()
                .map(|option| (option.percent, option.label))
                .collect::<Vec<_>>(),
            [(100, "完全相同"), (95, "95%"), (90, "90%")]
        );
        assert_eq!(default_picture_tolerance().percent, 90);
        assert_eq!(resolve_picture_tolerance(100).percent, 100);
        assert_eq!(resolve_picture_tolerance(95).percent, 95);
        assert_eq!(resolve_picture_tolerance(90).percent, 90);
        assert_eq!(resolve_picture_tolerance(97).percent, 95);
        assert_eq!(resolve_picture_tolerance(93).percent, 90);
        assert_eq!(resolve_picture_tolerance(50).percent, 90);
        assert_eq!(resolve_picture_tolerance(120).percent, 100);
        assert_eq!(resolve_picture_tolerance(0).percent, 90);
    }

    #[test]
    fn picture_tolerance_controls_how_close_hashes_must_be() {
        // 与基准 0 相差的位数：a 0 位（100%）、b 3 位（95%）、c 4 位（94%）、
        // d 6 位（91%）、e 7 位（89%）；c / d / e 彼此也相差足够远，不会互相成组。
        let candidates_for = || {
            vec![
                candidate_with("base.mp4", 10_000, 100, None, Some(0)),
                candidate_with("a.mp4", 10_000, 100, None, Some(0)),
                candidate_with("b.mp4", 10_000, 100, None, Some(0x7)),
                candidate_with("c.mp4", 10_000, 100, None, Some(0xF)),
                candidate_with("d.mp4", 10_000, 100, None, Some(0x3F_0000)),
                candidate_with("e.mp4", 10_000, 100, None, Some(0x7F_0000_0000)),
            ]
        };

        let mut exact = candidates_for();
        let groups = group_with_picture_tolerance(&mut exact, 1_000, true, 100);
        let same = groups
            .iter()
            .find(|group| group.visual_kind == DuplicateGroupVisualKind::SamePicture)
            .expect("100% 只有完全相同才成组");
        assert_eq!(file_names(same), ["a.mp4", "base.mp4"]);
        assert_eq!(
            groups
                .iter()
                .filter(|group| group.visual_kind == DuplicateGroupVisualKind::SinglePicture)
                .count(),
            4
        );

        let mut near = candidates_for();
        let groups = group_with_picture_tolerance(&mut near, 1_000, true, 95);
        let same = groups
            .iter()
            .find(|group| group.visual_kind == DuplicateGroupVisualKind::SamePicture)
            .expect("95% 接受相差不超过 3 位的画面");
        assert_eq!(file_names(same), ["a.mp4", "b.mp4", "base.mp4"]);
        assert_eq!(
            groups
                .iter()
                .filter(|group| group.visual_kind == DuplicateGroupVisualKind::SinglePicture)
                .count(),
            3
        );

        let mut loose = candidates_for();
        let groups = group_with_picture_tolerance(&mut loose, 1_000, true, 90);
        let same = groups
            .iter()
            .find(|group| group.visual_kind == DuplicateGroupVisualKind::SamePicture)
            .expect("90% 接受相差不超过 6 位的画面");
        assert_eq!(
            file_names(same),
            ["a.mp4", "b.mp4", "base.mp4", "c.mp4", "d.mp4"]
        );
        assert_eq!(
            groups
                .iter()
                .filter(|group| group.visual_kind == DuplicateGroupVisualKind::SinglePicture)
                .count(),
            1
        );
    }

    #[test]
    fn regrouping_with_another_picture_tolerance_needs_no_rescan() {
        let mut entries = vec![entry("a.mp4", 10_000, 500), entry("b.mp4", 10_000, 400)];
        entries[0].visual_hash = Some(0);
        entries[1].visual_hash = Some(0x3F); // 相差 6 位（91%）

        let (strict, strict_candidates) =
            regroup_with_picture_tolerance(&entries, 1_000, true, 100);
        assert_ne!(strict[0].visual_kind, DuplicateGroupVisualKind::SamePicture);
        assert!(!strict_candidates.iter().any(|item| item.is_suggested_keep));

        let (near, _) = regroup_with_picture_tolerance(&entries, 1_000, true, 95);
        assert_ne!(near[0].visual_kind, DuplicateGroupVisualKind::SamePicture);

        let (loose, candidates) = regroup_with_picture_tolerance(&entries, 1_000, true, 90);
        assert_eq!(loose.len(), 1);
        assert_eq!(loose[0].visual_kind, DuplicateGroupVisualKind::SamePicture);
        assert_eq!(file_names(&loose[0]), ["a.mp4", "b.mp4"]);
        assert!(
            candidates
                .iter()
                .any(|item| item.is_suggested_keep && item.record.file_name == "a.mp4")
        );
    }

    #[test]
    fn split_by_picture_lists_singles_before_unknown_hashes() {
        let group = DuplicateGroup {
            items: vec![
                candidate_with("hashed.mp4", 10_000, 100, None, Some(42)),
                candidate("unknown.mp4", 10_100),
            ],
            visual_kind: DuplicateGroupVisualKind::NotCompared,
        };

        let groups = split_by_picture(group);

        assert_eq!(groups.len(), 2);
        assert_eq!(file_names(&groups[0]), ["hashed.mp4"]);
        assert_eq!(file_names(&groups[1]), ["unknown.mp4"]);
        assert!(
            groups
                .iter()
                .all(|group| group.visual_kind == DuplicateGroupVisualKind::SinglePicture)
        );
        assert!(groups.iter().all(|group| !group.items[0].is_suggested_keep));
    }

    #[test]
    fn split_by_picture_keeps_a_group_without_hashes_or_members_unchanged() {
        let mut existing = candidate("only.mp4", 10_000);
        existing.is_suggested_keep = true;
        let manual = DuplicateGroup {
            items: vec![existing],
            visual_kind: DuplicateGroupVisualKind::Manual,
        };

        let groups = split_by_picture(manual);

        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].visual_kind, DuplicateGroupVisualKind::Manual);
        assert!(groups[0].items[0].is_suggested_keep);
    }

    #[test]
    fn pictures_without_duration_are_never_needed() {
        let mut entries = vec![
            entry("unknown1.mp4", 0, 100),
            entry("unknown2.mp4", 0, 100),
            entry("a.mp4", 10_000, 100),
            entry("b.mp4", 10_000, 100),
        ];

        let needed = pictures_that_could_be_comparable(&mut entries, 1_000);
        let names: Vec<String> = needed
            .iter()
            .map(|entry| entry.record.file_name.clone())
            .collect();
        assert_eq!(names, ["a.mp4", "b.mp4"]);
    }
}

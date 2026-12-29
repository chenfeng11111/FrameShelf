use std::collections::HashMap;

use crate::models::{
    DuplicateCandidate, DuplicateGroup, DuplicateGroupVisualKind, DuplicateScanOptions,
};

use super::duration::{materialize_group, partition_by_duration};
use super::keep::pick_keep_index;
use super::tolerance::resolve_picture_tolerance;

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
        DuplicateScanOptions::DEFAULT_PICTURE_TOLERANCE_PERCENT,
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
    split_by_picture_with_tolerance(
        group,
        DuplicateScanOptions::DEFAULT_PICTURE_TOLERANCE_PERCENT,
    )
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

pub(super) fn cluster_hashed_indices(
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
pub(super) fn visual_hashes_are_similar(left: u64, right: u64, threshold_percent: i32) -> bool {
    let matching_bits = 64 - (left ^ right).count_ones();
    let percent = (matching_bits * 100 + 32) / 64;
    percent as i32 >= threshold_percent
}

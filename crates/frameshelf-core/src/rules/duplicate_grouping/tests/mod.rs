use super::picture::{cluster_hashed_indices, visual_hashes_are_similar};
use super::{
    PICTURE_TOLERANCE_OPTIONS, TOLERANCE_OPTIONS, default_picture_tolerance,
    default_picture_tolerance_percent, default_tolerance, group, group_by_duration,
    group_with_picture_tolerance, max_tolerance_ms, pick_suggested_keep,
    pictures_that_could_be_comparable, regroup, regroup_with_picture_tolerance,
    resolve_picture_tolerance, resolve_tolerance, split_by_picture,
};
use crate::models::{
    DuplicateCandidate, DuplicateGroup, DuplicateGroupVisualKind, DuplicateScanOptions, MediaKind,
    MediaLocationKind, MediaRecord, VideoDurationEntry,
};

mod candidates;
mod duration;
mod keep;
mod picture;
mod tolerance;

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

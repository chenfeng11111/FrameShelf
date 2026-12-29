use super::*;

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
            let expected = naive_cluster_hashed_indices(&indices, |index| hashes[index], tolerance);
            let actual = cluster_hashed_indices(&indices, |index| hashes[index], tolerance);
            assert_eq!(actual, expected, "seed {seed}, tolerance {tolerance}");
        }
    }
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

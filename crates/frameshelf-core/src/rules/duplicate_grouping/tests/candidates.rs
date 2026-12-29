use super::*;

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
fn regrouping_with_another_picture_tolerance_needs_no_rescan() {
    let mut entries = vec![entry("a.mp4", 10_000, 500), entry("b.mp4", 10_000, 400)];
    entries[0].visual_hash = Some(0);
    entries[1].visual_hash = Some(0x3F); // 相差 6 位（91%）

    let (strict, strict_candidates) = regroup_with_picture_tolerance(&entries, 1_000, true, 100);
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

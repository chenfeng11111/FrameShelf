use super::*;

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

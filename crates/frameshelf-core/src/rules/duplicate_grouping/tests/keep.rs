use super::*;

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

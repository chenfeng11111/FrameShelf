use super::*;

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

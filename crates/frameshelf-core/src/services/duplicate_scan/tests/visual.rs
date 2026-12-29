use super::*;

#[test]
fn visual_difference_badge_follows_the_selected_picture_tolerance() {
    // 相差 6 位：相似度 91%，在 90% 容差下算相似，在 95% / 完全相同下算不同。
    let mut candidates = vec![
        candidate(1, "keep.mp4", 10_000, 900, Some(0)),
        candidate(2, "copy.mp4", 10_050, 800, Some(0x3F)),
    ];
    let automatic = group_with_picture_tolerance(&mut candidates, 1_000, true, 90);
    let same = automatic
        .iter()
        .find(|group| group.visual_kind == DuplicateGroupVisualKind::SamePicture)
        .expect("90% 下应成组");
    let keep = item_by_name(same, "keep.mp4");
    let copy = item_by_name(same, "copy.mp4");
    assert_eq!(image_similarity_percent(same, copy), Some(91));
    assert!(!is_visually_different_with_tolerance(same, copy, 90));
    assert!(is_visually_different_with_tolerance(same, copy, 95));
    assert!(is_visually_different_with_tolerance(same, copy, 100));
    assert!(!shows_visually_different_badge_with_tolerance(
        same, keep, 95
    ));
    assert!(shows_visually_different_badge_with_tolerance(
        same, copy, 100
    ));

    // 手动分组永远不显示「画面不同」标记，即使阈值收紧。
    let manual = DuplicateGroup {
        items: same.items.clone(),
        visual_kind: DuplicateGroupVisualKind::Manual,
    };
    assert!(!shows_visually_different_badge_with_tolerance(
        &manual, copy, 100
    ));
}

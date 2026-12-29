use super::*;

// ---------------------------------------------------------------------
// 手动分组规则（移植自 DuplicateVideosDialogViewModelTests.cs 中不依赖界面的用例）
// ---------------------------------------------------------------------

/// 四个时长相近的视频：两个海洋片段的副本和两个森林片段的副本。
fn four_videos() -> Vec<DuplicateCandidate> {
    vec![
        candidate(1, "sea.mp4", 10_000, 900, Some(0)),
        candidate(2, "sea - copy.mp4", 10_100, 800, Some(0)),
        candidate(3, "forest.mp4", 10_200, 700, Some(u64::MAX)),
        candidate(4, "forest - copy.mp4", 10_300, 600, Some(u64::MAX)),
    ]
}

fn rebuild(
    manual: &mut ManualGroups,
    candidates: &mut [DuplicateCandidate],
    tolerance_ms: i64,
    compare_pictures: bool,
) -> Vec<DuplicateGroup> {
    let automatic = group(&mut *candidates, tolerance_ms, compare_pictures);
    manual.apply_to(&automatic, &*candidates)
}

fn manual_group(groups: &[DuplicateGroup]) -> &DuplicateGroup {
    let found: Vec<_> = groups
        .iter()
        .filter(|group| group.visual_kind == DuplicateGroupVisualKind::Manual)
        .collect();
    assert_eq!(found.len(), 1, "应恰好有一个手动分组");
    found[0]
}

#[test]
fn a_manual_group_stays_at_the_position_of_its_topmost_row() {
    let mut candidates = four_videos();
    let mut manual = ManualGroups::new();

    // 第二行（10.1 秒）与第三行（10.2 秒）合并：合并组应停在第二行的位置，即第一条剩余项之后。
    assert!(manual.merge_selected(&[2, 3]));

    let groups = rebuild(&mut manual, &mut candidates, 1_000, true);

    assert_eq!(groups.len(), 3);
    assert_eq!(groups[0].items[0].record.file_name, "sea.mp4");
    assert!(groups[1].visual_kind == DuplicateGroupVisualKind::Manual);
    assert_eq!(file_names(&groups[1]), ["sea - copy.mp4", "forest.mp4"]);
    assert_eq!(groups[2].items[0].record.file_name, "forest - copy.mp4");
    assert_eq!(manual.groups()[0].keep_id, 2);
}

#[test]
fn merging_the_first_rows_keeps_the_group_at_the_top() {
    let mut candidates = four_videos();
    let mut manual = ManualGroups::new();

    // 第一行参与合并时，合并组回到列表最上面。
    assert!(manual.merge_selected(&[1, 3]));

    let groups = rebuild(&mut manual, &mut candidates, 1_000, true);

    assert_eq!(groups.len(), 3);
    assert!(groups[0].visual_kind == DuplicateGroupVisualKind::Manual);
    assert_eq!(file_names(&groups[0]), ["sea.mp4", "forest.mp4"]);
    assert_eq!(manual.groups()[0].keep_id, 1);
}

#[test]
fn merging_rows_makes_one_manual_group_out_of_different_pictures() {
    let mut candidates = four_videos();
    let mut manual = ManualGroups::new();

    let automatic = group(&mut candidates, 1_000, true);
    assert_eq!(automatic.len(), 2);

    assert!(manual.merge_selected(&[2, 3]));
    let groups = manual.apply_to(&automatic, &candidates);

    let merged = manual_group(&groups);
    assert_eq!(merged.visual_kind, DuplicateGroupVisualKind::Manual);
    assert_eq!(file_names(merged), ["sea - copy.mp4", "forest.mp4"]);

    // 较大的文件会被保留；另一个即使封面不同，也会保留其副本身份。
    let keep = merged
        .items
        .iter()
        .find(|item| item.is_suggested_keep)
        .expect("应有一个保留项");
    assert_eq!(keep.record.file_name, "sea - copy.mp4");

    let copy = merged
        .items
        .iter()
        .find(|item| !item.is_suggested_keep)
        .expect("应有一个非保留项");
    assert_eq!(copy.record.file_name, "forest.mp4");

    // 两者封面明显不同，但手动组内不再显示「画面不同」标记。
    assert_eq!(image_similarity_percent(merged, copy), Some(0));
    assert!(is_visually_different(merged, copy));
    assert!(!shows_visually_different_badge(merged, copy));
    assert!(!shows_visually_different_badge(merged, keep));

    let same_items_without_manual_kind = DuplicateGroup {
        items: merged.items.clone(),
        visual_kind: DuplicateGroupVisualKind::NotCompared,
    };
    assert!(shows_visually_different_badge(
        &same_items_without_manual_kind,
        copy
    ));

    // 两个画面配对剩下的条目仍然可见，各自独立且不带「保留」标记：
    // 它们的组里已经没有副本了。
    assert_eq!(groups.len(), 3);
    let singles: Vec<_> = groups
        .iter()
        .filter(|group| group.visual_kind == DuplicateGroupVisualKind::SinglePicture)
        .collect();
    assert_eq!(singles.len(), 2);
    assert!(singles.iter().all(|single| {
        single.items.len() == 1 && single.items.iter().all(|item| !item.is_suggested_keep)
    }));
}

#[test]
fn choosing_another_copy_to_keep_swaps_which_one_is_removed() {
    let mut candidates = four_videos();
    let mut manual = ManualGroups::new();

    assert!(manual.merge_selected(&[2, 3]));
    let groups = rebuild(&mut manual, &mut candidates, 1_000, true);
    let merged = manual_group(&groups);
    assert_eq!(item_by_name(merged, "sea - copy.mp4").record.id, {
        let keep = merged
            .items
            .iter()
            .find(|item| item.is_suggested_keep)
            .unwrap();
        keep.record.id
    });

    // 自动分组里的成员不能设为保留项；只有手动分组的成员可以。
    assert!(!manual.set_keep(1));
    assert!(manual.set_keep(3));
    assert!(!manual.set_keep(999));

    let groups = rebuild(&mut manual, &mut candidates, 1_000, true);
    let merged = manual_group(&groups);
    let keep = merged
        .items
        .iter()
        .find(|item| item.is_suggested_keep)
        .expect("应有一个保留项");
    let removed = merged
        .items
        .iter()
        .find(|item| !item.is_suggested_keep)
        .expect("应有一个非保留项");

    assert_eq!(keep.record.file_name, "forest.mp4");
    assert_eq!(removed.record.file_name, "sea - copy.mp4");
    assert_eq!(manual.groups()[0].keep_id, 3);
}

#[test]
fn dissolving_a_manual_group_restores_the_automatic_groups() {
    let mut candidates = four_videos();
    let mut manual = ManualGroups::new();

    assert!(manual.merge_selected(&[2, 3]));
    let groups = rebuild(&mut manual, &mut candidates, 1_000, true);
    let merged = manual_group(&groups);
    let selected_id = merged.items[0].record.id;

    assert!(manual.unmerge(&[selected_id]));
    assert!(manual.is_empty());
    assert!(!manual.unmerge(&[selected_id]));

    let groups = rebuild(&mut manual, &mut candidates, 1_000, true);
    assert_eq!(groups.len(), 2);
    assert!(
        groups
            .iter()
            .all(|group| { group.visual_kind == DuplicateGroupVisualKind::SamePicture })
    );
    assert!(
        !groups
            .iter()
            .any(|group| group.visual_kind == DuplicateGroupVisualKind::Manual)
    );
}

#[test]
fn a_manual_group_survives_a_tolerance_change() {
    let mut candidates = four_videos();
    let mut manual = ManualGroups::new();

    assert!(manual.merge_selected(&[2, 3]));
    rebuild(&mut manual, &mut candidates, 1_000, true);

    // 严格容差不会按任何时长分组，但手动创建的分组依然保留。
    let groups = rebuild(&mut manual, &mut candidates, 0, true);

    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].visual_kind, DuplicateGroupVisualKind::Manual);
    assert_eq!(groups[0].items.len(), 2);
    assert_eq!(groups[0].items[0].record.file_name, "sea - copy.mp4");
    assert_eq!(groups[0].items[1].record.file_name, "forest.mp4");
}

#[test]
fn a_manual_group_survives_a_rescan_and_repositions_with_the_new_candidates() {
    let mut candidates = four_videos();
    let mut manual = ManualGroups::new();

    assert!(manual.merge_selected(&[2, 3]));
    let groups = rebuild(&mut manual, &mut candidates, 1_000, true);
    assert_eq!(manual_group(&groups).anchor_ms(), 10_100);

    // 重新扫描得到一批新的候选：手动组按媒体 id 保留，位置与保留项不变。
    let mut rescanned = four_videos();
    let automatic = group(&mut rescanned, 1_000, true);
    let groups = manual.apply_to(&automatic, &rescanned);
    assert_eq!(groups.len(), 3);
    let merged = manual_group(&groups);
    assert_eq!(merged.anchor_ms(), 10_100);
    assert_eq!(file_names(merged), ["sea - copy.mp4", "forest.mp4"]);
    assert_eq!(manual.groups()[0].keep_id, 2);

    // 构造一个包含三项、并明确指定了保留项的手动组，然后重新扫描时让原保留项消失：
    // 分组仍应保留，并按规则重新挑选保留项，同时按组内新的最短时长重新定位到最上面。
    let mut manual = ManualGroups::new();
    let mut candidates = four_videos();
    assert!(manual.merge_selected(&[1, 2, 3]));
    rebuild(&mut manual, &mut candidates, 1_000, true);
    assert_eq!(manual.groups()[0].keep_id, 1);
    assert!(manual.set_keep(2));
    rebuild(&mut manual, &mut candidates, 1_000, true);
    assert_eq!(manual.groups()[0].keep_id, 2);

    let mut without_copy = four_videos();
    without_copy.retain(|item| item.record.id != 2);
    let automatic = group(&mut without_copy, 1_000, true);
    let groups = manual.apply_to(&automatic, &without_copy);

    assert_eq!(groups.len(), 2);
    let merged = manual_group(&groups);
    assert_eq!(merged.anchor_ms(), 10_000);
    assert_eq!(file_names(merged), ["sea.mp4", "forest.mp4"]);
    assert_eq!(manual.groups()[0].keep_id, 1);
    assert!(item_by_name(merged, "sea.mp4").is_suggested_keep);
    assert!(!item_by_name(merged, "forest.mp4").is_suggested_keep);

    let leftover = groups
        .iter()
        .find(|group| group.visual_kind == DuplicateGroupVisualKind::SinglePicture)
        .expect("另一个画面剩余一项");
    assert_eq!(file_names(leftover), ["forest - copy.mp4"]);
    assert!(!leftover.items[0].is_suggested_keep);

    // 候选进一步减少到手动组只剩一个成员时，这种分组会消失。
    let mut without_forest = four_videos();
    without_forest.retain(|item| item.record.id != 3);
    let automatic = group(&mut without_forest, 1_000, true);
    let groups = manual.apply_to(&automatic, &without_forest);
    assert!(manual.is_empty());
    assert!(
        !groups
            .iter()
            .any(|group| group.visual_kind == DuplicateGroupVisualKind::Manual)
    );
    assert_eq!(groups.len(), 2);
}

#[test]
fn merging_again_preserves_a_chosen_keep_inside_the_selection() {
    let mut candidates = four_videos();
    let mut manual = ManualGroups::new();

    assert!(!manual.merge_selected(&[1]));
    assert!(manual.is_empty());

    assert!(manual.merge_selected(&[2, 3]));
    rebuild(&mut manual, &mut candidates, 1_000, true);
    assert!(manual.set_keep(3));
    rebuild(&mut manual, &mut candidates, 1_000, true);
    assert_eq!(manual.groups()[0].keep_id, 3);

    // 对同一组选中的行再次合并，保留用户此前选定的副本。
    assert!(manual.merge_selected(&[2, 3]));
    let groups = rebuild(&mut manual, &mut candidates, 1_000, true);
    let merged = manual_group(&groups);
    assert!(item_by_name(merged, "forest.mp4").is_suggested_keep);
    assert!(!item_by_name(merged, "sea - copy.mp4").is_suggested_keep);
    assert_eq!(manual.groups()[0].keep_id, 3);
}

#[test]
fn unmerging_removes_only_groups_containing_the_selected_rows() {
    let mut candidates = four_videos();
    let mut manual = ManualGroups::new();

    assert!(manual.merge_selected(&[1, 2]));
    assert!(manual.merge_selected(&[3, 4]));
    assert_eq!(manual.len(), 2);

    let groups = rebuild(&mut manual, &mut candidates, 1_000, true);
    assert_eq!(groups.len(), 2);
    assert!(
        groups
            .iter()
            .all(|group| { group.visual_kind == DuplicateGroupVisualKind::Manual })
    );

    assert!(manual.unmerge(&[1]));
    assert_eq!(manual.len(), 1);
    assert_eq!(manual.groups()[0].media_ids, vec![3, 4]);

    let groups = rebuild(&mut manual, &mut candidates, 1_000, true);
    assert_eq!(groups.len(), 2);
    assert_eq!(manual_group(&groups).anchor_ms(), 10_200);
    let automatic = groups
        .iter()
        .find(|group| group.visual_kind != DuplicateGroupVisualKind::Manual)
        .expect("自动分组应恢复");
    assert_eq!(file_names(automatic), ["sea.mp4", "sea - copy.mp4"]);
    assert_eq!(automatic.visual_kind, DuplicateGroupVisualKind::SamePicture);
}

#[test]
fn apply_to_without_manual_groups_returns_the_automatic_groups() {
    let mut candidates = four_videos();
    let automatic = group(&mut candidates, 1_000, true);
    let mut manual = ManualGroups::new();

    let groups = manual.apply_to(&automatic, &candidates);

    assert_eq!(groups, automatic);
}

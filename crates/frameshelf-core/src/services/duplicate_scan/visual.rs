use crate::models::{DuplicateCandidate, DuplicateGroup, DuplicateGroupVisualKind};
use crate::rules::duplicate_grouping::{
    default_picture_tolerance_percent, resolve_picture_tolerance,
};
use crate::rules::thumbnail_fingerprint;

/// 该行与所属分组保留项的画面相似百分比。
///
/// 对应旧版 `DuplicateItemViewModel.ImageSimilarityPercent`：单独列出的画面（或画面未知、
/// 分组为空）返回 `None`；否则与组内建议保留项（没有标记时取第一项）的指纹比较。
pub fn image_similarity_percent(
    group: &DuplicateGroup,
    candidate: &DuplicateCandidate,
) -> Option<i32> {
    if group.visual_kind == DuplicateGroupVisualKind::SinglePicture {
        return None;
    }

    let keep = group
        .items
        .iter()
        .find(|item| item.is_suggested_keep)
        .or_else(|| group.items.first())?;
    let hash = candidate.visual_hash?;
    let keep_hash = keep.visual_hash?;

    Some(thumbnail_fingerprint::similarity_percent(hash, keep_hash))
}

/// 该行的画面是否已知且与组内保留项明显不同（低于给定相似度容差）。
///
/// 对应旧版 `DuplicateItemViewModel.IsVisuallyDifferent`，但阈值改为按设置传入。
pub fn is_visually_different_with_tolerance(
    group: &DuplicateGroup,
    candidate: &DuplicateCandidate,
    picture_tolerance_percent: i32,
) -> bool {
    let threshold = resolve_picture_tolerance(picture_tolerance_percent).percent;
    image_similarity_percent(group, candidate).is_some_and(|percent| percent < threshold)
}

/// 使用默认 90% 画面相似度容差判断该行是否与组内保留项明显不同。
pub fn is_visually_different(group: &DuplicateGroup, candidate: &DuplicateCandidate) -> bool {
    is_visually_different_with_tolerance(group, candidate, default_picture_tolerance_percent())
}

/// 该行是否应显示红色的「画面不同」标记。
///
/// 对应旧版 `DuplicateItemViewModel.ShowVisuallyDifferentBadge`：手动合并的分组不显示，
/// 因为用户合并这些视频时已经知道它们的封面并不一致。
pub fn shows_visually_different_badge_with_tolerance(
    group: &DuplicateGroup,
    candidate: &DuplicateCandidate,
    picture_tolerance_percent: i32,
) -> bool {
    group.visual_kind != DuplicateGroupVisualKind::Manual
        && is_visually_different_with_tolerance(group, candidate, picture_tolerance_percent)
}

/// 使用默认 90% 画面相似度容差判断该行是否应显示「画面不同」标记。
pub fn shows_visually_different_badge(
    group: &DuplicateGroup,
    candidate: &DuplicateCandidate,
) -> bool {
    shows_visually_different_badge_with_tolerance(
        group,
        candidate,
        default_picture_tolerance_percent(),
    )
}

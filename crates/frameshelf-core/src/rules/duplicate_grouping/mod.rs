//! 按时长查重的规则（对应旧版 `ViewModels/DuplicateScanRules.cs`）。
//!
//! 这里是纯逻辑，因此分组逻辑无需资源库即可测试，弹窗在容差变化时也能对已有的候选重新分组，
//! 不必再次读取任何文件。

mod candidates;
mod duration;
mod keep;
mod picture;
mod tolerance;

#[cfg(test)]
mod tests;

pub use candidates::{pictures_that_could_be_comparable, regroup, regroup_with_picture_tolerance};
pub use duration::group_by_duration;
pub use keep::pick_suggested_keep;
pub use picture::{
    group, group_with_picture_tolerance, split_by_picture, split_by_picture_with_tolerance,
};
pub use tolerance::{
    DuplicateToleranceOption, PICTURE_TOLERANCE_OPTIONS, PictureToleranceOption, TOLERANCE_OPTIONS,
    default_picture_tolerance, default_picture_tolerance_percent, default_tolerance,
    max_tolerance_ms, resolve_picture_tolerance, resolve_tolerance,
};

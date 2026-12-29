//! 基于时长的查重扫描与手动分组规则。
//!
//! 对应旧版 `Services/DuplicateScanService.cs`（以及 `IDuplicateScanService.cs`），并把
//! `ViewModels/DuplicateVideosDialogViewModel.cs` 中与界面无关的手动分组规则下沉为纯逻辑。
//!
//! 查重先补齐范围内从未分析过的视频时长，再读取候选视频的缩略图指纹，最后做时长与画面两级
//! 分组。所有失败都会在结果中报告而不会让扫描失败：损坏的视频不影响其他视频的分组；取消时
//! 已测量的内容会保留在资源库中，并返回 [`crate::Error::Cancelled`]。
//!
//! 服务是同步阻塞 API：取消通过 [`crate::cancel::CancelToken`] 轮询，进度通过回调报告。

mod durations;
mod fingerprints;
mod manual_groups;
mod orchestration;
mod progress;
mod visual;

#[cfg(test)]
mod tests;

pub use manual_groups::{ManualGroup, ManualGroups};
pub use orchestration::scan;
pub use visual::{
    image_similarity_percent, is_visually_different, is_visually_different_with_tolerance,
    shows_visually_different_badge, shows_visually_different_badge_with_tolerance,
};

//! 全局 AppState（资源库、浏览、预览、标签、对话框与长任务状态）。

/// Phase 0 最小状态：仅用于验证 Rune 窗口、三栏占位视图与 headless 测试。
#[derive(Debug, Default)]
pub struct AppState {
    /// 当前选中的占位面板（0 = 左栏，1 = 中栏，2 = 右栏）。
    pub active_pane: usize,
}

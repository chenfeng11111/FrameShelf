//! FrameShelf 应用入口与组合根：窗口注册、后台任务接线与 CLI 参数。
//!
//! Phase 0：以最小 Rune 窗口验证固定 revision 的 Rune 依赖、三栏占位视图与 headless 冒烟测试。

#![forbid(unsafe_code)]

use frameshelf_ui::app_state::AppState;
use frameshelf_ui::views::main_window;
use rune::AppSpec;

fn main() {
    rune::run(AppSpec::<AppState> {
        ..AppSpec::new(
            "FrameShelf",
            (1280.0, 800.0),
            AppState::default,
            main_window,
        )
    });
}

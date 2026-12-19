//! Phase 0 Spike 1 入口：`rune-ui-spike`（假浏览界面）。
//!
//! 运行窗口：`cargo run --bin rune-ui-spike`
//! Headless 截图/元素树：`cargo run --bin rune-ui-spike -- --snap out.png --tree out.json --scene thumbs`

#![forbid(unsafe_code)]

fn main() {
    rune::run(rune_ui_spike::spec(
        "FrameShelf · Rune 界面原型（Spike 1）",
        rune_ui_spike::WINDOW_SIZE,
    ));
}

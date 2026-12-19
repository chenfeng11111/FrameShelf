//! Spike 1 性能测量：10,000 条目的虚拟化假浏览界面，在 headless Runtime 中测量
//! 滚动 / Ctrl+滚轮缩放的单帧耗时、挂载卡片数与缩略图缓存量级。
//!
//! 用法：
//!   cargo run --bin rune-ui-perf -- [--frames N] [--zoom N] [--pause-ms M]

use std::time::{Duration, Instant};

use rune::{Mods, WheelEvent};
use rune_ui_spike::ratios::row_pitch;
use rune_ui_spike::thumbs::{THUMB_H, THUMB_W};
use rune_ui_spike::{ITEM_COUNT, headless};

const DT: f64 = 1.0 / 60.0;

fn mounted_cards(rt: &rune::Runtime<rune_ui_spike::AppState>) -> usize {
    rt.elements()
        .into_iter()
        .filter_map(|e| e.key)
        .filter(|k| {
            k.strip_prefix("card-")
                .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        })
        .count()
}

fn mounted_rows(rt: &rune::Runtime<rune_ui_spike::AppState>) -> usize {
    rt.elements()
        .into_iter()
        .filter_map(|e| e.key)
        .filter(|k| k.starts_with("grid-row-"))
        .count()
}

fn summary(mut ms: Vec<f64>) -> (f64, f64, f64, f64) {
    ms.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = ms.len().max(1);
    let avg = ms.iter().sum::<f64>() / n as f64;
    let p50 = ms[(n - 1) / 2];
    let p95 = ms[((n as f64 * 0.95).floor() as usize).min(n - 1)];
    let max = ms[n - 1];
    (avg, p50, p95, max)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut frames = 360usize;
    let mut zoom_iters = 30usize;
    let mut pause_ms = 0u64;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--frames" => {
                frames = args
                    .get(i + 1)
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(frames);
                i += 1;
            }
            "--zoom" => {
                zoom_iters = args
                    .get(i + 1)
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(zoom_iters);
                i += 1;
            }
            "--pause-ms" => {
                pause_ms = args.get(i + 1).and_then(|v| v.parse().ok()).unwrap_or(0);
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }

    let build_profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let mut rt = headless((1280.0, 800.0));
    let t0 = Instant::now();
    rt.frame(0.0);
    let first_frame_ms = t0.elapsed().as_secs_f64() * 1000.0;
    for _ in 0..12 {
        rt.frame(DT);
    }

    // 预热：等待当前可见条目的异步缩略图基本返回
    let warm_start = Instant::now();
    let mut warm_frames = 0usize;
    while warm_start.elapsed() < Duration::from_secs(4) {
        rt.frame(DT);
        warm_frames += 1;
        if rt.state.thumbs.pending_len() == 0 && rt.state.thumbs.len() >= 20 {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }

    println!(
        "profile={build_profile} window=1280x800 scale=1.0 items={ITEM_COUNT} cols={}",
        rt.state.cols
    );
    println!(
        "first_frame_ms={first_frame_ms:.3} warm_frames={warm_frames} warm_thumbs={} spawned={} pending={}",
        rt.state.thumbs.len(),
        rt.state.thumbs.spawned,
        rt.state.thumbs.pending_len()
    );
    println!(
        "initial mounted_cards={} mounted_rows={} elements={} layout_nodes={} ratios: left={:.4} right={:.4} cols={}",
        mounted_cards(&rt),
        mounted_rows(&rt),
        rt.elements().len(),
        rt.stats.layout_nodes,
        rt.state.left_ratio,
        rt.state.right_ratio,
        rt.state.cols,
    );

    // ── 滚动：每帧一次滚轮 + 一次 frame ────────────────────────────────────────
    let (gx, gy) = rt.find("grid-scroll").expect("grid-scroll");
    let offset_before = rt.scroll_offset_f64("grid-scroll").unwrap().1;
    let mut scroll_ms = Vec::with_capacity(frames);
    let mut max_cards = 0usize;
    let mut max_rows = 0usize;
    let mut max_elements = 0usize;
    for f in 0..frames {
        // 持续向下滚动（步长在 40–88 pt 间变化，模拟连续滚轮/触控板）
        let dy = -(40.0 + (f % 4) as f32 * 16.0);
        let start = Instant::now();
        rt.wheel(gx, gy, dy);
        rt.frame(DT);
        scroll_ms.push(start.elapsed().as_secs_f64() * 1000.0);
        if f % 10 == 0 {
            max_cards = max_cards.max(mounted_cards(&rt));
            max_rows = max_rows.max(mounted_rows(&rt));
            max_elements = max_elements.max(rt.elements().len());
        }
    }
    let settle_start = Instant::now();
    let mut settle_frames = 0usize;
    for _ in 0..180 {
        settle_frames += 1;
        if !rt.frame(DT) {
            break;
        }
    }
    let settle_ms = settle_start.elapsed().as_secs_f64() * 1000.0;
    let offset_after = rt.scroll_offset_f64("grid-scroll").unwrap().1;
    let (avg, p50, p95, max) = summary(scroll_ms);
    println!(
        "scroll frames={frames} avg_ms={avg:.3} p50_ms={p50:.3} p95_ms={p95:.3} max_ms={max:.3} \
         max_mounted_cards={max_cards} max_mounted_rows={max_rows} max_elements={max_elements} \
         offset_before={offset_before:.1} offset_after={offset_after:.1} settle_frames={settle_frames} settle_ms={settle_ms:.1}"
    );
    println!(
        "scroll_thumbs loaded={} accepted={} evicted={} spawned={} stale_dropped={} stale_pending_dropped={} pending={}",
        rt.state.thumbs.len(),
        rt.state.thumbs.accepted,
        rt.state.thumbs.evicted,
        rt.state.thumbs.spawned,
        rt.state.thumbs.stale_dropped,
        rt.state.thumbs.stale_pending_dropped,
        rt.state.thumbs.pending_len(),
    );

    // ── 缩放到中部偏移处，再交替 Ctrl+滚轮 放大/缩小 ───────────────────────────
    let mid_offset = 80.0 * f64::from(row_pitch(rt.state.cols));
    rt.update(|_, tx| tx.scroll_to_instant("grid-scroll", 0.0, mid_offset as f32));
    for _ in 0..10 {
        rt.frame(DT);
    }
    let mut zoom_ms = Vec::with_capacity(zoom_iters);
    let mut zoom_max_cards = 0usize;
    let mut stale_zooms = 0usize;
    for f in 0..zoom_iters {
        let dir = if f % 2 == 0 { -100.0 } else { 100.0 };
        let start = Instant::now();
        rt.wheel_event(WheelEvent::new(0.0, dir).mods(Mods::CTRL).at(gx, gy));
        rt.frame(DT);
        zoom_ms.push(start.elapsed().as_secs_f64() * 1000.0);
        if f % 3 == 0 {
            zoom_max_cards = zoom_max_cards.max(mounted_cards(&rt));
        }
        if rt.state.last_action.starts_with("缩放") {
            stale_zooms += 1;
        }
    }
    let (zavg, zp50, zp95, zmax) = summary(zoom_ms);
    let offset_after_zoom = rt.scroll_offset_f64("grid-scroll").unwrap().1;
    println!(
        "zoom frames={zoom_iters} avg_ms={zavg:.3} p50_ms={zp50:.3} p95_ms={zp95:.3} max_ms={zmax:.3} \
         cols_after={} max_mounted_cards={zoom_max_cards} offset_after={offset_after_zoom:.1} zoom_actions={stale_zooms}",
        rt.state.cols
    );
    println!(
        "final cache_thumbs={} cache_cap={} cache_rgba_bytes={} evicted={} stale_dropped={} layout_nodes={} elements={}",
        rt.state.thumbs.len(),
        rt.state.thumbs.cap(),
        rt.state.thumbs.len() * (THUMB_W * THUMB_H * 4) as usize,
        rt.state.thumbs.evicted,
        rt.state.thumbs.stale_dropped,
        rt.stats.layout_nodes,
        rt.elements().len(),
    );
    println!("pid={}", std::process::id());
    if pause_ms > 0 {
        println!("PEAK_READY");
        use std::io::Write;
        let _ = std::io::stdout().flush();
        std::thread::sleep(Duration::from_millis(pause_ms));
    }
}

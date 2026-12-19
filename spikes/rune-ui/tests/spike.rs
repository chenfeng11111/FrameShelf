//! Spike 1 headless 集成测试：用 `App::headless_runtime` 驱动假浏览界面，覆盖
//! 比例拖拽/缩放、虚拟化只挂载可见行、缩放保持顶部条目、中文 TextInput/IME、
//! 右键菜单、模态弹窗与尺寸记忆、共享状态第二窗口、键盘路由焦点归属。

use std::time::{Duration, Instant};

use rune::{Ime, InputCause, Key, KeyEvent, Mods, PopupEntry, PopupMenuError, Runtime, WheelEvent};
use rune_ui_spike::ratios::{
    self, DEFAULT_DIALOG_H, DEFAULT_DIALOG_W, DEFAULT_LEFT, DEFAULT_RIGHT, DEFAULT_TOP,
    MAX_ITEMS_PER_ROW, MAX_SIDE, MIN_CENTER_PX, MIN_DIALOG_H, MIN_DIALOG_W, MIN_ITEMS_PER_ROW,
    MIN_LEFT_PX, MIN_MIDDLE, MIN_RIGHT_PX,
};
use rune_ui_spike::state::SPEED_OPTIONS;
use rune_ui_spike::thumbs::{ThumbMessage, fake_rgba};
use rune_ui_spike::{AppState, DIALOG_KEY, ITEM_COUNT, SECOND_WINDOW_KEY, headless};

const DT: f64 = 1.0 / 60.0;

fn frame(rt: &mut Runtime<AppState>) {
    rt.frame(DT);
}

fn settle(rt: &mut Runtime<AppState>, n: usize) {
    for _ in 0..n {
        rt.frame(DT);
    }
}

fn key(rt: &mut Runtime<AppState>, key: Key) {
    rt.key(KeyEvent::from(key));
    rt.frame(DT);
}

fn key_mods(rt: &mut Runtime<AppState>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(DT);
}

fn focused(rt: &Runtime<AppState>) -> Option<String> {
    rt.presented_focus_key().map(str::to_owned)
}

fn elem_text(rt: &Runtime<AppState>, key: &str) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .and_then(|e| e.text.or(e.label).or(e.accessible_name))
}

fn rect(rt: &Runtime<AppState>, key: &str) -> [f32; 4] {
    rt.presented(key)
        .unwrap_or_else(|| panic!("missing presented element {key}"))
        .0
}

fn mounted_cards(rt: &Runtime<AppState>) -> Vec<usize> {
    rt.elements()
        .into_iter()
        .filter_map(|e| e.key)
        .filter_map(|k| {
            k.strip_prefix("card-")
                .and_then(|s| s.parse::<usize>().ok())
        })
        .collect()
}

fn mounted_rows(rt: &Runtime<AppState>) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter_map(|e| e.key)
        .filter(|k| k.starts_with("grid-row-"))
        .collect()
}

fn drag(rt: &mut Runtime<AppState>, key: &str, dx: f32, dy: f32) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.frame(DT);
    let steps = 8;
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        rt.pointer_move(x + dx * t, y + dy * t);
        rt.frame(DT);
    }
    rt.pointer_up(x + dx, y + dy);
    rt.frame(DT);
}

fn wait_for_thumbs(rt: &mut Runtime<AppState>, want: usize, timeout: Duration) -> usize {
    let deadline = Instant::now() + timeout;
    loop {
        rt.frame(DT);
        let loaded = rt.state.thumbs.len();
        if loaded >= want || Instant::now() >= deadline {
            return loaded;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 1. 三栏 + 上下分区比例布局、分隔线拖拽、窗口缩放、最小宽度约束
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn layout_drag_writes_ratios_resize_restores_proportions_and_min_widths_hold() {
    let mut rt = headless((1280.0, 800.0));
    rt.frame(0.0);
    let pane_total = rt.state.layout_probe.pane_total.get();
    assert!(
        (pane_total - (1280.0 - 2.0 * ratios::WINDOW_PAD - 2.0 * ratios::SPLITTER)).abs() < 0.01
    );

    let left0 = rect(&rt, "pane-left-top")[2];
    let center0 = rect(&rt, "pane-center");
    let right0 = rect(&rt, "pane-right-top")[2];
    assert!(
        (left0 as f64 / pane_total as f64 - DEFAULT_LEFT).abs() < 0.002,
        "left0={left0} total={pane_total}"
    );
    assert!(
        (right0 as f64 / pane_total as f64 - DEFAULT_RIGHT).abs() < 0.002,
        "right0={right0} total={pane_total}"
    );
    let cx = rect(&rt, "pane-center")[0];
    assert!(rect(&rt, "pane-left-top")[0] < cx && cx < rect(&rt, "pane-right-top")[0]);
    assert!(
        (rect(&rt, "pane-center")[2] as f64 / pane_total as f64
            - (1.0 - DEFAULT_LEFT - DEFAULT_RIGHT))
            .abs()
            < 0.003
    );

    // 旧版默认上下比例 0.6：右栏预览与详情高度
    let col_h = rt.state.layout_probe.column_height.get();
    let right_split = ratios::vertical_layout(col_h, DEFAULT_TOP);
    let preview = rect(&rt, "pane-right-top");
    let details = rect(&rt, "pane-right-bottom");
    assert!(
        (preview[3] - right_split.top).abs() < 0.75,
        "preview h={} expected {}",
        preview[3],
        right_split.top
    );
    assert!((details[3] - right_split.bottom).abs() < 0.75);
    assert!(preview[1] < details[1]);

    // 拖拽左分隔线 +100px：实时换算比例并写回状态与“设置”
    let start_left = rt.state.left_ratio;
    drag(&mut rt, "split-left", 100.0, 0.0);
    let expected_left = start_left + 100.0 / f64::from(pane_total);
    assert!(
        (rt.state.left_ratio - expected_left).abs() < 0.004,
        "left {} expected {}",
        rt.state.left_ratio,
        expected_left
    );
    assert!((rt.state.persisted["leftColumnRatio"] - rt.state.left_ratio).abs() < 1e-9);
    let left1 = rect(&rt, "pane-left-top")[2];
    let center1 = rect(&rt, "pane-center")[2];
    assert!(
        (left1 - left0 - 100.0).abs() < 2.0,
        "left width {left0} -> {left1}"
    );
    assert!(
        (center0[2] - center1 - 100.0).abs() < 2.0,
        "center width {} -> {center1}",
        center0[2]
    );

    // 拖拽右分隔线 -80px：右栏变宽（右分隔线向左拖）
    let start_right = rt.state.right_ratio;
    drag(&mut rt, "split-right", -80.0, 0.0);
    let expected_right = start_right + 80.0 / f64::from(pane_total);
    assert!(
        (rt.state.right_ratio - expected_right).abs() < 0.004,
        "right {} expected {}",
        rt.state.right_ratio,
        expected_right
    );
    assert!((rt.state.persisted["rightColumnRatio"] - rt.state.right_ratio).abs() < 1e-9);

    // 拖拽右栏内部水平分隔线 +40px：rightTopRatio 增加 40 / avail
    let start_top = rt.state.right_top_ratio;
    let avail = rt.state.layout_probe.right_avail.get();
    drag(&mut rt, "split-right-h", 0.0, 40.0);
    assert!(
        (rt.state.right_top_ratio - (start_top + 40.0 / f64::from(avail))).abs() < 0.01,
        "top ratio {}",
        rt.state.right_top_ratio
    );
    assert!((rt.state.persisted["rightTopRatio"] - rt.state.right_top_ratio).abs() < 1e-9);
    let preview2 = rect(&rt, "pane-right-top");
    assert!(
        (preview2[3] - preview[3] - 40.0).abs() < 2.5,
        "preview h {} -> {}",
        preview[3],
        preview2[3]
    );

    // 拖拽左栏内部水平分隔线 -30px
    let start_left_top = rt.state.left_top_ratio;
    let left_avail = rt.state.layout_probe.left_avail.get();
    drag(&mut rt, "split-left-h", 0.0, -30.0);
    assert!(
        (rt.state.left_top_ratio - (start_left_top - 30.0 / f64::from(left_avail))).abs() < 0.01
    );
    assert!((rt.state.persisted["leftTopRatio"] - rt.state.left_top_ratio).abs() < 1e-9);

    // 拖过头：比例被夹取（侧栏 <= 0.85，中间栏 >= 0.10），不会回退默认值
    drag(&mut rt, "split-left", 4000.0, 0.0);
    assert!(
        rt.state.left_ratio <= MAX_SIDE + 1e-9,
        "left={}",
        rt.state.left_ratio
    );
    assert!(rt.state.left_ratio + rt.state.right_ratio <= 1.0 - MIN_MIDDLE + 1e-9);
    drag(&mut rt, "split-right", 5000.0, 0.0);
    assert!(rt.state.right_ratio >= ratios::MIN_SIDE - 1e-9);
    assert!(rt.state.right_ratio <= MAX_SIDE + 1e-9);

    // 设定已知比例后放大窗口：三栏宽度按同一比例还原
    rt.update(|s, _| {
        s.left_ratio = 0.25;
        s.right_ratio = 0.30;
        s.persist_layout();
    });
    rt.set_viewport((1600.0, 1000.0), 1.0);
    rt.frame(0.0);
    let total_wide = rt.state.layout_probe.pane_total.get();
    assert!((total_wide - (1600.0 - 16.0 - 16.0)).abs() < 0.01);
    let lw = rect(&rt, "pane-left-top")[2];
    let cw = rect(&rt, "pane-center")[2];
    let rw = rect(&rt, "pane-right-top")[2];
    assert!(
        (lw as f64 / total_wide as f64 - 0.25).abs() < 0.002,
        "lw={lw}"
    );
    assert!(
        (cw as f64 / total_wide as f64 - 0.45).abs() < 0.002,
        "cw={cw}"
    );
    assert!(
        (rw as f64 / total_wide as f64 - 0.30).abs() < 0.002,
        "rw={rw}"
    );

    // 缩小窗口到 900x600：仍保持比例且满足最小宽度
    rt.set_viewport((900.0, 600.0), 1.0);
    rt.frame(0.0);
    let total_small = rt.state.layout_probe.pane_total.get();
    let lw = rect(&rt, "pane-left-top")[2];
    assert!(
        (lw as f64 / total_small as f64 - 0.25).abs() < 0.003,
        "lw={lw} total={total_small}"
    );
    assert!(lw >= MIN_LEFT_PX - 1.0);

    // 极窄窗口 640x480：最小宽度约束生效（左 160 / 中 280 / 右 200）
    rt.set_viewport((640.0, 480.0), 1.0);
    rt.frame(0.0);
    let layout = ratios::column_layout(640.0, 0.25, 0.30);
    assert!(
        layout.left >= MIN_LEFT_PX
            && layout.center >= MIN_CENTER_PX
            && layout.right >= MIN_RIGHT_PX
    );
    let narrow_left = rect(&rt, "pane-left-top")[2];
    let narrow_center = rect(&rt, "pane-center")[2];
    let narrow_right = rect(&rt, "pane-right-top")[2];
    assert!(narrow_left >= MIN_LEFT_PX - 1.0, "left={narrow_left}");
    assert!(
        narrow_center >= MIN_CENTER_PX - 1.0,
        "center={narrow_center}"
    );
    assert!(narrow_right >= MIN_RIGHT_PX - 1.0, "right={narrow_right}");
}

// ─────────────────────────────────────────────────────────────────────────────
// 2. 缩略图虚拟化网格：10,000 条、只挂载可见行、异步 Pixels + LRU + 过期丢弃
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn virtual_grid_mounts_only_visible_rows_and_scrolls_over_10000_items() {
    let mut rt = headless((1280.0, 800.0));
    rt.frame(0.0);
    settle(&mut rt, 12);

    let cards = mounted_cards(&rt);
    assert!(!cards.is_empty(), "visible cards should be mounted");
    assert!(
        cards.len() < 600,
        "only visible/overscan cards should be mounted, got {} of {}",
        cards.len(),
        ITEM_COUNT
    );
    assert!(cards.contains(&0), "first card should be mounted at top");
    let rows = mounted_rows(&rt);
    assert!(!rows.is_empty());
    assert!(rows.len() < 120, "mounted rows = {} ({rows:?})", rows.len());
    assert!(
        !rt.state.visible_rows.is_empty(),
        "on_visible_rows reported {:?}",
        rt.state.visible_rows
    );
    assert!(
        rt.elements().len() < 3000,
        "element tree should stay small: {}",
        rt.elements().len()
    );

    // 后台任务真实生成 RGBA → poll 写回 Pixels → 视图重建
    let loaded = wait_for_thumbs(&mut rt, 12, Duration::from_secs(5));
    assert!(
        loaded >= 12,
        "async thumbs loaded={loaded} spawned={} pending={}",
        rt.state.thumbs.spawned,
        rt.state.thumbs.pending_len()
    );
    assert!(rt.state.thumbs.spawned > 0);
    assert!(rt.state.thumbs.get(0).is_some(), "item 0 pixels cached");
    assert_eq!(rt.state.thumbs.get(0).unwrap().size(), (64, 48));
    settle(&mut rt, 4);
    // 加载完成后占位文本消失（被 Pixels 元素替代）
    assert!(
        elem_text(&rt, "thumb-0").is_some() || rt.find("thumb-0").is_some(),
        "thumb-0 should be present"
    );

    // 滚轮滚动到很靠后的位置：只挂载新的可见行，旧的 card-0 被卸载
    let (x, y) = rt.find("grid-scroll").unwrap();
    let before = rt.scroll_offset_f64("grid-scroll").unwrap().1;
    for _ in 0..30 {
        rt.wheel(x, y, -120.0);
        rt.frame(DT);
    }
    for _ in 0..240 {
        if !rt.frame(DT) {
            break;
        }
    }
    let after = rt.scroll_offset_f64("grid-scroll").unwrap().1;
    assert!(
        after > before + 1000.0,
        "wheel scroll offset {before} -> {after}"
    );
    let cards_after = mounted_cards(&rt);
    assert!(!cards_after.is_empty());
    assert!(
        cards_after.len() < 600,
        "mounted after scroll = {}",
        cards_after.len()
    );
    let min_idx = cards_after.iter().min().copied().unwrap();
    assert!(
        min_idx > 0,
        "card-0 should be unmounted after scrolling; min mounted = {min_idx}"
    );
    assert!(!cards_after.contains(&0), "card-0 is no longer mounted");
    assert!(rt.elements().len() < 3000);

    // 继续在多个滚动位置检查挂载数量恒定在可见窗口量级
    for step in 0..5 {
        rt.update(|_, tx| {
            let y = 1000.0 * (step + 1) as f32;
            tx.scroll_to_instant("grid-scroll", 0.0, y);
        });
        settle(&mut rt, 6);
        let cards = mounted_cards(&rt);
        assert!(!cards.is_empty());
        assert!(cards.len() < 600, "step {step}: mounted {}", cards.len());
    }
}

#[test]
fn app_async_pipeline_drops_stale_and_superseded_thumb_results() {
    let mut rt = headless((1280.0, 800.0));
    rt.frame(0.0);
    // 用未被请求的条目 4321 做确定性过期测试：登记请求 → 取消 → 旧结果到达
    let mut old_token = 0u64;
    rt.update(|s, _| {
        old_token = s.thumbs.issue(4321).expect("issue for item 4321");
        s.thumbs.cancel_all();
    });
    rt.state
        .thumb_tx
        .send(ThumbMessage {
            item: 4321,
            token: old_token,
            rgba: fake_rgba(4321),
        })
        .unwrap();
    frame(&mut rt);
    assert!(
        !rt.state.thumbs.contains(4321),
        "stale result must not enter cache"
    );
    assert!(
        rt.state.thumbs.stale_dropped >= 1,
        "stale_dropped={}",
        rt.state.thumbs.stale_dropped
    );

    // 重新请求拿到新 token；旧 token 仍然迟到被丢弃，新 token 被接受
    let mut new_token = 0u64;
    rt.update(|s, _| {
        new_token = s.thumbs.issue(4321).expect("re-issue for item 4321");
    });
    assert_ne!(old_token, new_token);
    rt.state
        .thumb_tx
        .send(ThumbMessage {
            item: 4321,
            token: old_token,
            rgba: fake_rgba(4321),
        })
        .unwrap();
    frame(&mut rt);
    assert!(!rt.state.thumbs.contains(4321));
    assert!(rt.state.thumbs.pending_token(4321) == Some(new_token));
    rt.state
        .thumb_tx
        .send(ThumbMessage {
            item: 4321,
            token: new_token,
            rgba: fake_rgba(4321),
        })
        .unwrap();
    frame(&mut rt);
    assert!(
        rt.state.thumbs.contains(4321),
        "current result accepted into LRU"
    );
    assert_eq!(rt.state.thumbs.get(4321).unwrap().size(), (64, 48));
    assert_eq!(rt.state.thumbs.pending_token(4321), None);
}

// ─────────────────────────────────────────────────────────────────────────────
// 3. Ctrl+滚轮缩放：每行 2–10 条可调，并保持顶部条目位置
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn ctrl_wheel_zoom_keeps_top_item_and_clamps_to_2_10_columns() {
    let mut rt = headless((1280.0, 800.0));
    rt.frame(0.0);
    settle(&mut rt, 6);
    assert_eq!(rt.state.cols, 5);

    let pitch5 = ratios::row_pitch(5);
    let target = 100.0 * f64::from(pitch5);
    rt.update(|_, tx| tx.scroll_to_instant("grid-scroll", 0.0, target as f32));
    settle(&mut rt, 8);
    let off = rt.scroll_offset_f64("grid-scroll").unwrap().1;
    assert!((off - target).abs() < 1.0, "offset {off} vs {target}");
    let top_item = (off / f64::from(pitch5)).floor() as usize * 5;
    assert_eq!(top_item, 500);

    let (gx, gy) = rt.find("grid-scroll").unwrap();
    let scroll_rect = rect(&rt, "grid-scroll");
    assert!(
        (rect(&rt, "card-500")[1] - scroll_rect[1]).abs() < 2.0,
        "item 500 starts at viewport top"
    );

    // Ctrl+滚轮向上 = 放大 = 每行条目减少（5 → 4）
    rt.wheel_event(WheelEvent::new(0.0, -100.0).mods(Mods::CTRL).at(gx, gy));
    settle(&mut rt, 8);
    assert_eq!(rt.state.cols, 4);
    assert_eq!(rt.state.persisted["itemsPerRow"], 4.0);
    let off2 = rt.scroll_offset_f64("grid-scroll").unwrap().1;
    let expected2 = (500 / 4) as f64 * f64::from(ratios::row_pitch(4));
    assert!(
        (off2 - expected2).abs() < 1.5,
        "offset after zoom-in {off2} vs {expected2}"
    );
    let scroll_rect = rect(&rt, "grid-scroll");
    let card500 = rect(&rt, "card-500");
    assert!(
        (card500[1] - scroll_rect[1]).abs() < 2.0,
        "item 500 stays in the top row: {card500:?} vs {scroll_rect:?}"
    );
    assert!(mounted_cards(&rt).contains(&500));
    // 顶部一行的条目落在 496..=499 或 500.. 取决于新列数：500 / 4 * 4 = 500 → 顶部一行为 500..504
    assert_eq!(
        mounted_rows(&rt).iter().any(|r| r == "grid-row-4-125"),
        true,
        "mounted rows: {:?}",
        mounted_rows(&rt)
    );

    // Ctrl+滚轮向下 = 缩小 = 每行条目增加（4 → 6 ...），继续保持条目 500 所在行为顶行
    rt.wheel_event(WheelEvent::new(0.0, 100.0).mods(Mods::CTRL).at(gx, gy));
    settle(&mut rt, 8);
    rt.wheel_event(WheelEvent::new(0.0, 100.0).mods(Mods::CTRL).at(gx, gy));
    settle(&mut rt, 8);
    assert_eq!(rt.state.cols, 6);
    let off3 = rt.scroll_offset_f64("grid-scroll").unwrap().1;
    let expected3 = (500 / 6) as f64 * f64::from(ratios::row_pitch(6));
    assert!(
        (off3 - expected3).abs() < 1.5,
        "offset after zoom-out {off3} vs {expected3}"
    );
    let scroll_rect = rect(&rt, "grid-scroll");
    let card500 = rect(&rt, "card-500");
    assert!(
        (card500[1] - scroll_rect[1]).abs() < 2.0,
        "item 500 still in top row: {card500:?} vs {scroll_rect:?}"
    );

    // 普通滚轮不改变每行条目数
    rt.wheel(gx, gy, -120.0);
    settle(&mut rt, 10);
    assert_eq!(rt.state.cols, 6);

    // 上下限夹取 2..=10
    for _ in 0..10 {
        rt.wheel_event(WheelEvent::new(0.0, -100.0).mods(Mods::CTRL).at(gx, gy));
        settle(&mut rt, 2);
    }
    assert_eq!(rt.state.cols, MIN_ITEMS_PER_ROW);
    rt.click("zoom-in");
    frame(&mut rt);
    assert_eq!(
        rt.state.cols, MIN_ITEMS_PER_ROW,
        "zoom-in clamps at 2 per row"
    );
    for _ in 0..14 {
        rt.wheel_event(WheelEvent::new(0.0, 100.0).mods(Mods::CTRL).at(gx, gy));
        settle(&mut rt, 2);
    }
    assert_eq!(rt.state.cols, MAX_ITEMS_PER_ROW);
    rt.click("zoom-out");
    frame(&mut rt);
    assert_eq!(
        rt.state.cols, MAX_ITEMS_PER_ROW,
        "zoom-out clamps at 10 per row"
    );
    assert!(
        rt.elements().len() < 3000,
        "tree stays virtualized at 10 cols"
    );
    assert!(mounted_cards(&rt).len() < 600);
}

// ─────────────────────────────────────────────────────────────────────────────
// 4. 模态弹窗：打开/关闭、焦点限制与归还、尺寸记忆与工作区夹取
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn modal_dialog_opens_closes_traps_focus_and_returns_focus() {
    let mut rt = headless((1280.0, 800.0));
    rt.frame(0.0);
    assert!(!rt.state.dialog_open);
    assert!(rt.find("tag-dialog").is_none());

    rt.click("open-dialog");
    frame(&mut rt);
    frame(&mut rt);
    assert!(rt.state.dialog_open);
    assert!(rt.find("tag-dialog").is_some());
    assert!(rt.find("dialog-title").is_some());
    assert_eq!(rt.state.dialog_size, (DEFAULT_DIALOG_W, DEFAULT_DIALOG_H));
    let a11y = rt.accessibility_json().to_string();
    assert!(
        a11y.contains("\"modal\""),
        "a11y tree should expose modal state: {a11y}"
    );
    assert_eq!(
        focused(&rt).as_deref(),
        Some("dialog-ok"),
        "autofocus/default button gets initial modal focus"
    );

    // 背景按钮不可点击：点击遮罩/背景不会触发 zoom-in，只应关闭模态（点击外部关闭）
    let cols_before = rt.state.cols;
    let zoom_pt = rt
        .find("zoom-in")
        .expect("zoom-in still laid out under modal");
    rt.pointer_move(zoom_pt.0, zoom_pt.1);
    rt.pointer_down(zoom_pt.0, zoom_pt.1);
    rt.pointer_up(zoom_pt.0, zoom_pt.1);
    frame(&mut rt);
    assert_eq!(
        rt.state.cols, cols_before,
        "modal must block background button"
    );
    if rt.state.dialog_open {
        // 若首击只落在遮罩未关闭，再用 Esc 关闭；下面单独测试按钮关闭
        key(&mut rt, Key::Escape);
    }
    assert!(
        !rt.state.dialog_open,
        "clicking outside a dismissible modal closes it (or Esc does)"
    );
    settle(&mut rt, 2);
    assert_eq!(
        focused(&rt).as_deref(),
        Some("open-dialog"),
        "focus returns to trigger after modal close"
    );

    // 打开 → 取消按钮关闭 → 焦点回到触发按钮
    rt.click("open-dialog");
    settle(&mut rt, 2);
    assert!(rt.state.dialog_open);
    rt.click("dialog-cancel");
    settle(&mut rt, 2);
    assert!(!rt.state.dialog_open);
    assert!(rt.find("tag-dialog").is_none());
    assert_eq!(focused(&rt).as_deref(), Some("open-dialog"));

    // 打开 → Esc 关闭
    rt.click("open-dialog");
    settle(&mut rt, 2);
    assert!(rt.state.dialog_open);
    key(&mut rt, Key::Escape);
    settle(&mut rt, 2);
    assert!(!rt.state.dialog_open);
    assert_eq!(focused(&rt).as_deref(), Some("open-dialog"));

    // 打开 → Enter 触发默认按钮（确定）→ 关闭并写入结果
    rt.click("open-dialog");
    settle(&mut rt, 2);
    assert_eq!(focused(&rt).as_deref(), Some("dialog-ok"));
    key(&mut rt, Key::Enter);
    settle(&mut rt, 2);
    assert!(!rt.state.dialog_open);
    assert!(
        rt.state
            .dialog_result
            .as_deref()
            .unwrap_or("")
            .contains("已应用标签")
    );
    assert!(
        rt.state.dialog_sizes.contains_key(DIALOG_KEY),
        "confirm remembers dialog size"
    );
}

#[test]
fn dialog_size_is_clamped_to_work_area_remembered_and_draggable() {
    let mut rt = headless((1280.0, 800.0));
    rt.frame(0.0);

    // 非法保存值 → 默认尺寸
    rt.update(|s, _| {
        s.dialog_sizes.insert(DIALOG_KEY.into(), (f32::NAN, -10.0));
        s.open_dialog();
    });
    settle(&mut rt, 2);
    assert_eq!(rt.state.dialog_size, (DEFAULT_DIALOG_W, DEFAULT_DIALOG_H));
    key(&mut rt, Key::Escape);
    settle(&mut rt, 2);

    // 超大保存值 → 夹取到工作区（1280×800）
    rt.update(|s, _| {
        s.dialog_sizes.insert(DIALOG_KEY.into(), (5000.0, 5000.0));
        s.open_dialog();
    });
    settle(&mut rt, 2);
    assert_eq!(rt.state.dialog_size, (1280.0, 800.0));
    let r = rect(&rt, "tag-dialog");
    assert!(
        (r[2] - 1280.0).abs() < 1.0 && (r[3] - 800.0).abs() < 1.0,
        "dialog rect {r:?}"
    );
    key(&mut rt, Key::Escape);
    settle(&mut rt, 2);

    // 过小保存值 → 夹取到最小尺寸
    rt.update(|s, _| {
        s.dialog_sizes.insert(DIALOG_KEY.into(), (50.0, 40.0));
        s.open_dialog();
    });
    settle(&mut rt, 2);
    assert_eq!(rt.state.dialog_size, (MIN_DIALOG_W, MIN_DIALOG_H));
    key(&mut rt, Key::Escape);
    settle(&mut rt, 2);

    // 工作区比最小尺寸还小：最小值优先（旧版 WindowSizeRules 语义）
    rt.update(|s, _| {
        s.work_area = (220.0, 120.0);
        s.dialog_sizes.insert(DIALOG_KEY.into(), (300.0, 300.0));
        s.open_dialog();
    });
    settle(&mut rt, 2);
    assert_eq!(rt.state.dialog_size, (MIN_DIALOG_W, MIN_DIALOG_H));
    key(&mut rt, Key::Escape);
    settle(&mut rt, 2);

    // 恢复工作区；无保存值 → 默认尺寸；拖动右下角手柄调整大小并立即记忆
    rt.update(|s, _| {
        s.work_area = (1280.0, 800.0);
        s.dialog_sizes.clear();
        s.open_dialog();
    });
    settle(&mut rt, 2);
    assert_eq!(rt.state.dialog_size, (DEFAULT_DIALOG_W, DEFAULT_DIALOG_H));
    drag(&mut rt, "dialog-grip", 80.0, 40.0);
    let resized = rt.state.dialog_size;
    assert!(
        (resized.0 - (DEFAULT_DIALOG_W + 80.0)).abs() <= 2.5,
        "resized={resized:?}"
    );
    assert!(
        (resized.1 - (DEFAULT_DIALOG_H + 40.0)).abs() <= 2.5,
        "resized={resized:?}"
    );
    assert_eq!(
        rt.state.dialog_sizes.get(DIALOG_KEY).copied(),
        Some(resized)
    );
    key(&mut rt, Key::Escape);
    settle(&mut rt, 2);

    // 重新打开使用记住的尺寸；继续拖大到超出工作区被夹取
    rt.update(|s, _| s.open_dialog());
    settle(&mut rt, 2);
    assert_eq!(rt.state.dialog_size, resized);
    // 再拖 +220,+160 仍在窗口内，但最终尺寸不会超过工作区
    drag(&mut rt, "dialog-grip", 220.0, 120.0);
    let grown = rt.state.dialog_size;
    assert!(grown.0 <= 1280.0 + 0.01 && grown.1 <= 800.0 + 0.01);
    assert!(grown.0 >= resized.0 && grown.1 >= resized.1);
    // 反向拖过头 → 夹取到最小尺寸
    drag(&mut rt, "dialog-grip", -900.0, -700.0);
    assert_eq!(rt.state.dialog_size, (MIN_DIALOG_W, MIN_DIALOG_H));
    assert_eq!(
        rt.state.dialog_sizes.get(DIALOG_KEY).copied(),
        Some((MIN_DIALOG_W, MIN_DIALOG_H))
    );
    // 直接设置超大值也夹取到工作区
    rt.update(|s, _| s.set_dialog_size((9000.0, 9000.0)));
    assert_eq!(rt.state.dialog_size, (1280.0, 800.0));
}

// ─────────────────────────────────────────────────────────────────────────────
// 5. 第二个窗口（App::shared_window / Tx::open_shared_window）共享同一 AppState
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn second_window_shares_state_and_remembers_clamped_size() {
    let mut rt = headless((1280.0, 800.0));
    rt.frame(0.0);
    assert!(rt.shared_window_keys().is_empty());

    // 保存了过大的查重窗口尺寸 → 打开时夹取到工作区
    rt.update(|s, _| {
        s.dialog_sizes
            .insert("duplicateVideos".into(), (5000.0, 5000.0));
    });
    rt.click("open-second");
    settle(&mut rt, 2);
    assert_eq!(rt.shared_window_keys(), vec![SECOND_WINDOW_KEY]);
    assert!(rt.state.second_window_open);
    let (vw, vh) = rt.with_window(SECOND_WINDOW_KEY, |w| w.viewport()).unwrap();
    assert_eq!(
        (vw, vh),
        (1280.0, 800.0),
        "second window size clamps to work area"
    );

    // 第二窗口显示主窗口共享的选中项
    rt.frame(DT);
    let before = rt
        .with_window(SECOND_WINDOW_KEY, |w| {
            w.frame(0.0);
            (
                elem_text(w, "second-shared-label"),
                elem_text(w, "second-action-label"),
            )
        })
        .unwrap();
    assert!(
        before.0.as_deref().unwrap_or("").contains("媒体 00001"),
        "before={before:?}"
    );

    // 在第二窗口点击按钮修改共享状态
    let after = rt
        .with_window(SECOND_WINDOW_KEY, |w| {
            w.click("second-pick");
            w.frame(DT);
            elem_text(w, "second-shared-label")
        })
        .unwrap();
    assert!(
        after.as_deref().unwrap_or("").contains("媒体 01235"),
        "second window after={after:?}"
    );

    // 主窗口自动同步：同一 AppState，预览标题/选中状态已更新
    rt.frame(DT);
    assert_eq!(rt.state.selected, Some(1234));
    assert!(
        elem_text(&rt, "preview-caption")
            .unwrap_or_default()
            .contains("媒体 01235"),
        "primary view should reflect shared selection"
    );
    // 主窗口修改（缩放）→ 第二窗口看到更新
    rt.click("zoom-in");
    frame(&mut rt);
    assert_eq!(rt.state.cols, 4);
    let second_counts = rt
        .with_window(SECOND_WINDOW_KEY, |w| {
            w.frame(DT);
            elem_text(w, "second-counts")
        })
        .unwrap()
        .unwrap_or_default();
    assert!(
        second_counts.contains("每行 4 条"),
        "second_counts={second_counts}"
    );

    // 关闭第二窗口（通过窗口内按钮 tx.close_window）
    rt.with_window(SECOND_WINDOW_KEY, |w| {
        w.click("second-close");
        w.frame(DT);
    });
    rt.frame(DT);
    assert!(
        rt.shared_window_keys().is_empty(),
        "keys={:?}",
        rt.shared_window_keys()
    );
    assert!(!rt.state.second_window_open);
    assert!(rt.state.last_action.contains("查重窗口已关闭"));

    // 以较小的记住尺寸重新打开
    rt.update(|s, _| {
        s.dialog_sizes
            .insert("duplicateVideos".into(), (600.0, 450.0));
    });
    rt.click("open-second");
    settle(&mut rt, 2);
    assert_eq!(rt.shared_window_keys(), vec![SECOND_WINDOW_KEY]);
    let (vw, vh) = rt.with_window(SECOND_WINDOW_KEY, |w| w.viewport()).unwrap();
    assert_eq!(
        (vw, vh),
        (600.0, 450.0),
        "remembered second-window size restored"
    );
    // 关闭并确认状态清理
    assert!(rt.request_close_window(SECOND_WINDOW_KEY));
    rt.frame(DT);
    assert!(rt.shared_window_keys().is_empty());
    assert!(!rt.state.second_window_open);
}

// ─────────────────────────────────────────────────────────────────────────────
// 6. 右键菜单（Tx::popup_menu）与下拉选择器
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn context_menu_and_picker_popup_via_tx_popup_menu() {
    let mut rt = headless((1280.0, 800.0));
    rt.frame(0.0);
    settle(&mut rt, 10);

    let (x, y) = rt.find("card-0").expect("card-0 mounted");
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    frame(&mut rt);
    let menu = rt.popup_menu().expect("context menu open").clone();
    let entries: Vec<String> = menu
        .entries()
        .iter()
        .map(|e| match e {
            PopupEntry::Item(item) => {
                format!("item:{}:{}:{}", item.id(), item.title(), item.is_enabled())
            }
            PopupEntry::Separator => "sep".into(),
            PopupEntry::Submenu { title, .. } => format!("sub:{title}"),
            _ => "other".into(),
        })
        .collect();
    assert_eq!(
        entries,
        vec![
            "item:open:打开:true",
            "item:rename:重命名:true",
            "item:duplicate:创建副本:false",
            "sep",
            "item:delete:移到回收站:true"
        ]
    );
    assert_eq!(rt.state.selected, Some(0));

    // 禁用的菜单项被拒绝
    assert!(matches!(
        rt.resolve_popup(Some("duplicate")),
        Err(PopupMenuError::Disabled(_))
    ));
    // 选择“重命名”→ 回调下一帧执行 → 打开重命名输入框
    rt.resolve_popup(Some("rename")).unwrap();
    frame(&mut rt);
    assert_eq!(rt.state.rename_target, Some(0));
    assert!(rt.find("rename-input").is_some());
    key(&mut rt, Key::Escape);
    settle(&mut rt, 2);
    assert_eq!(rt.state.rename_target, None);

    // 再次右键并取消（resolve_popup(None)）→ 回调收到 None
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    frame(&mut rt);
    assert!(rt.popup_menu().is_some());
    rt.resolve_popup(None).unwrap();
    frame(&mut rt);
    assert_eq!(rt.state.last_action, "菜单已取消");
    assert!(rt.popup_menu().is_none());

    // 右键 card-3 选择“移到回收站”
    let (x3, y3) = rt.find("card-3").expect("card-3 mounted");
    rt.secondary_down(x3, y3);
    rt.secondary_up(x3, y3);
    frame(&mut rt);
    rt.resolve_popup(Some("delete")).unwrap();
    frame(&mut rt);
    assert_eq!(rt.state.deleted, vec![3]);
    assert!(rt.state.last_action.contains("删除 #3"));

    // 下拉框（combobox）用同一 popup_menu API 弹出 picker
    let (cx, cy) = rt.find("speed-combo").expect("combo");
    rt.pointer_move(cx, cy);
    rt.pointer_down(cx, cy);
    rt.pointer_up(cx, cy);
    frame(&mut rt);
    let picker = rt.popup_menu().expect("picker popup open").clone();
    assert_eq!(picker.selected_id(), Some("0"));
    assert_eq!(picker.entries().len(), SPEED_OPTIONS.len());
    rt.resolve_popup(Some("2")).unwrap();
    frame(&mut rt);
    assert_eq!(rt.state.speed_choice, 2);
    assert!(rt.state.last_action.contains(SPEED_OPTIONS[2]));
}

// ─────────────────────────────────────────────────────────────────────────────
// 7. 中文 TextInput：搜索框与重命名输入框，Enter/Esc，IME 组合态
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn chinese_text_input_search_rename_enter_esc_and_ime_composition() {
    let mut rt = headless((1280.0, 800.0));
    rt.frame(0.0);

    // 搜索框：点击聚焦 + 中文直接文本输入
    rt.click("search-input");
    settle(&mut rt, 2);
    assert_eq!(focused(&rt).as_deref(), Some("search-input"));
    rt.key(KeyEvent::from(Key::Text("海边".into())));
    frame(&mut rt);
    assert_eq!(rt.state.search_edit.text, "海边");
    assert!(
        elem_text(&rt, "search-input")
            .unwrap_or_default()
            .contains("海边"),
        "element text should render Chinese: {:?}",
        elem_text(&rt, "search-input")
    );

    // IME 组合态：Preedit 不进入模型；可读到组合文本、光标字节区间与候选框定位区域
    rt.ime(Ime::Preedit("日落".into(), Some((6, 6)), Vec::new()));
    frame(&mut rt);
    let preedit = rt.focused_preedit().map(|(s, r)| (s.to_owned(), r));
    assert_eq!(preedit, Some(("日落".to_string(), Some((6, 6)))));
    assert_eq!(
        rt.state.search_edit.text, "海边",
        "preedit must not be committed yet"
    );
    let area = rt
        .ime_area()
        .expect("ime_area should expose caret/composition rect");
    let field = rect(&rt, "search-input");
    assert!(
        area[0] >= field[0] - 2.0 && area[0] <= field[0] + field[2] + 2.0,
        "ime_area {area:?} should sit inside/at search field {field:?}"
    );
    assert!(area[1] >= field[1] - 2.0 && area[1] <= field[1] + field[3] + 2.0);

    // 提交组合文本
    rt.ime(Ime::Commit("日落".into()));
    frame(&mut rt);
    assert_eq!(rt.state.search_edit.text, "海边日落");
    assert_eq!(rt.focused_preedit(), None);
    assert!(
        rt.state.input_causes.contains(&InputCause::ImeCommit),
        "input causes: {:?}",
        rt.state.input_causes
    );
    assert!(
        elem_text(&rt, "search-input")
            .unwrap_or_default()
            .contains("海边日落"),
        "committed Chinese text should be in element tree"
    );

    // Enter 提交搜索
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.search_submitted.as_deref(), Some("海边日落"));
    assert!(rt.state.last_action.contains("搜索：海边日落"));

    // Esc：先让输入框失焦（不进入窗口 on_key），再按一次 Esc 才落到窗口级 on_key
    key(&mut rt, Key::Escape);
    assert!(!rt.has_focus(), "first Esc blurs the focused text input");
    assert!(
        rt.state.app_keys.is_empty(),
        "first Esc is consumed by field blur: {:?}",
        rt.state.app_keys
    );
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.app_keys, vec!["Esc".to_string()]);

    // 重命名输入框：聚焦浏览区 → F2 打开；输入中文后 Esc 取消
    rt.update(|_, tx| tx.focus("pane-center", true));
    settle(&mut rt, 2);
    assert_eq!(focused(&rt).as_deref(), Some("pane-center"));
    rt.update(|s, _| s.selected = Some(0));
    frame(&mut rt);
    key(&mut rt, Key::Function(2));
    settle(&mut rt, 2);
    assert_eq!(rt.state.rename_target, Some(0));
    assert_eq!(focused(&rt).as_deref(), Some("rename-input"));
    assert!(
        elem_text(&rt, "rename-input")
            .unwrap_or_default()
            .contains("媒体 00001")
    );
    // Ctrl+A 在输入框内是全选文本，不触发浏览区全选
    key_mods(&mut rt, Key::Command('a'), Mods::CTRL);
    assert_eq!(rt.state.search_edit.text, "海边日落");
    assert!(
        !rt.state.all_selected,
        "Ctrl+A in rename input must not select all cards"
    );
    rt.ime(Ime::Commit("临时名字".into()));
    frame(&mut rt);
    assert_eq!(rt.state.rename_edit.text, "临时名字");
    key(&mut rt, Key::Escape);
    settle(&mut rt, 2);
    assert_eq!(rt.state.rename_target, None, "Esc cancels rename");
    assert_eq!(
        rt.state.item_name(0),
        "媒体 00001",
        "cancelled rename keeps old name"
    );
    assert!(rt.state.last_action.contains("取消重命名 #0"));
    assert_eq!(
        focused(&rt).as_deref(),
        Some("pane-center"),
        "focus returns to browser"
    );
    assert!(
        rt.state.app_keys.iter().all(|k| k == "Esc"),
        "rename Esc consumed by app: {:?}",
        rt.state.app_keys
    );

    // 再次 F2 → 全选替换为中文名 → Enter 提交
    key(&mut rt, Key::Function(2));
    settle(&mut rt, 2);
    assert_eq!(rt.state.rename_target, Some(0));
    key_mods(&mut rt, Key::Command('a'), Mods::CTRL);
    rt.ime(Ime::Commit("新的名字".into()));
    frame(&mut rt);
    assert_eq!(rt.state.rename_edit.text, "新的名字");
    key(&mut rt, Key::Enter);
    settle(&mut rt, 2);
    assert_eq!(rt.state.rename_target, None);
    assert_eq!(rt.state.item_name(0), "新的名字");
    assert!(rt.state.last_action.contains("重命名 #0 → 新的名字"));
    assert_eq!(focused(&rt).as_deref(), Some("pane-center"));
}

#[test]
fn ime_composition_guard_routes_enter_and_escape_to_the_input_method() {
    let mut rt = headless((1280.0, 800.0));
    rt.frame(0.0);
    rt.update(|s, tx| {
        s.selected = Some(0);
        s.begin_rename(0, tx);
    });
    settle(&mut rt, 2);
    assert_eq!(rt.state.rename_target, Some(0));
    assert_eq!(focused(&rt).as_deref(), Some("rename-input"));

    rt.ime(Ime::Preedit("xin".into(), Some((3, 3)), Vec::new()));
    frame(&mut rt);
    assert_eq!(rt.focused_preedit(), Some(("xin", Some((3, 3)))));
    assert_eq!(
        rt.state.rename_edit.text, "媒体 00001",
        "preedit is not in the model text"
    );

    // 组合态下 Esc/Enter 归输入法：Rune 在到达 on_key_preview/on_input_key/提交/blur 之前吞掉它们
    key(&mut rt, Key::Escape);
    assert_eq!(
        rt.state.rename_target,
        Some(0),
        "Esc during composition must not cancel rename"
    );
    assert!(
        rt.state.last_action.contains("重命名 #0"),
        "last_action={}",
        rt.state.last_action
    );
    key(&mut rt, Key::Enter);
    assert_eq!(
        rt.state.rename_target,
        Some(0),
        "Enter during composition must not submit rename"
    );
    assert!(
        rt.state.names.is_empty(),
        "no rename committed during composition"
    );
    assert_eq!(rt.state.rename_edit.text, "媒体 00001");
    // headless 模拟不会自动结束组合：Esc/Enter 被吞后 preedit 仍在；真实输入法会结束组合并提交/取消
    assert!(rt.focused_preedit().is_some());

    // 等价于输入法取消组合：Preedit 置空结束组合态
    rt.ime(Ime::Preedit(String::new(), None, Vec::new()));
    frame(&mut rt);
    assert_eq!(rt.focused_preedit(), None);
    // 组合结束后 Esc 才到达应用 on_key_preview，取消重命名并归还焦点
    key(&mut rt, Key::Escape);
    settle(&mut rt, 2);
    assert_eq!(rt.state.rename_target, None);
    assert!(rt.state.last_action.contains("取消重命名 #0"));
    assert_eq!(focused(&rt).as_deref(), Some("pane-center"));

    // 再次打开重命名：全选旧名 → Preedit → Commit 替换为中文 → Enter 提交
    rt.update(|s, tx| {
        s.selected = Some(0);
        s.begin_rename(0, tx);
    });
    settle(&mut rt, 2);
    key_mods(&mut rt, Key::Command('a'), Mods::CTRL);
    rt.ime(Ime::Preedit("xin".into(), Some((3, 3)), Vec::new()));
    frame(&mut rt);
    rt.ime(Ime::Commit("新的名字".into()));
    frame(&mut rt);
    assert_eq!(rt.focused_preedit(), None);
    assert_eq!(rt.state.rename_edit.text, "新的名字");
    key(&mut rt, Key::Enter);
    settle(&mut rt, 2);
    assert_eq!(rt.state.rename_target, None);
    assert_eq!(rt.state.item_name(0), "新的名字");
}

// ─────────────────────────────────────────────────────────────────────────────
// 8. 键盘路由：输入框 / 浏览区 / 预览区 / 滑块 / 下拉框 / 窗口级回退
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn keyboard_routing_text_input_browser_focus_and_window_fallback() {
    let mut rt = headless((1280.0, 800.0));
    rt.frame(0.0);

    // ── 输入框聚焦：方向键归控件（移动光标），不移动浏览区选中项，也不触发窗口 on_key
    rt.click("search-input");
    settle(&mut rt, 2);
    assert_eq!(focused(&rt).as_deref(), Some("search-input"));
    rt.ime(Ime::Commit("甲乙丙".into()));
    frame(&mut rt);
    let caret0 = rt.state.search_edit.focus;
    assert_eq!(caret0, "甲乙丙".len());
    let selected_before = rt.state.selected;
    key(&mut rt, Key::Left);
    assert!(rt.state.search_edit.focus < caret0, "Left moves text caret");
    key(&mut rt, Key::Home);
    assert_eq!(rt.state.search_edit.focus, 0);
    key(&mut rt, Key::Right);
    assert_eq!(rt.state.search_edit.focus, "甲".len());
    assert_eq!(
        rt.state.selected, selected_before,
        "browser selection unchanged while typing"
    );
    assert!(
        rt.state.browser_keys.is_empty(),
        "browser handler should not see input arrows: {:?}",
        rt.state.browser_keys
    );
    assert!(rt.state.preview_keys.is_empty());
    assert!(
        rt.state.app_keys.is_empty(),
        "input arrows consumed by field: {:?}",
        rt.state.app_keys
    );
    // 输入框内 Ctrl+A 全选文本，不触发浏览区 Ctrl+A
    key_mods(&mut rt, Key::Command('a'), Mods::CTRL);
    assert!(
        !rt.state.all_selected,
        "Ctrl+A in input selects text, not all cards"
    );
    assert_eq!(rt.state.search_edit.anchor, 0);
    assert_eq!(rt.state.search_edit.focus, "甲乙丙".len());
    assert!(rt.state.browser_keys.is_empty());
    // Esc 失焦后，窗口级 on_key 才能看到 Esc
    key(&mut rt, Key::Escape);
    assert!(!rt.has_focus());
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.app_keys, vec!["Esc".to_string()]);

    // ── 浏览区聚焦：方向键、Delete、F2、Ctrl+A、Enter、Esc 全部由浏览区处理器消费
    rt.update(|s, tx| {
        s.selected = Some(0);
        s.all_selected = false;
        s.browser_keys.clear();
        s.app_keys.clear();
        s.deleted.clear();
        s.last_action.clear();
        tx.focus("pane-center", true);
    });
    settle(&mut rt, 2);
    assert_eq!(focused(&rt).as_deref(), Some("pane-center"));
    key(&mut rt, Key::Right);
    assert_eq!(rt.state.selected, Some(1));
    key(&mut rt, Key::Down);
    assert_eq!(
        rt.state.selected,
        Some(1 + 5),
        "Down moves one row (cols = 5)"
    );
    key(&mut rt, Key::Left);
    assert_eq!(rt.state.selected, Some(5));
    key(&mut rt, Key::Up);
    assert_eq!(rt.state.selected, Some(0));
    key(&mut rt, Key::Delete);
    assert_eq!(rt.state.deleted, vec![0]);
    assert!(rt.state.last_action.contains("删除 #0"));
    key(&mut rt, Key::Enter);
    assert!(rt.state.last_action.contains("打开 #0"));
    key(&mut rt, Key::Home);
    assert_eq!(rt.state.selected, Some(0));
    key(&mut rt, Key::End);
    assert_eq!(rt.state.selected, Some(ITEM_COUNT - 1));
    key_mods(&mut rt, Key::Command('a'), Mods::CTRL);
    assert!(rt.state.all_selected);
    assert!(rt.state.last_action.contains("全选 10000 项"));
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.selected, None);
    assert_eq!(rt.state.last_action, "清除选择");
    assert!(
        rt.state.app_keys.is_empty(),
        "browser consumed keys must not hit window on_key: {:?}",
        rt.state.app_keys
    );
    assert!(rt.state.browser_keys.iter().any(|k| k == "Right"));
    assert!(rt.state.browser_keys.iter().any(|k| k == "Delete"));
    assert!(rt.state.browser_keys.iter().any(|k| k == "Enter"));
    assert!(
        rt.state
            .browser_keys
            .iter()
            .any(|k| k == "Command(a)" || k == "Ctrl+Command(a)" || k == "Ctrl+A")
    );
    assert!(rt.state.browser_keys.iter().any(|k| k == "Esc"));

    // F2：打开重命名输入框；焦点进入 rename-input 后方向键归输入框
    rt.update(|s, _| s.selected = Some(4));
    frame(&mut rt);
    key(&mut rt, Key::Function(2));
    settle(&mut rt, 2);
    assert_eq!(rt.state.rename_target, Some(4));
    assert_eq!(focused(&rt).as_deref(), Some("rename-input"));
    let browser_len = rt.state.browser_keys.len();
    key(&mut rt, Key::Right);
    assert_eq!(
        rt.state.selected,
        Some(4),
        "arrow in rename input must not move browser selection"
    );
    assert_eq!(rt.state.browser_keys.len(), browser_len);
    assert_eq!(focused(&rt).as_deref(), Some("rename-input"));

    // 未聚焦任何控件且无页面处理器消费时，键落到 AppSpec::on_key
    rt.key(KeyEvent::from(Key::Escape));
    settle(&mut rt, 2);
    rt.update(|_, tx| tx.blur());
    frame(&mut rt);
    rt.state.app_keys.clear();
    key(&mut rt, Key::Function(5));
    assert_eq!(rt.state.app_keys, vec!["F5".to_string()]);
}

#[test]
fn keyboard_routing_preview_slider_and_combobox_do_not_steal_or_drop_arrows() {
    let mut rt = headless((1280.0, 800.0));
    rt.frame(0.0);

    // ── 预览区聚焦：←/→ 快退/快进 5 秒，↑/↓ 音量，[ / ] 倍速
    rt.update(|_, tx| tx.focus("pane-right-top", true));
    settle(&mut rt, 2);
    assert_eq!(focused(&rt).as_deref(), Some("pane-right-top"));
    let pos0 = rt.state.preview_position;
    let vol0 = rt.state.preview_volume;
    let spd0 = rt.state.preview_speed_idx;
    key(&mut rt, Key::Right);
    assert_eq!(rt.state.preview_position, pos0 + 5.0);
    key(&mut rt, Key::Left);
    assert_eq!(rt.state.preview_position, pos0);
    key(&mut rt, Key::Up);
    assert_eq!(rt.state.preview_volume, (vol0 + 5).min(100));
    key(&mut rt, Key::Down);
    assert_eq!(rt.state.preview_volume, vol0);
    key(&mut rt, Key::Text("[".into()));
    assert_eq!(rt.state.preview_speed_idx, spd0 - 1);
    key(&mut rt, Key::Text("]".into()));
    assert_eq!(rt.state.preview_speed_idx, spd0);
    assert_eq!(focused(&rt).as_deref(), Some("pane-right-top"));
    assert!(rt.state.browser_keys.is_empty());
    assert!(
        rt.state.app_keys.is_empty(),
        "preview consumed keys: {:?}",
        rt.state.app_keys
    );
    assert_eq!(
        rt.state.preview_keys,
        vec!["Right", "Left", "Up", "Down", "Text([)", "Text(])"]
    );

    // ── 滑块聚焦：方向键由 El::on_step 消费，焦点留在滑块，不触发预览快捷键
    rt.update(|_, tx| tx.focus("volume-slider", true));
    settle(&mut rt, 2);
    assert_eq!(focused(&rt).as_deref(), Some("volume-slider"));
    let slider0 = rt.state.slider_value;
    let pos_before = rt.state.preview_position;
    let vol_before = rt.state.preview_volume;
    let preview_len = rt.state.preview_keys.len();
    key(&mut rt, Key::Right);
    assert_eq!(rt.state.slider_value, slider0 + 1.0);
    key(&mut rt, Key::Left);
    assert_eq!(rt.state.slider_value, slider0);
    key(&mut rt, Key::Up);
    assert_eq!(rt.state.slider_value, slider0 + 1.0);
    key(&mut rt, Key::Down);
    assert_eq!(rt.state.slider_value, slider0);
    assert_eq!(
        focused(&rt).as_deref(),
        Some("volume-slider"),
        "arrow keys must not move focus away from slider"
    );
    assert_eq!(
        rt.state.preview_position, pos_before,
        "preview seek must not fire while slider focused"
    );
    assert_eq!(
        rt.state.preview_volume, vol_before,
        "preview volume must not fire while slider focused"
    );
    assert_eq!(
        rt.state.preview_keys.len(),
        preview_len,
        "preview pane handler must not see slider arrows"
    );
    assert_eq!(rt.state.slider_keys.len(), 4);
    assert!(
        rt.state.app_keys.is_empty(),
        "slider consumed arrows: {:?}",
        rt.state.app_keys
    );

    // ── 下拉框聚焦：↑/↓ 由控件 on_key 消费并切换选项，焦点不动，不调整预览音量
    rt.update(|_, tx| tx.focus("speed-combo", true));
    settle(&mut rt, 2);
    assert_eq!(focused(&rt).as_deref(), Some("speed-combo"));
    let choice0 = rt.state.speed_choice;
    let volume_before = rt.state.preview_volume;
    let preview_len = rt.state.preview_keys.len();
    key(&mut rt, Key::Down);
    assert_eq!(rt.state.speed_choice, choice0 + 1);
    key(&mut rt, Key::Up);
    assert_eq!(rt.state.speed_choice, choice0);
    assert_eq!(
        focused(&rt).as_deref(),
        Some("speed-combo"),
        "arrow keys must not move focus away from combobox"
    );
    assert_eq!(
        rt.state.preview_volume, volume_before,
        "preview volume must not fire while combobox focused"
    );
    assert_eq!(rt.state.preview_keys.len(), preview_len);
    assert_eq!(rt.state.combo_keys.len(), 2);
    assert!(
        rt.state.app_keys.is_empty(),
        "combobox consumed arrows: {:?}",
        rt.state.app_keys
    );

    // 未聚焦任何控件时，预览快捷键不走（落到窗口级 on_key）
    rt.update(|_, tx| tx.blur());
    frame(&mut rt);
    rt.state.app_keys.clear();
    let pos = rt.state.preview_position;
    key(&mut rt, Key::Right);
    assert_eq!(
        rt.state.preview_position, pos,
        "preview shortcuts require preview focus"
    );
    assert_eq!(rt.state.app_keys, vec!["Right".to_string()]);
}

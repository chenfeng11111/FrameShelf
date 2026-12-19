//! 主窗口「假浏览界面」、模态弹窗与共享状态第二个窗口的 Rune 视图。

use std::borrow::Cow;
use std::rc::Rc;

use rune::tok::{self, Theme, radius, type_};
use rune::{
    Color, Cursor, Cx, Drag, El, GrowthSpec, Key, KeyEvent, Phase, PointerPress, PopupMenu,
    ScrollPos, ScrollSpec, SurfaceFit, Tx, WheelEvent, col, el, row, text, text_input,
};

use crate::ratios::{self, SplitterKind};
use crate::state::{AppState, DIALOG_KEY, SPEED_LABELS, SPEED_OPTIONS, key_label};

pub const WINDOW_SIZE: (f32, f32) = (1280.0, 800.0);
const HEADER_H: f32 = 48.0;
const STATUS_H: f32 = 28.0;

fn action_button(
    key: &'static str,
    label: &'static str,
    caption: &str,
    primary: bool,
    t: Theme,
    accent: Color,
) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(28.0)
        .px(10.0)
        .center()
        .radius(radius::SM)
        .fill(if primary { accent } else { t.control_off })
        .hover_fill(if primary {
            accent.brightness(1.08)
        } else {
            t.hover
        })
        .press_fill(if primary {
            accent.brightness(0.92)
        } else {
            t.press
        })
        .child(
            text(caption.to_owned())
                .font(type_::LABEL)
                .color(if primary { Color::WHITE } else { t.text }),
        )
}

pub fn main_window(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let dark = cx.system_dark();
    let t = tok::theme(dark);
    let accent = tok::accent(0, dark);
    let (win_w, win_h) = cx.window_size();

    let layout = ratios::column_layout(win_w, s.left_ratio, s.right_ratio);
    let column_height = (win_h - HEADER_H - STATUS_H).max(0.0);
    let left_split = ratios::vertical_layout(column_height, s.left_top_ratio);
    let right_split = ratios::vertical_layout(column_height, s.right_top_ratio);

    // 视图每帧刷新布局探针；Cell 写入不触发重建/重排。
    s.layout_probe.pane_total.set(layout.pane_total);
    s.layout_probe.column_height.set(column_height);
    s.layout_probe.left_avail.set(left_split.avail);
    s.layout_probe.right_avail.set(right_split.avail);
    s.layout_probe.window_size.set((win_w, win_h));

    let header = build_header(s, t, accent, dark);
    let left_column = build_left_column(s, &layout, &left_split, column_height, t, accent, dark);
    let split_left = vertical_splitter(
        "split-left",
        SplitterKind::Left,
        t,
        Rc::clone(&s.layout_probe),
    );
    let center = build_center(s, layout.center, t, accent, dark);
    let split_right = vertical_splitter(
        "split-right",
        SplitterKind::Right,
        t,
        Rc::clone(&s.layout_probe),
    );
    let right_column = build_right_column(
        s,
        layout.right,
        &right_split,
        column_height,
        t,
        accent,
        dark,
    );

    let columns = row()
        .key("columns")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(ratios::WINDOW_PAD)
        .child(left_column)
        .child(split_left)
        .child(center)
        .child(split_right)
        .child(right_column);

    let status = row()
        .key("status-bar")
        .w_full()
        .h(STATUS_H)
        .px(16.0)
        .gap(16.0)
        .items_center()
        .fill(t.card)
        .border(1.0, t.control_off)
        .child(
            text(format!(
                "{} 个假条目 · 每行 {} 条 · 缩略图 {}/{}（LRU {}）· 已选：{}",
                s.item_count,
                s.cols,
                s.thumbs.len(),
                s.thumbs.cap(),
                s.thumbs.evicted,
                if s.all_selected {
                    format!("全选 {}", s.item_count)
                } else {
                    s.selected
                        .map(|i| s.item_name(i))
                        .unwrap_or_else(|| "无".into())
                }
            ))
            .key("status-text")
            .font(type_::LABEL)
            .color(t.text_secondary),
        )
        .child(
            text(format!("最近操作：{}", s.last_action))
                .key("action-text")
                .font(type_::LABEL)
                .color(accent)
                .grow(1.0)
                .truncate(),
        );

    let mut root = col()
        .key("main-window")
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(header)
        .child(columns)
        .child(status);

    if let Some(overlay) = build_modal(s, t, accent, win_w, win_h) {
        root = root.child(overlay);
    }
    root
}

fn build_header(s: &AppState, t: Theme, accent: Color, dark: bool) -> El {
    let _ = dark;
    let search = text_input(&s.search_edit, type_::BODY)
        .key("search-input")
        .label("搜索媒体")
        .placeholder("搜索媒体（支持中文输入）", t.text_secondary)
        .single_line()
        .w(250.0)
        .h(30.0)
        .px(10.0)
        .radius(radius::SM)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .focus_border(accent)
        .color(t.text)
        .on_edit(|s: &mut AppState| &mut s.search_edit)
        .on_input_change(|s: &mut AppState, tx: &mut Tx| {
            if let Some(cause) = tx.input_cause() {
                s.input_causes.push(cause);
            }
        })
        .on_submit(|s: &mut AppState, _tx: &mut Tx| s.submit_search());

    row()
        .key("header")
        .w_full()
        .h(HEADER_H)
        .px(16.0)
        .gap(10.0)
        .items_center()
        .fill(t.card)
        .border(1.0, t.control_off)
        .child(
            text("FrameShelf · Rune 界面原型")
                .key("app-title")
                .font(type_::TITLE)
                .color(t.text),
        )
        .child(search)
        .child(
            action_button("zoom-in", "放大（每行条目减一）", "＋", false, t, accent)
                .on_press(|s: &mut AppState, tx: &mut Tx| s.zoom_in(tx)),
        )
        .child(
            text(format!("每行 {} 条", s.cols))
                .key("zoom-label")
                .font(type_::LABEL)
                .color(t.text),
        )
        .child(
            action_button("zoom-out", "缩小（每行条目加一）", "－", false, t, accent)
                .on_press(|s: &mut AppState, tx: &mut Tx| s.zoom_out(tx)),
        )
        .child(el().grow(1.0))
        .child(
            action_button(
                "open-dialog",
                "打开标签弹窗（模态）",
                "标签弹窗…",
                false,
                t,
                accent,
            )
            .on_press(|s: &mut AppState, _tx: &mut Tx| s.open_dialog()),
        )
        .child(
            action_button(
                "open-second",
                "打开查重窗口（共享状态）",
                "查重窗口",
                true,
                t,
                accent,
            )
            .on_press(|s: &mut AppState, tx: &mut Tx| s.open_second_window(tx)),
        )
}

fn build_left_column(
    s: &AppState,
    layout: &ratios::ColumnLayout,
    split: &ratios::VerticalLayout,
    column_height: f32,
    t: Theme,
    accent: Color,
    dark: bool,
) -> El {
    let _ = (column_height, accent, dark);
    let folders = ["全部媒体", "最近导入", "视频", "图片", "未分类"];
    let tags = ["旅行", "家庭", "待整理", "2026 春夏", "原始素材"];

    let left_top = col()
        .key("pane-left-top")
        .role("region")
        .label("文件夹与标签")
        .w_full()
        .h(split.top)
        .min_h(0.0)
        .padding(12.0)
        .gap(6.0)
        .fill(t.card)
        .border(1.0, t.card_border)
        .radius(radius::SM)
        .child(
            text("文件夹与标签")
                .font(type_::LABEL)
                .color(t.text_secondary),
        )
        .children(folders.iter().enumerate().map(|(i, name)| {
            row()
                .key(format!("folder-{i}"))
                .w_full()
                .h(26.0)
                .px(8.0)
                .items_center()
                .radius(radius::SM)
                .fill(if i == 0 {
                    accent.alpha(0.16)
                } else {
                    Color::TRANSPARENT
                })
                .child(
                    text(*name)
                        .font(type_::BODY)
                        .color(if i == 0 { accent } else { t.text }),
                )
        }));

    let left_bottom = col()
        .key("pane-left-bottom")
        .role("region")
        .label("标签分组")
        .w_full()
        .h(split.bottom)
        .min_h(0.0)
        .padding(12.0)
        .gap(6.0)
        .fill(t.card)
        .border(1.0, t.card_border)
        .radius(radius::SM)
        .child(text("标签分组").font(type_::LABEL).color(t.text_secondary))
        .child(
            row()
                .w_full()
                .flex_wrap()
                .gap(6.0)
                .children(tags.iter().map(|tag| {
                    el().px(8.0)
                        .h(24.0)
                        .center()
                        .radius(12.0)
                        .fill(t.control_off)
                        .child(text(*tag).font(type_::LABEL).color(t.text))
                })),
        );

    let splitter = horizontal_splitter("split-left-h", true, t, Rc::clone(&s.layout_probe));

    col()
        .key("col-left")
        .w(layout.left)
        .h_full()
        .min_h(0.0)
        .child(left_top)
        .child(splitter)
        .child(left_bottom)
}

fn build_center(s: &AppState, width: f32, t: Theme, accent: Color, dark: bool) -> El {
    let cols = s.cols;
    let rows = ratios::grid_rows(s.item_count, cols);
    let pitch = ratios::row_pitch(cols);

    let toolbar = row()
        .key("browse-toolbar")
        .w_full()
        .h(34.0)
        .px(10.0)
        .gap(8.0)
        .items_center()
        .child(
            text(if s.all_selected {
                format!("已全选 {} 项", s.item_count)
            } else {
                format!(
                    "已选：{}",
                    s.selected
                        .map(|i| s.item_name(i))
                        .unwrap_or_else(|| "无".into())
                )
            })
            .key("selection-label")
            .font(type_::LABEL)
            .color(t.text),
        )
        .child(
            action_button(
                "rename-btn",
                "重命名选中项",
                "重命名 (F2)",
                false,
                t,
                accent,
            )
            .on_press(|s: &mut AppState, tx: &mut Tx| {
                if let Some(idx) = s.selected {
                    s.begin_rename(idx, tx);
                }
            }),
        )
        .child(el().grow(1.0))
        .child(
            text("Ctrl+滚轮缩放并保持顶部条目 · 右键卡片弹出菜单")
                .key("browse-hint")
                .font(type_::LABEL)
                .color(t.text_secondary),
        );

    let mut body = col()
        .key("browse-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(toolbar);

    if let Some(idx) = s.rename_target {
        let rename_input = text_input(&s.rename_edit, type_::BODY)
            .key("rename-input")
            .label("新名称")
            .single_line()
            .autofocus()
            .w(280.0)
            .h(28.0)
            .px(8.0)
            .radius(radius::SM)
            .fill(t.bg)
            .border(1.0, accent)
            .color(t.text)
            .on_edit(|s: &mut AppState| &mut s.rename_edit)
            .on_input_change(|s: &mut AppState, tx: &mut Tx| {
                if let Some(cause) = tx.input_cause() {
                    s.input_causes.push(cause);
                }
            })
            .on_submit(|s: &mut AppState, tx: &mut Tx| s.commit_rename(tx))
            .on_key_preview(|s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| {
                if ev.key == Key::Escape {
                    s.cancel_rename(tx);
                    true
                } else {
                    false
                }
            });
        body = body.child(
            row()
                .key("rename-bar")
                .w_full()
                .h(36.0)
                .px(10.0)
                .gap(8.0)
                .items_center()
                .fill(t.card)
                .child(
                    text(format!("重命名 #{}", idx))
                        .font(type_::LABEL)
                        .color(accent),
                )
                .child(rename_input)
                .child(
                    text("Enter 提交 · Esc 取消")
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                ),
        );
    }

    let scroll_probe = Rc::clone(&s.scroll_probe);
    let grid_list = col()
        .key("grid-rows")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            rows,
            pitch,
            |s: &AppState, row| Cow::Owned(format!("grid-row-{}-{row}", s.cols)),
            move |s: &AppState, row| build_grid_row(s, row, dark, t),
        )
        .virtual_rows_version(cols)
        .virtual_overscan(0.5, 0.25)
        .on_visible_rows(|s: &mut AppState, range: std::ops::Range<usize>| {
            s.on_visible_rows(range);
            false
        });

    let grid_scroll = col()
        .key("grid-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .on_scroll_offset(move |pos: ScrollPos| {
            scroll_probe.y.set(pos.offset[1] as f64);
            scroll_probe.max_y.set(pos.max[1] as f64);
            scroll_probe.viewport_h.set(pos.viewport[1]);
        })
        .on_wheel(|s: &mut AppState, ev: WheelEvent, tx: &mut Tx| {
            if ev.mods.ctrl || ev.mods.cmd {
                if ev.dy < 0.0 {
                    s.zoom_in(tx);
                } else if ev.dy > 0.0 {
                    s.zoom_out(tx);
                }
                true
            } else {
                false
            }
        })
        .child(grid_list);

    body = body.child(grid_scroll);

    col()
        .key("pane-center")
        .role("region")
        .label("浏览区")
        .w(width)
        .h_full()
        .min_h(0.0)
        .min_w(ratios::MIN_CENTER_PX)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .radius(radius::SM)
        .focusable(true)
        .on_key(|s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| s.handle_browser_key(ev, tx))
        .child(body)
}

fn build_grid_row(s: &AppState, row_idx: usize, dark: bool, t: Theme) -> El {
    let cols = s.cols.max(1);
    let pitch = ratios::row_pitch(cols);
    let start = row_idx * cols;
    let mut cards = Vec::with_capacity(cols);
    for c in 0..cols {
        let idx = start + c;
        if idx < s.item_count {
            cards.push(build_card(s, idx, dark, t));
        } else {
            cards.push(el().w_full().h(ratios::card_height(cols)));
        }
    }
    el().w_full()
        .h(pitch)
        .pb(ratios::GRID_GAP)
        .equal_columns(cols)
        .gap(ratios::GRID_GAP)
        .children(cards)
}

fn build_card(s: &AppState, idx: usize, dark: bool, t: Theme) -> El {
    let cols = s.cols.max(1);
    let thumb_h = ratios::thumb_height(cols);
    let card_h = ratios::card_height(cols);
    let selected = s.selected == Some(idx);
    let accent = tok::accent(0, dark);
    let name = s.item_name(idx);

    let thumb = match s.thumbs.get(idx) {
        Some(pixels) => el()
            .key(format!("thumb-{idx}"))
            .w_full()
            .h(thumb_h)
            .radius(radius::SM)
            .pixels_fit(pixels, SurfaceFit::Fill),
        None => el()
            .key(format!("thumb-{idx}"))
            .w_full()
            .h(thumb_h)
            .radius(radius::SM)
            .fill(t.control_track)
            .center()
            .child(text("加载中…").font(type_::LABEL).color(t.text_secondary)),
    };

    col()
        .key(format!("card-{idx}"))
        .role("option")
        .label(name.clone())
        .w_full()
        .h(card_h)
        .radius(radius::SM)
        .fill(if selected { accent.alpha(0.14) } else { t.card })
        .border(
            if selected { 2.0 } else { 1.0 },
            if selected { accent } else { t.card_border },
        )
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut AppState, _tx: &mut Tx| s.select_item(idx))
        .on_secondary_press(move |s: &mut AppState, press: PointerPress, tx: &mut Tx| {
            s.select_item(idx);
            s.open_card_menu(idx, press, tx);
        })
        .child(thumb)
        .child(
            row()
                .w_full()
                .h(ratios::CARD_LABEL_H)
                .px(4.0)
                .items_center()
                .child(
                    text(name)
                        .key(format!("card-label-{idx}"))
                        .font(type_::LABEL)
                        .color(if selected { accent } else { t.text })
                        .truncate(),
                ),
        )
}

fn build_right_column(
    s: &AppState,
    width: f32,
    split: &ratios::VerticalLayout,
    column_height: f32,
    t: Theme,
    accent: Color,
    dark: bool,
) -> El {
    let _ = (column_height, dark);
    let name = s
        .selected
        .map(|i| s.item_name(i))
        .unwrap_or_else(|| "（未选择）".into());

    let play_toggle = el()
        .key("play-toggle")
        .role("button")
        .label("切换播放模式")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(24.0)
        .px(8.0)
        .center()
        .radius(radius::SM)
        .fill(if s.playing { accent } else { t.control_off })
        .on_press(|s: &mut AppState| {
            s.playing = !s.playing;
            s.last_action = if s.playing {
                "播放模式：开".into()
            } else {
                "播放模式：关".into()
            };
        })
        .child(
            text(if s.playing {
                "播放模式：开"
            } else {
                "播放模式：关"
            })
            .font(type_::LABEL)
            .color(if s.playing { Color::WHITE } else { t.text }),
        );

    let slider = el()
        .key("volume-slider")
        .role("slider")
        .label("音量滑块")
        .w(180.0)
        .h(24.0)
        .range_value(s.slider_value as f64, 0.0, 10.0)
        .range_step(1.0)
        .on_step(|s: &mut AppState, delta: i32, _tx: &mut Tx| s.step_slider(delta))
        .child(
            el().w(180.0)
                .h(8.0)
                .radius(4.0)
                .fill(t.control_track)
                .child(
                    el().w(180.0 * s.slider_value / 10.0)
                        .h(8.0)
                        .radius(4.0)
                        .fill(accent),
                ),
        );

    let combo = el()
        .key("speed-combo")
        .role("combobox")
        .label("输出质量")
        .focusable(true)
        .cursor(Cursor::Pointer)
        .h(28.0)
        .px(10.0)
        .center()
        .radius(radius::SM)
        .fill(t.bg)
        .border(1.0, t.card_border)
        .on_key(|s: &mut AppState, ev: &KeyEvent, _tx: &mut Tx| s.handle_combo_key(ev))
        .on_press(|s: &mut AppState, tx: &mut Tx| {
            let selected = s.speed_choice.to_string();
            let menu = PopupMenu::picker(
                SPEED_OPTIONS
                    .iter()
                    .enumerate()
                    .map(|(i, label)| (i.to_string(), (*label).to_string())),
                &selected,
            );
            tx.popup_menu(menu, "speed-combo", |s: &mut AppState, picked, _| {
                if let Some(id) = picked
                    && let Ok(i) = id.parse::<usize>()
                {
                    s.speed_choice = i.min(SPEED_OPTIONS.len() - 1);
                    s.last_action = format!("输出质量：{}", SPEED_OPTIONS[s.speed_choice]);
                }
            });
        })
        .child(
            text(format!("输出质量：{}", SPEED_OPTIONS[s.speed_choice]))
                .font(type_::LABEL)
                .color(t.text),
        );

    let preview = col()
        .key("pane-right-top")
        .role("region")
        .label("预览区")
        .w_full()
        .h(split.top)
        .min_h(0.0)
        .padding(12.0)
        .gap(8.0)
        .fill(t.card)
        .border(1.0, t.card_border)
        .radius(radius::SM)
        .focusable(true)
        .on_key(|s: &mut AppState, ev: &KeyEvent, tx: &mut Tx| s.handle_preview_key(ev, tx))
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .child(text("预览").font(type_::LABEL).color(t.text_secondary))
                .child(play_toggle),
        )
        .child(
            text(format!("预览：{name}"))
                .key("preview-caption")
                .font(type_::TITLE)
                .color(t.text)
                .truncate(),
        )
        .child(
            text(format!(
                "播放位置 {:.1}s · 音量 {}% · 倍速 {}",
                s.preview_position, s.preview_volume, SPEED_LABELS[s.preview_speed_idx]
            ))
            .key("preview-stats")
            .font(type_::LABEL)
            .color(t.text_secondary),
        )
        .child(
            row().w_full().gap(8.0).items_center().child(slider).child(
                text(format!("滑块 {:.0}", s.slider_value))
                    .key("slider-value-label")
                    .font(type_::LABEL)
                    .color(t.text),
            ),
        )
        .child(
            row().w_full().gap(8.0).items_center().child(combo).child(
                text("↑/↓ 切换")
                    .key("combo-hint")
                    .font(type_::LABEL)
                    .color(t.text_secondary),
            ),
        )
        .child(
            text("点击空白处聚焦预览区：←/→ 快进 5 秒 · ↑/↓ 音量 · [ / ] 倍速")
                .key("preview-hint")
                .font(type_::LABEL)
                .color(t.text_secondary)
                .wrap(),
        );

    let details = col()
        .key("pane-right-bottom")
        .role("region")
        .label("详情与键盘路由日志")
        .w_full()
        .h(split.bottom)
        .min_h(0.0)
        .padding(12.0)
        .gap(6.0)
        .fill(t.card)
        .border(1.0, t.card_border)
        .radius(radius::SM)
        .child(
            text("详情与键盘路由日志")
                .font(type_::LABEL)
                .color(t.text_secondary),
        )
        .child(
            text(format!("选中条目：{name}"))
                .key("detail-selection")
                .font(type_::BODY)
                .color(t.text)
                .truncate(),
        )
        .child(
            text(format!(
                "已删除 {} 项 · 重命名 {} 项",
                s.deleted.len(),
                s.names.len()
            ))
            .key("detail-counts")
            .font(type_::LABEL)
            .color(t.text_secondary),
        )
        .child(
            text(format!(
                "浏览键：{}\n预览键：{}\n滑块：{}\n下拉：{}\n窗口键：{}",
                s.browser_keys.join(" / "),
                s.preview_keys.join(" / "),
                s.slider_keys.join(" / "),
                s.combo_keys.join(" / "),
                s.app_keys.join(" / ")
            ))
            .key("detail-routing")
            .font(type_::LABEL)
            .color(t.text_secondary)
            .wrap(),
        );

    let splitter = horizontal_splitter("split-right-h", false, t, Rc::clone(&s.layout_probe));

    col()
        .key("col-right")
        .w(width)
        .h_full()
        .min_h(0.0)
        .child(preview)
        .child(splitter)
        .child(details)
}

fn vertical_splitter(
    key: &'static str,
    kind: SplitterKind,
    t: Theme,
    probe: Rc<crate::state::LayoutProbe>,
) -> El {
    let label = match kind {
        SplitterKind::Left => "调整左栏宽度",
        SplitterKind::Right => "调整右栏宽度",
        _ => "调整栏宽",
    };
    el().key(key)
        .role("separator")
        .label(label)
        .w(ratios::SPLITTER)
        .h_full()
        .fill(t.bg)
        .hover_fill(t.hover)
        .cursor(Cursor::ResizeEw)
        .on_drag(
            move |s: &mut AppState, d: &mut Drag, _tx: &mut Tx| match d.phase {
                Phase::Down => {
                    d.set_data_rect([s.left_ratio as f32, s.right_ratio as f32, 0.0, 0.0]);
                }
                Phase::Move => {
                    let start = d.data_rect();
                    let total = probe.pane_total.get();
                    let (left, right) = ratios::drag_columns(
                        f64::from(start[0]),
                        f64::from(start[1]),
                        kind,
                        d.dx,
                        total,
                    );
                    s.left_ratio = left;
                    s.right_ratio = right;
                    s.persist_layout();
                }
                Phase::Up => {
                    if d.cancelled() {
                        let start = d.data_rect();
                        s.left_ratio = f64::from(start[0]);
                        s.right_ratio = f64::from(start[1]);
                    }
                    s.persist_layout();
                }
            },
        )
}

fn horizontal_splitter(
    key: &'static str,
    is_left: bool,
    t: Theme,
    probe: Rc<crate::state::LayoutProbe>,
) -> El {
    el().key(key)
        .role("separator")
        .label(if is_left {
            "调整左栏上下比例"
        } else {
            "调整右栏上下比例"
        })
        .w_full()
        .h(ratios::SPLITTER)
        .fill(t.bg)
        .hover_fill(t.hover)
        .cursor(Cursor::ResizeNs)
        .on_drag(
            move |s: &mut AppState, d: &mut Drag, _tx: &mut Tx| match d.phase {
                Phase::Down => {
                    let start = if is_left {
                        s.left_top_ratio
                    } else {
                        s.right_top_ratio
                    };
                    d.set_data_rect([start as f32, 0.0, 0.0, 0.0]);
                }
                Phase::Move => {
                    let start = f64::from(d.data_rect()[0]);
                    let avail = if is_left {
                        probe.left_avail.get()
                    } else {
                        probe.right_avail.get()
                    };
                    let ratio = ratios::drag_vertical(start, d.dy, avail);
                    if is_left {
                        s.left_top_ratio = ratio;
                    } else {
                        s.right_top_ratio = ratio;
                    }
                    s.persist_layout();
                }
                Phase::Up => {
                    if d.cancelled() {
                        let start = f64::from(d.data_rect()[0]);
                        if is_left {
                            s.left_top_ratio = start;
                        } else {
                            s.right_top_ratio = start;
                        }
                    }
                    s.persist_layout();
                }
            },
        )
}

fn build_modal(s: &AppState, t: Theme, accent: Color, win_w: f32, win_h: f32) -> Option<El> {
    if !s.dialog_open {
        return None;
    }
    let max = (s.work_area.0.min(win_w), s.work_area.1.min(win_h));
    let (dw, dh) = ratios::clamp_dialog_size(
        Some(s.dialog_size),
        (ratios::MIN_DIALOG_W, ratios::MIN_DIALOG_H),
        max,
        (ratios::DEFAULT_DIALOG_W, ratios::DEFAULT_DIALOG_H),
    );
    let saved = s
        .dialog_sizes
        .get(DIALOG_KEY)
        .map(|(w, h)| format!("{w:.0}×{h:.0}"))
        .unwrap_or_else(|| "无".into());

    let dialog = col()
        .key("tag-dialog")
        .role("dialog")
        .label("标签选择")
        .w(dw)
        .h(dh)
        .padding(16.0)
        .gap(10.0)
        .radius(12.0)
        .fill(t.card)
        .border(1.0, t.card_border)
        .shadow(12.0, 28.0, t.shadow)
        .modal_tx(true, AppState::close_dialog)
        .on_escape(AppState::close_dialog)
        .focus_return("open-dialog")
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .child(
                    text("标签选择")
                        .key("dialog-title")
                        .role("heading")
                        .level(2)
                        .font(type_::TITLE)
                        .color(t.text),
                )
                .child(
                    text("拖动右下角可调整大小，尺寸会被记住")
                        .font(type_::LABEL)
                        .color(t.text_secondary),
                ),
        )
        .child(
            text(format!(
                "弹窗尺寸：{:.0} × {:.0} · 已记住：{} · 工作区：{:.0} × {:.0}",
                dw, dh, saved, s.work_area.0, s.work_area.1
            ))
            .key("dialog-size-label")
            .font(type_::BODY)
            .color(t.text)
            .wrap(),
        )
        .child(
            text(if let Some(result) = &s.dialog_result {
                result.clone()
            } else {
                "模态弹窗：背景不可交互，焦点被限制在弹窗内；Enter 触发默认按钮，Esc 或点击遮罩关闭。".into()
            })
            .key("dialog-body")
            .font(type_::BODY)
            .color(t.text_secondary)
            .wrap(),
        )
        .child(el().grow(1.0))
        .child(
            row()
                .w_full()
                .justify_end()
                .items_center()
                .gap(8.0)
                .child(
                    action_button("dialog-cancel", "取消弹窗", "取消", false, t, accent)
                        .on_press(|s: &mut AppState, tx: &mut Tx| s.close_dialog(tx)),
                )
                .child(
                    action_button("dialog-ok", "确定并应用标签", "确定", true, t, accent)
                        .default_button()
                        .autofocus()
                        .on_press(|s: &mut AppState, tx: &mut Tx| s.confirm_dialog(tx)),
                ),
        )
        .child(
            el().key("dialog-grip")
                .label("拖动调整弹窗尺寸")
                .cursor(Cursor::ResizeNwse)
                .pin(None, None, Some(0.0), Some(0.0))
                .size(18.0, 18.0)
                .fill(accent.alpha(0.3))
                .radius(4.0)
                .on_drag(move |s: &mut AppState, d: &mut Drag, _tx: &mut Tx| match d.phase {
                    Phase::Down => {
                        let prev = s.dialog_sizes.get(DIALOG_KEY).copied();
                        d.set_data_rect([
                            s.dialog_size.0,
                            s.dialog_size.1,
                            prev.map(|p| p.0).unwrap_or(0.0),
                            prev.map(|p| p.1).unwrap_or(0.0),
                        ]);
                    }
                    Phase::Move => {
                        let r = d.data_rect();
                        s.set_dialog_size((r[0] + d.dx, r[1] + d.dy));
                    }
                    Phase::Up => {
                        if d.cancelled() {
                            let r = d.data_rect();
                            s.dialog_size = (r[0], r[1]);
                            if r[2] > 0.0 && r[3] > 0.0 {
                                s.dialog_sizes.insert(DIALOG_KEY.into(), (r[2], r[3]));
                            } else {
                                s.dialog_sizes.remove(DIALOG_KEY);
                            }
                        } else {
                            s.set_dialog_size(s.dialog_size);
                        }
                    }
                }),
        );

    Some(
        el().key("modal-backdrop")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .center()
            .fill(Color {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.48,
            })
            .child(dialog),
    )
}

/// 第二个窗口（查重窗口候选）：通过 `Tx::open_shared_window(SharedWindowSpec)` 打开，
/// 与主窗口共享同一 `AppState`（任一窗口修改后另一窗口下一帧自动重建）。
pub fn second_window(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let dark = cx.system_dark();
    let t = tok::theme(dark);
    let accent = tok::accent(0, dark);
    let shared_name = s
        .selected
        .map(|i| s.item_name(i))
        .unwrap_or_else(|| "（无）".into());
    let selected_count = if s.all_selected {
        s.item_count
    } else {
        usize::from(s.selected.is_some())
    };

    col()
        .key("second-window")
        .w_full()
        .h_full()
        .padding(16.0)
        .gap(10.0)
        .fill(t.bg)
        .child(
            text("查重结果 · 第二个窗口（共享同一 AppState）")
                .key("second-title")
                .font(type_::TITLE)
                .color(t.text),
        )
        .child(
            text(format!("主窗口当前选中：{shared_name}"))
                .key("second-shared-label")
                .font(type_::BODY)
                .color(t.text)
                .truncate(),
        )
        .child(
            text(format!("最近操作：{}", s.last_action))
                .key("second-action-label")
                .font(type_::LABEL)
                .color(t.text_secondary)
                .wrap(),
        )
        .child(
            text(format!(
                "已选 {selected_count} 项 · 已删除 {} 项 · 每行 {} 条 · 缩略图 {}/{}",
                s.deleted.len(),
                s.cols,
                s.thumbs.len(),
                s.thumbs.cap()
            ))
            .key("second-counts")
            .font(type_::LABEL)
            .color(t.text_secondary),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(
                    action_button(
                        "second-pick",
                        "在第二窗口选中 #1234",
                        "选中 #1234",
                        true,
                        t,
                        accent,
                    )
                    .on_press(|s: &mut AppState, _tx: &mut Tx| {
                        s.selected = Some(1234);
                        s.all_selected = false;
                        s.last_action = "第二窗口选中 #1234".into();
                    }),
                )
                .child(
                    action_button("second-close", "关闭查重窗口", "关闭窗口", false, t, accent)
                        .on_press(|_s: &mut AppState, tx: &mut Tx| {
                            tx.close_window();
                        }),
                ),
        )
        .child(el().grow(1.0))
        .child(
            text("与主窗口共享同一 AppState：任一窗口修改后，另一窗口下一帧自动重建。")
                .key("second-hint")
                .font(type_::LABEL)
                .color(t.text_secondary)
                .wrap(),
        )
}

/// 供测试/调试读取当前焦点键的文本描述（仅用于视图之外）。
pub fn describe_key(ev: &KeyEvent) -> String {
    key_label(ev)
}

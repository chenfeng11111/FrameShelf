//! Spike 1 的单一应用状态（主窗口与第二个窗口共享同一 `AppState`）。

use std::cell::Cell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};

use rune::{
    InputCause, Key, KeyEvent, PointerPress, PopupItem, PopupMenu, SharedWindowSpec, TextEdit, Tx,
    WindowHandle,
};

use crate::ratios::{
    self, DEFAULT_DIALOG_H, DEFAULT_DIALOG_W, DEFAULT_ITEMS_PER_ROW, DEFAULT_LEFT, DEFAULT_RIGHT,
    DEFAULT_TOP, MAX_ITEMS_PER_ROW, MIN_DIALOG_H, MIN_DIALOG_W, MIN_ITEMS_PER_ROW,
};
use crate::thumbs::{AcceptOutcome, LRU_CAP, ThumbMessage, ThumbStore, fake_rgba};

pub const ITEM_COUNT: usize = 10_000;
pub const SECOND_WINDOW_KEY: &str = "duplicates";
pub const DIALOG_KEY: &str = "tagPicker";

pub const SPEEDS: [f32; 5] = [0.5, 0.75, 1.0, 1.5, 2.0];
pub const SPEED_LABELS: [&str; 5] = ["0.5×", "0.75×", "1.0×", "1.5×", "2.0×"];
pub const SPEED_OPTIONS: [&str; 3] = ["原始质量", "平衡", "省空间"];

/// 视图每帧写入的布局探针（`Cell` 内部可变性，不触发视图重跑），供拖拽处理器换算比例。
#[derive(Default)]
pub struct LayoutProbe {
    pub pane_total: Cell<f32>,
    pub column_height: Cell<f32>,
    pub left_avail: Cell<f32>,
    pub right_avail: Cell<f32>,
    pub grid_viewport_h: Cell<f32>,
    pub dialog_size: Cell<(f32, f32)>,
    pub window_size: Cell<(f32, f32)>,
}

/// 滚动视口探针：`El::on_scroll_offset` 每帧写入，不触发视图重跑；缩放时用它读取当前偏移。
#[derive(Default)]
pub struct ScrollProbe {
    pub y: Cell<f64>,
    pub max_y: Cell<f64>,
    pub viewport_h: Cell<f32>,
}

pub struct AppState {
    // ── 布局比例（对应旧版 leftColumnRatio / rightColumnRatio / leftTopRatio / rightTopRatio）
    pub left_ratio: f64,
    pub right_ratio: f64,
    pub left_top_ratio: f64,
    pub right_top_ratio: f64,
    /// 模拟 settings.json 持久化结果（键名沿用旧版 camelCase）。
    pub persisted: HashMap<String, f64>,
    pub layout_probe: Rc<LayoutProbe>,
    pub scroll_probe: Rc<ScrollProbe>,

    // ── 虚拟化网格
    pub item_count: usize,
    pub cols: usize,
    pub selected: Option<usize>,
    pub all_selected: bool,
    pub names: HashMap<usize, String>,
    pub deleted: Vec<usize>,
    pub visible_rows: Range<usize>,

    // ── 缩略图异步流水线 + LRU
    pub thumbs: ThumbStore,
    pub thumb_tx: Sender<ThumbMessage>,
    pub thumb_rx: Receiver<ThumbMessage>,

    // ── 中文 TextInput：搜索 + 重命名
    pub search_edit: TextEdit,
    pub search_submitted: Option<String>,
    pub rename_edit: TextEdit,
    pub rename_target: Option<usize>,
    pub input_causes: Vec<InputCause>,

    // ── 模态弹窗与尺寸记忆
    pub dialog_open: bool,
    pub dialog_sizes: HashMap<String, (f32, f32)>,
    pub dialog_size: (f32, f32),
    pub work_area: (f32, f32),
    pub dialog_result: Option<String>,

    // ── 第二个共享状态窗口
    pub second_window_open: bool,
    pub second_window: Option<WindowHandle>,

    // ── 预览区状态与键盘路由
    pub playing: bool,
    pub preview_position: f32,
    pub preview_volume: i32,
    pub preview_speed_idx: usize,
    pub slider_value: f32,
    pub speed_choice: usize,
    pub app_keys: Vec<String>,
    pub browser_keys: Vec<String>,
    pub preview_keys: Vec<String>,
    pub slider_keys: Vec<String>,
    pub combo_keys: Vec<String>,
    pub last_action: String,
}

impl Default for AppState {
    fn default() -> Self {
        let (thumb_tx, thumb_rx) = channel();
        let mut persisted = HashMap::new();
        persisted.insert("leftColumnRatio".into(), DEFAULT_LEFT);
        persisted.insert("rightColumnRatio".into(), DEFAULT_RIGHT);
        persisted.insert("leftTopRatio".into(), DEFAULT_TOP);
        persisted.insert("rightTopRatio".into(), DEFAULT_TOP);
        persisted.insert("itemsPerRow".into(), DEFAULT_ITEMS_PER_ROW as f64);
        Self {
            left_ratio: DEFAULT_LEFT,
            right_ratio: DEFAULT_RIGHT,
            left_top_ratio: DEFAULT_TOP,
            right_top_ratio: DEFAULT_TOP,
            persisted,
            layout_probe: Rc::new(LayoutProbe::default()),
            scroll_probe: Rc::new(ScrollProbe::default()),
            item_count: ITEM_COUNT,
            cols: DEFAULT_ITEMS_PER_ROW,
            selected: Some(0),
            all_selected: false,
            names: HashMap::new(),
            deleted: Vec::new(),
            visible_rows: 0..0,
            thumbs: ThumbStore::new(LRU_CAP),
            thumb_tx,
            thumb_rx,
            search_edit: TextEdit::default(),
            search_submitted: None,
            rename_edit: TextEdit::default(),
            rename_target: None,
            input_causes: Vec::new(),
            dialog_open: false,
            dialog_sizes: HashMap::new(),
            dialog_size: (DEFAULT_DIALOG_W, DEFAULT_DIALOG_H),
            work_area: (1280.0, 800.0),
            dialog_result: None,
            second_window_open: false,
            second_window: None,
            playing: true,
            preview_position: 30.0,
            preview_volume: 50,
            preview_speed_idx: 2, // 1.0×
            slider_value: 5.0,
            speed_choice: 0,
            app_keys: Vec::new(),
            browser_keys: Vec::new(),
            preview_keys: Vec::new(),
            slider_keys: Vec::new(),
            combo_keys: Vec::new(),
            last_action: "就绪".into(),
        }
    }
}

pub fn key_label(ev: &KeyEvent) -> String {
    let mut s = String::new();
    if ev.mods.ctrl {
        s.push_str("Ctrl+");
    }
    if ev.mods.shift {
        s.push_str("Shift+");
    }
    if ev.mods.alt {
        s.push_str("Alt+");
    }
    s.push_str(&match &ev.key {
        Key::Left => "Left".into(),
        Key::Right => "Right".into(),
        Key::Up => "Up".into(),
        Key::Down => "Down".into(),
        Key::Home => "Home".into(),
        Key::End => "End".into(),
        Key::PageUp => "PageUp".into(),
        Key::PageDown => "PageDown".into(),
        Key::Delete => "Delete".into(),
        Key::Enter => "Enter".into(),
        Key::Escape => "Esc".into(),
        Key::Function(n) => format!("F{n}"),
        Key::Command(c) => format!("Command({c})"),
        Key::Text(t) => format!("Text({t})"),
        other => format!("{other:?}"),
    });
    s
}

impl AppState {
    // ── 布局持久化 ────────────────────────────────────────────────────────────────

    pub fn persist_layout(&mut self) {
        self.persisted
            .insert("leftColumnRatio".into(), self.left_ratio);
        self.persisted
            .insert("rightColumnRatio".into(), self.right_ratio);
        self.persisted
            .insert("leftTopRatio".into(), self.left_top_ratio);
        self.persisted
            .insert("rightTopRatio".into(), self.right_top_ratio);
        self.persisted
            .insert("itemsPerRow".into(), self.cols as f64);
    }

    pub fn apply_persisted(&mut self, key: &str) {
        if let Some(&value) = self.persisted.get(key) {
            match key {
                "leftColumnRatio" => self.left_ratio = value,
                "rightColumnRatio" => self.right_ratio = value,
                "leftTopRatio" => self.left_top_ratio = value,
                "rightTopRatio" => self.right_top_ratio = value,
                "itemsPerRow" => self.cols = ratios::clamp_items_per_row(value.round() as usize),
                _ => {}
            }
        }
    }

    // ── 网格与缩略图 ──────────────────────────────────────────────────────────────

    pub fn item_name(&self, idx: usize) -> String {
        self.names
            .get(&idx)
            .cloned()
            .unwrap_or_else(|| format!("媒体 {:05}", idx + 1))
    }

    pub fn select_item(&mut self, idx: usize) {
        self.selected = Some(idx);
        self.all_selected = false;
    }

    /// 只对当前可见行覆盖的条目发请求；丢弃已经滚出可见范围的旧请求（其结果到达时判为过期）。
    pub fn on_visible_rows(&mut self, rows: Range<usize>) {
        self.visible_rows = rows.clone();
        let cols = self.cols.max(1);
        let rows_total = self.item_count.div_ceil(cols);
        let start_row = rows.start.min(rows_total);
        let end_row = rows.end.min(rows_total);
        let item_start = start_row * cols;
        let item_end = (end_row * cols).min(self.item_count);
        self.thumbs
            .drop_pending_except(|item| item >= item_start && item < item_end);
        let tx = self.thumb_tx.clone();
        for item in item_start..item_end {
            self.thumbs.request(item, &tx);
        }
    }

    /// 把后台任务结果收回主线程：只有 token 仍匹配的结果才写入 `Pixels` 并进入 LRU。
    pub fn poll_thumbs(&mut self) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.thumb_rx.try_recv() {
            if self.thumbs.accept(msg) == AcceptOutcome::Accepted {
                changed = true;
            }
        }
        changed
    }

    /// 缩放并保持顶部条目位置。`tx.scroll_to_instant` 在本次提交布局后生效。
    pub fn set_cols_anchored(&mut self, new_cols: usize, tx: &mut Tx) {
        let new_cols = ratios::clamp_items_per_row(new_cols);
        if new_cols == self.cols {
            return;
        }
        let old_cols = self.cols;
        let old_pitch = ratios::row_pitch(old_cols);
        let new_pitch = ratios::row_pitch(new_cols);
        let offset_y = self.scroll_probe.y.get();
        let (top_item, target_y) = ratios::zoom_anchor(
            offset_y,
            old_cols,
            new_cols,
            old_pitch,
            new_pitch,
            self.item_count,
        );
        self.cols = new_cols;
        self.scroll_probe.y.set(target_y);
        self.persist_layout();
        tx.scroll_to_instant("grid-scroll", 0.0, target_y as f32);
        tx.instant();
        self.last_action = format!("缩放：每行 {new_cols} 条（保持顶部条目 #{top_item}）");
    }

    pub fn zoom_in(&mut self, tx: &mut Tx) {
        if self.cols > MIN_ITEMS_PER_ROW {
            self.set_cols_anchored(self.cols - 1, tx);
        }
    }

    pub fn zoom_out(&mut self, tx: &mut Tx) {
        if self.cols < MAX_ITEMS_PER_ROW {
            self.set_cols_anchored(self.cols + 1, tx);
        }
    }

    // ── 搜索与重命名 ──────────────────────────────────────────────────────────────

    pub fn submit_search(&mut self) {
        let query = self.search_edit.text.trim().to_owned();
        self.search_submitted = Some(query.clone());
        self.last_action = if query.is_empty() {
            "搜索：（空）".into()
        } else {
            format!("搜索：{query}")
        };
        // 模拟筛选条件变化：尚未返回的旧缩略图请求全部作废（结果到达时被丢弃）。
        self.thumbs.cancel_all();
    }

    pub fn begin_rename(&mut self, idx: usize, tx: &mut Tx) {
        let name = self.item_name(idx);
        self.rename_edit = TextEdit::new(name);
        self.rename_target = Some(idx);
        self.last_action = format!("重命名 #{idx}");
        tx.focus("rename-input", true);
    }

    pub fn commit_rename(&mut self, tx: &mut Tx) {
        if let Some(idx) = self.rename_target.take() {
            let name = self.rename_edit.text.trim().to_owned();
            if name.is_empty() {
                self.last_action = format!("取消重命名 #{idx}（名称为空）");
            } else {
                self.names.insert(idx, name.clone());
                self.last_action = format!("重命名 #{idx} → {name}");
            }
        }
        tx.focus("pane-center", true);
    }

    pub fn cancel_rename(&mut self, tx: &mut Tx) {
        if let Some(idx) = self.rename_target.take() {
            self.last_action = format!("取消重命名 #{idx}");
        }
        tx.focus("pane-center", true);
    }

    // ── 中文弹窗 ────────────────────────────────────────────────────────────────

    pub fn open_dialog(&mut self) {
        let (w, h) = ratios::clamp_dialog_size(
            self.dialog_sizes.get(DIALOG_KEY).copied(),
            (MIN_DIALOG_W, MIN_DIALOG_H),
            self.work_area,
            (DEFAULT_DIALOG_W, DEFAULT_DIALOG_H),
        );
        self.dialog_size = (w, h);
        self.dialog_open = true;
        self.dialog_result = None;
    }

    pub fn close_dialog(&mut self, tx: &mut Tx) {
        self.dialog_open = false;
        self.last_action = "已关闭弹窗".into();
        tx.focus("open-dialog", true);
    }

    /// 拖动弹窗右下角时夹取到 `[min, work_area]` 并立即记忆（关闭后重新打开沿用）。
    /// 交互拖拽使用 `clamp_resized_size`：反向拖过头夹到最小尺寸，而不是回退默认尺寸。
    pub fn set_dialog_size(&mut self, size: (f32, f32)) {
        let clamped = ratios::clamp_resized_size(
            size.0,
            size.1,
            (MIN_DIALOG_W, MIN_DIALOG_H),
            self.work_area,
            (DEFAULT_DIALOG_W, DEFAULT_DIALOG_H),
        );
        self.dialog_size = clamped;
        self.dialog_sizes.insert(DIALOG_KEY.into(), clamped);
    }

    pub fn confirm_dialog(&mut self, tx: &mut Tx) {
        let size = self.dialog_size;
        self.dialog_sizes.insert(DIALOG_KEY.into(), size);
        self.dialog_result = Some(format!(
            "已应用标签（弹窗尺寸 {:.0}×{:.0}）",
            size.0, size.1
        ));
        self.last_action = self.dialog_result.clone().unwrap_or_default();
        self.close_dialog(tx);
    }

    // ── 第二个共享状态窗口 ───────────────────────────────────────────────────────

    pub fn open_second_window(&mut self, tx: &mut Tx) {
        let (w, h) = ratios::clamp_dialog_size(
            self.dialog_sizes.get("duplicateVideos").copied(),
            (480.0, 360.0),
            self.work_area,
            (720.0, 520.0),
        );
        let handle = tx.open_shared_window(
            SharedWindowSpec::new(
                SECOND_WINDOW_KEY,
                "FrameShelf · 查重（共享 AppState）",
                (w, h),
                crate::view::second_window,
            )
            .min_size((320.0, 240.0))
            .on_close(|s: &mut AppState, _| {
                s.second_window_open = false;
                s.second_window = None;
                s.last_action = "查重窗口已关闭".into();
            }),
        );
        self.second_window = Some(handle);
        self.second_window_open = true;
        self.last_action = "已打开查重窗口".into();
    }

    // ── 右键菜单 ────────────────────────────────────────────────────────────────

    pub fn open_card_menu(&self, idx: usize, press: PointerPress, tx: &mut Tx) {
        let menu = PopupMenu::new()
            .item(PopupItem::new("open", "打开"))
            .item(PopupItem::new("rename", "重命名"))
            .item(PopupItem::new("duplicate", "创建副本").enabled(false))
            .separator()
            .item(PopupItem::new("delete", "移到回收站").destructive(true));
        tx.popup_menu(
            menu,
            press,
            move |s: &mut AppState, picked, tx| match picked {
                Some("open") => s.last_action = format!("打开 #{idx}"),
                Some("rename") => s.begin_rename(idx, tx),
                Some("delete") => {
                    s.deleted.push(idx);
                    s.last_action = format!("删除 #{idx}");
                }
                Some(other) => s.last_action = format!("菜单项 {other}"),
                None => s.last_action = "菜单已取消".into(),
            },
        );
    }

    // ── 键盘路由 ────────────────────────────────────────────────────────────────

    /// 浏览区聚焦时的按键：方向键、Home/End/PageUp/PageDown、Delete、F2、Ctrl+A、Enter、Esc。
    pub fn handle_browser_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if tx.text_focused() {
            return false;
        }
        let ctrl_a = (ev.mods.ctrl || ev.mods.cmd)
            && (matches!(&ev.key, Key::Text(t) if t.eq_ignore_ascii_case("a"))
                || matches!(ev.key, Key::Command('a')));
        let handled = if ctrl_a {
            if self.item_count > 0 {
                self.all_selected = true;
                self.selected = Some(self.selected.unwrap_or(0));
                self.last_action = format!("全选 {} 项", self.item_count);
            }
            true
        } else {
            match &ev.key {
                Key::Left
                | Key::Right
                | Key::Up
                | Key::Down
                | Key::Home
                | Key::End
                | Key::PageUp
                | Key::PageDown => {
                    if self.item_count > 0 {
                        let cols = self.cols.max(1);
                        let page = cols * 5;
                        let last = self.item_count - 1;
                        let target = match self.selected {
                            None => match ev.key {
                                Key::End => last,
                                _ => 0,
                            },
                            Some(cur) => match ev.key {
                                Key::Left => cur.saturating_sub(1),
                                Key::Right => (cur + 1).min(last),
                                Key::Up => cur.saturating_sub(cols),
                                Key::Down => (cur + cols).min(last),
                                Key::Home => 0,
                                Key::End => last,
                                Key::PageUp => cur.saturating_sub(page),
                                Key::PageDown => (cur + page).min(last),
                                _ => cur,
                            },
                        };
                        self.selected = Some(target);
                        self.all_selected = false;
                        self.last_action = format!("选中 #{target}");
                    }
                    true
                }
                Key::Delete => {
                    if let Some(idx) = self.selected {
                        self.deleted.push(idx);
                        self.last_action = format!("删除 #{idx}");
                    }
                    true
                }
                Key::Function(2) => {
                    if let Some(idx) = self.selected {
                        self.begin_rename(idx, tx);
                    }
                    true
                }
                Key::Enter => {
                    if let Some(idx) = self.selected {
                        self.last_action = format!("打开 #{idx}");
                    }
                    true
                }
                Key::Escape => {
                    if self.rename_target.is_some() {
                        self.cancel_rename(tx);
                    } else if self.selected.take().is_some() {
                        self.all_selected = false;
                        self.last_action = "清除选择".into();
                    }
                    true
                }
                Key::Text(t) if (ev.mods.ctrl || ev.mods.cmd) && t.eq_ignore_ascii_case("m") => {
                    if let Some(idx) = self.selected {
                        self.last_action = format!("移动到… #{idx}");
                    }
                    true
                }
                _ => false,
            }
        };
        if handled {
            self.browser_keys.push(key_label(ev));
        }
        handled
    }

    /// 预览区聚焦时的播放快捷键（仅播放模式）：←/→ 快退/快进 5 秒，↑/↓ 音量，[ / ] 倍速。
    pub fn handle_preview_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if tx.text_focused() {
            return false;
        }
        // 滑块/下拉框聚焦时方向键归控件（它们自己的 on_step / on_key 先消费，这里是防御性判断）。
        if matches!(tx.focused(), Some("volume-slider") | Some("speed-combo")) {
            return false;
        }
        if !self.playing {
            return false;
        }
        let handled = match &ev.key {
            Key::Left => {
                self.preview_position = (self.preview_position - 5.0).max(0.0);
                self.last_action = format!("快退 5 秒 → {:.0}s", self.preview_position);
                true
            }
            Key::Right => {
                self.preview_position += 5.0;
                self.last_action = format!("快进 5 秒 → {:.0}s", self.preview_position);
                true
            }
            Key::Up => {
                self.preview_volume = (self.preview_volume + 5).min(100);
                self.last_action = format!("音量 {}%", self.preview_volume);
                true
            }
            Key::Down => {
                self.preview_volume = (self.preview_volume - 5).max(0);
                self.last_action = format!("音量 {}%", self.preview_volume);
                true
            }
            Key::Text(t) if t == "[" => {
                self.preview_speed_idx = self.preview_speed_idx.saturating_sub(1);
                self.last_action = format!("倍速 {}", SPEED_LABELS[self.preview_speed_idx]);
                true
            }
            Key::Text(t) if t == "]" => {
                self.preview_speed_idx = (self.preview_speed_idx + 1).min(SPEED_LABELS.len() - 1);
                self.last_action = format!("倍速 {}", SPEED_LABELS[self.preview_speed_idx]);
                true
            }
            _ => false,
        };
        if handled {
            self.preview_keys.push(key_label(ev));
        } else {
            // 预览区未处理的键继续冒泡到 AppSpec::on_key。
            self.preview_keys.push(format!("未处理:{}", key_label(ev)));
        }
        handled
    }

    /// 滑块 `El::on_step`：左侧/方向键归控件调整值。
    pub fn step_slider(&mut self, delta: i32) {
        self.slider_value = (self.slider_value + delta as f32).clamp(0.0, 10.0);
        self.slider_keys.push(format!("on_step({delta:+})"));
        self.last_action = format!("滑块 = {:.0}", self.slider_value);
    }

    /// 下拉框（倍速选择）键盘：上下键切换选项。
    pub fn handle_combo_key(&mut self, ev: &KeyEvent) -> bool {
        let handled = match &ev.key {
            Key::Up => {
                self.speed_choice = self.speed_choice.saturating_sub(1);
                true
            }
            Key::Down => {
                self.speed_choice = (self.speed_choice + 1).min(SPEED_OPTIONS.len() - 1);
                true
            }
            _ => false,
        };
        if handled {
            self.combo_keys.push(key_label(ev));
            self.last_action = format!("输出质量：{}", SPEED_OPTIONS[self.speed_choice]);
        }
        handled
    }

    // ── 快照场景辅助 ────────────────────────────────────────────────────────────

    /// 同步生成前 `count` 张缩略图（仅用于 --snap 截图场景，不经过异步队列）。
    pub fn prime_thumbs_sync(&mut self, count: usize) {
        for item in 0..count.min(self.item_count) {
            let token = self.thumbs.issue(item).unwrap_or(0);
            if token != 0 {
                self.thumbs.accept(ThumbMessage {
                    item,
                    token,
                    rgba: fake_rgba(item),
                });
            }
        }
    }
}

/// `AppSpec::poll`：每帧尝试回收后台缩略图任务结果；只在有新图写入 `Pixels` 时请求重建视图。
pub fn poll_thumbs(s: &mut AppState, _now: f64, tx: &mut Tx) -> bool {
    let changed = s.poll_thumbs();
    if changed {
        tx.instant();
    }
    changed
}

/// `AppSpec::on_key`：没有被聚焦控件/页面处理器消费的键落到这里，仅记录用于验证路由。
pub fn app_on_key(s: &mut AppState, ev: &KeyEvent, _tx: &mut Tx) -> bool {
    let label = key_label(ev);
    s.last_action = format!("窗口级按键：{label}");
    s.app_keys.push(label);
    true
}

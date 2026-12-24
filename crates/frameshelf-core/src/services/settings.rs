//! 应用级设置服务（`settings.json` 读写、旧字段换算、默认值与边界处理）。
//!
//! 对应旧版 `Services/AppSettingsService.cs`（以及 `IAppSettingsService.cs` 的职责）。
//! 设置文件默认位于 `%LOCALAPPDATA%\FrameShelf\settings.json`，字段与
//! [`AppSettings`] 的顶层字段对应（严格 camelCase；含 Rust 版新增的 `theme`）；
//! 旧版 `ffmpegPath` 字段已废弃，读取时忽略、保存时不再写出。
//!
//! 本模块把文件 IO 与纯逻辑分开：
//!
//! - [`AppSettingsService`] 负责路径、读取、损坏文件改名（`.bad`）与原子写入；
//! - [`sanitize`]、[`add_recent_library`]、[`remove_recent_library`] 是不访问文件的纯函数，
//!   便于调用方在任意时刻复用与单元测试。
//!
//! 与旧版一致：
//!
//! - 文件不存在时 [`AppSettingsService::load`] 返回默认值；
//! - JSON 反序列化失败（确认损坏）时，把原文件改名为 `<文件名>.bad-<唯一标识>`（绝不覆盖
//!   已有备份）并返回默认值；
//! - 读取失败（权限、共享冲突等 IO 错误）时文件保持原样；[`AppSettingsService::load_checked`]
//!   会把这种情况单独报告为 [`SettingsLoad::Unreadable`]，调用方据此避免覆盖原文件；
//! - 旧版像素字段 `leftColumnWidth` / `rightColumnWidth` 在加载时按
//!   `max(1, windowWidth - 2 × 5)` 换算为比例并清空，之后不再写回；
//! - [`AppSettingsService::save`] 先写同目录下的 `.<文件名>.<唯一标识>.tmp`，再原子改名覆盖目标，
//!   失败时尽量清理临时文件并返回错误。
//!
//! 时间戳（`RecentLibrary.last_opened`）在模型中是 RFC 3339 文本；核心层不依赖时间库，
//! 所以 [`add_recent_library`] 由调用方通过 `now` 参数提供当前时间文本。
//! 默认路径只读取环境变量 `LOCALAPPDATA`，不调用 Windows API；变量缺失或为空时
//! [`AppSettingsService::default_path`] 返回 `None`。

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Map, Value};

use crate::error::{Error, Result};
use crate::models::{AppSettings, Library, RecentLibrary, WindowSize};
use crate::rules::{browse_zoom, column_ratios, duplicate_scan, playback_rates, rating_note};

/// 最近打开的资源库最多保留的条数（对应旧版 `MaxRecentLibraries = 10`）。
pub const MAX_RECENT_LIBRARIES: usize = 10;

/// 存储的弹窗尺寸上限：超过该值即视为损坏的值（对应旧版 `MaxStoredWindowSize`）。
pub const MAX_STORED_WINDOW_SIZE: f64 = 100_000.0;

/// 默认路径中的目录名。
const SETTINGS_DIRECTORY_NAME: &str = "FrameShelf";

/// 默认路径中的文件名。
const SETTINGS_FILE_NAME: &str = "settings.json";

/// 主窗口单个分隔条的宽度，单位为设备无关像素（旧版 `SplitterWidth`）。
const SPLITTER_WIDTH: f64 = 5.0;

/// 默认主窗口宽度（旧版 `WindowWidth = 1320`）。
const DEFAULT_WINDOW_WIDTH: f64 = 1320.0;

/// 默认主窗口高度（旧版 `WindowHeight = 840`）。
const DEFAULT_WINDOW_HEIGHT: f64 = 840.0;

/// 主窗口最小宽度（旧版 `SanitizeSize(..., 1320, 800)`）。
const MIN_WINDOW_WIDTH: f64 = 800.0;

/// 主窗口最小高度（旧版 `SanitizeSize(..., 840, 500)`）。
const MIN_WINDOW_HEIGHT: f64 = 500.0;

/// 上下比例的默认值（旧版 `LeftTopRatio` / `RightTopRatio` 的默认 0.6）。
const DEFAULT_TOP_RATIO: f64 = 0.6;

/// 上下比例允许的最小值。
const MIN_TOP_RATIO: f64 = 0.15;

/// 上下比例允许的最大值。
const MAX_TOP_RATIO: f64 = 0.85;

/// 生成临时文件唯一标识的进程内计数器。
static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 读写应用级设置文件的服务。
///
/// 服务本身不保存“当前设置”，每次 [`load`](Self::load) 返回清洗后的
/// [`AppSettings`]，每次 [`save`](Self::save) 写入调用方传入的设置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSettingsService {
    settings_path: PathBuf,
}

impl AppSettingsService {
    /// 创建一个将设置存储到指定路径的服务。
    ///
    /// 路径不能为空或仅空白（对应旧版 `ArgumentException.ThrowIfNullOrWhiteSpace`），
    /// 相对路径会基于当前工作目录规范化为绝对路径（对应旧版 `Path.GetFullPath`）。
    pub fn new(path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();

        if is_blank_path(&path) {
            return Err(Error::Invalid("设置文件路径无效。".to_string()));
        }

        let settings_path = make_absolute(&path)?;
        Ok(Self { settings_path })
    }

    /// 默认设置文件路径：`%LOCALAPPDATA%\FrameShelf\settings.json`。
    ///
    /// 核心层不调用 Windows API（`SHGetKnownFolderPath` 等），只读取环境变量
    /// `LOCALAPPDATA`。变量未设置或为空时返回 `None`，由调用方决定如何提示或回退。
    pub fn default_path() -> Option<PathBuf> {
        default_path_from_local_appdata(std::env::var_os("LOCALAPPDATA"))
    }

    /// 本服务使用的设置文件路径（绝对路径）。
    pub fn path(&self) -> &Path {
        &self.settings_path
    }

    /// 从磁盘加载设置并执行边界清洗。
    ///
    /// 永不失败：文件不存在（或不是普通文件）时返回 [`AppSettings::default`]；
    /// 读取失败、JSON 损坏或字段类型非法时，把原文件改名为 `<文件名>.bad-<唯一标识>`
    /// （绝不覆盖已有备份）并返回默认值。未知 JSON 字段被忽略，缺失字段使用默认值。
    /// 读取失败（IO 错误）时文件保持原样，详见 [`load_checked`](Self::load_checked)。
    pub fn load(&self) -> AppSettings {
        match self.load_checked() {
            SettingsLoad::Loaded(settings)
            | SettingsLoad::Discarded {
                defaults: settings, ..
            }
            | SettingsLoad::Unreadable {
                defaults: settings, ..
            } => settings,
        }
    }

    /// 与 [`load`](Self::load) 相同，但在读取失败时返回提示文本。
    pub fn load_with_notice(&self) -> (AppSettings, Option<String>) {
        match self.load_checked() {
            SettingsLoad::Loaded(settings) => (settings, None),
            SettingsLoad::Discarded { defaults, notice } => (defaults, Some(notice)),
            SettingsLoad::Unreadable { defaults, error } => (
                defaults,
                Some(format!(
                    "设置文件暂时无法读取（{error}），本次使用默认设置，原文件未被修改。"
                )),
            ),
        }
    }

    /// 读取设置并区分“确认损坏”与“暂时无法读取”。
    ///
    /// - [`SettingsLoad::Loaded`]：正常读取，或文件不存在（使用默认值）；
    /// - [`SettingsLoad::Discarded`]：JSON 无法解析，文件已改名为唯一的 `.bad-<标识>` 备份；
    /// - [`SettingsLoad::Unreadable`]：权限、共享冲突等 IO 错误。文件保持原样，
    ///   调用方应避免在本次会话中覆盖它（例如不注入设置存储）。
    pub fn load_checked(&self) -> SettingsLoad {
        match self.read_settings() {
            Ok(settings) => SettingsLoad::Loaded(settings),
            Err(error) if matches!(error, Error::Json(_)) => {
                let backup = self.move_to_bad_file();
                let notice = match backup {
                    Some(path) => format!(
                        "旧版设置读取失败（{error}），已把原文件改名为 {} 并使用新版默认设置。",
                        path.display()
                    ),
                    None => format!("旧版设置读取失败（{error}），已使用新版默认设置。"),
                };
                SettingsLoad::Discarded {
                    defaults: AppSettings::default(),
                    notice,
                }
            }
            Err(error) => SettingsLoad::Unreadable {
                defaults: AppSettings::default(),
                error: error.to_string(),
            },
        }
    }

    /// 将设置以 camelCase、2 空格缩进的 JSON 原子写入磁盘。
    ///
    /// 会创建缺失的父目录；先写入同目录临时文件 `.<文件名>.<标识>.tmp` 并落盘，再替换目标文件。
    /// 任一步骤失败（包括无法写入或改名）都会尽量删除临时文件并返回错误。
    /// 与旧版一致，本方法不会在写入前清洗传入的设置。
    pub fn save(&self, settings: &AppSettings) -> Result<()> {
        let directory = self
            .settings_path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .ok_or_else(|| Error::Invalid("设置文件路径无效。".to_string()))?;
        let file_name = self
            .settings_path
            .file_name()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| Error::Invalid("设置文件路径无效。".to_string()))?;

        std::fs::create_dir_all(directory)?;

        let json = serde_json::to_string_pretty(settings)?;
        let (temp_path, mut file) = create_temp_file(directory, file_name)?;

        let write_result = file
            .write_all(json.as_bytes())
            .and_then(|()| file.sync_all());
        drop(file);

        let result = match write_result {
            Ok(()) => replace_with_retry(&temp_path, &self.settings_path).map_err(Error::from),
            Err(error) => Err(Error::from(error)),
        };

        // 对应旧版 finally：改名成功后临时文件已不存在，失败时尽力清理。
        let _ = std::fs::remove_file(&temp_path);
        result
    }

    fn read_settings(&self) -> Result<AppSettings> {
        // 旧版 File.Exists 对目录返回 false；这里同样把目录等非普通文件视为“不存在”。
        if !self.settings_path.is_file() {
            return Ok(AppSettings::default());
        }

        // 读取失败原样返回 IO 错误（只有解析失败才说明文件内容损坏）。
        let json = std::fs::read_to_string(&self.settings_path)?;
        let mut settings = parse_settings(&json)?;
        sanitize(&mut settings);
        Ok(settings)
    }

    /// 把损坏的设置文件改名为 `<settings.json>.bad-<唯一标识>`，返回备份路径。
    ///
    /// 名称唯一：绝不覆盖或删除已有的 `.bad` 备份。失败时返回 `None`，原文件保持原样。
    fn move_to_bad_file(&self) -> Option<PathBuf> {
        if !self.settings_path.is_file() {
            return None;
        }

        let file_name = self
            .settings_path
            .file_name()?
            .to_string_lossy()
            .into_owned();
        for _ in 0..16 {
            let mut bad_name = OsString::from(format!("{file_name}.bad-"));
            bad_name.push(temp_file_token());
            let bad_path = self.settings_path.with_file_name(bad_name);
            if bad_path.exists() {
                continue;
            }
            return std::fs::rename(&self.settings_path, &bad_path)
                .ok()
                .map(|()| bad_path);
        }
        None
    }
}

/// [`AppSettingsService::load_checked`] 的结果分类。
#[derive(Debug, Clone, PartialEq)]
pub enum SettingsLoad {
    /// 正常读取（或文件不存在，使用默认值）。
    Loaded(AppSettings),
    /// 内容确认损坏（JSON 无法解析）：原文件已改名为唯一的 `.bad-<标识>` 备份，使用默认值。
    Discarded {
        defaults: AppSettings,
        notice: String,
    },
    /// 暂时无法读取（权限、共享冲突等 IO 错误）：文件保持原样，使用默认值。
    Unreadable {
        defaults: AppSettings,
        error: String,
    },
}

/// 解析设置 JSON。
///
/// 先解析为 [`serde_json::Value`]，把旧版 `System.Text.Json` 容忍的引用类型 `null`
/// 归一化后再反序列化为 [`AppSettings`]：
///
/// - `ratingNote: null` → `""`（旧版 `RatingNoteRules.Normalize(null)`）；
/// - `recentLibraries: null` → `[]`，数组中的 `null` 项跳过，条目 `path` / `name` 为
///   `null` 时分别按 `""` 处理（随后空 `path` 条目在清洗时被丢弃）；
/// - `dialogSizes: null` → `{}`，值为 `null` 的条目跳过。
///
/// 非可空值类型收到 `null`、顶层不是对象、字段类型错误或整体不是合法 JSON 时仍返回错误，
/// 由 [`AppSettingsService::load`] 走损坏文件路径（与旧版一致）。
fn parse_settings(json: &str) -> Result<AppSettings> {
    // 顶层必须是 JSON 对象（旧版 System.Text.Json 对 `null`、数组等同样视为损坏）。
    let mut object: Map<String, Value> = serde_json::from_str(json)?;
    normalize_legacy_nulls(&mut object);
    Ok(serde_json::from_value(Value::Object(object))?)
}

fn normalize_legacy_nulls(object: &mut Map<String, Value>) {
    if object.get("ratingNote").is_some_and(Value::is_null) {
        object.insert("ratingNote".to_string(), Value::String(String::new()));
    }

    if object.get("recentLibraries").is_some_and(Value::is_null) {
        object.insert("recentLibraries".to_string(), Value::Array(Vec::new()));
    }

    if let Some(Value::Array(entries)) = object.get_mut("recentLibraries") {
        entries.retain(|entry| !entry.is_null());

        for entry in entries {
            let Some(entry) = entry.as_object_mut() else {
                continue;
            };

            if entry.get("path").is_some_and(Value::is_null) {
                entry.insert("path".to_string(), Value::String(String::new()));
            }

            if entry.get("name").is_some_and(Value::is_null) {
                entry.insert("name".to_string(), Value::String(String::new()));
            }
        }
    }

    if object.get("dialogSizes").is_some_and(Value::is_null) {
        object.insert("dialogSizes".to_string(), Value::Object(Map::new()));
    }

    if let Some(Value::Object(sizes)) = object.get_mut("dialogSizes") {
        sizes.retain(|_, size| !size.is_null());
    }
}

/// 按旧版 `AppSettingsService.Sanitize` 的顺序与边界清洗设置。
///
/// 逐项对应 `docs/DATA_COMPATIBILITY.md` §4.2：
///
/// 1. 窗口宽高：有限值取最小尺寸，非有限值回退默认值（1320 / 840，最小 800 / 500）；
/// 2. 窗口位置：非有限值 → `None`；
/// 3. 旧像素栏宽换算为比例并清空；
/// 4. 三栏比例经 [`column_ratios::normalize`]；
/// 5. 查重预览比例夹到 `[0.15, 0.75]`，非有限值回退 `0.3134`；
/// 6. 查重容差吸附到 `{0, 50, 100, 200, 500, 1000}`，画面相似度容差吸附到 `{90, 95, 100}`；
/// 7. 上下比例夹到 `[0.15, 0.85]`，非有限值回退 `0.6`；
/// 8. 每行数量夹到 `[2, 10]`；
/// 9. 播放速度吸附到可用档位；
/// 10. 评分备注去首尾空白并截断到 2000 个 UTF-16 码元；
/// 11. 缩略图缓存上限负值回退默认值，`0` 保留为不限；
/// 12. 最近资源库跳过空 `path` 条目并最多保留前 10 条；
/// 13. 弹窗尺寸丢弃空键与不可用尺寸（有限、`> 0`、`≤ 100000`），键去首尾空白，
///     大小写不敏感地覆盖重复键并保留原键写法。
pub fn sanitize(settings: &mut AppSettings) {
    settings.window_width = sanitize_size(
        settings.window_width,
        DEFAULT_WINDOW_WIDTH,
        MIN_WINDOW_WIDTH,
    );
    settings.window_height = sanitize_size(
        settings.window_height,
        DEFAULT_WINDOW_HEIGHT,
        MIN_WINDOW_HEIGHT,
    );

    settings.window_left = sanitize_coordinate(settings.window_left);
    settings.window_top = sanitize_coordinate(settings.window_top);

    migrate_legacy_column_widths(settings);
    let (left, right) =
        column_ratios::normalize(settings.left_column_ratio, settings.right_column_ratio);
    settings.left_column_ratio = left;
    settings.right_column_ratio = right;

    settings.duplicate_preview_ratio = sanitize_range(
        settings.duplicate_preview_ratio,
        AppSettings::MIN_DUPLICATE_PREVIEW_RATIO,
        AppSettings::MAX_DUPLICATE_PREVIEW_RATIO,
        AppSettings::DEFAULT_DUPLICATE_PREVIEW_RATIO,
    );

    settings.duplicate_tolerance_ms =
        duplicate_scan::resolve_tolerance(settings.duplicate_tolerance_ms).tolerance_ms;
    settings.duplicate_picture_tolerance_percent =
        duplicate_scan::resolve_picture_tolerance(settings.duplicate_picture_tolerance_percent)
            .percent;

    settings.left_top_ratio = sanitize_ratio(settings.left_top_ratio);
    settings.right_top_ratio = sanitize_ratio(settings.right_top_ratio);
    settings.items_per_row = browse_zoom::clamp(settings.items_per_row);

    settings.playback_rate = playback_rates::normalize(settings.playback_rate);
    settings.playback_volume = settings.playback_volume.clamp(0, 100);
    let normalized_note = rating_note::normalize(Some(&settings.rating_note));
    settings.rating_note = normalized_note;

    if settings.thumbnail_cache_limit_bytes < 0 {
        settings.thumbnail_cache_limit_bytes = AppSettings::DEFAULT_THUMBNAIL_CACHE_LIMIT_BYTES;
    }

    settings.recent_libraries =
        sanitize_recent_libraries(std::mem::take(&mut settings.recent_libraries));
    settings.dialog_sizes = sanitize_dialog_sizes(std::mem::take(&mut settings.dialog_sizes));
    settings.skipped_version = settings
        .skipped_version
        .take()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
}

/// 把旧版像素栏宽换算为比例并清空像素字段。
///
/// 各栏位共享的宽度等于（清洗后的）窗口宽度减去两个 5 像素分隔条，最小为 1。
/// 存在的像素字段会覆盖对应的比例字段，随后两个像素字段都被清空。
fn migrate_legacy_column_widths(settings: &mut AppSettings) {
    let shared = (settings.window_width - 2.0 * SPLITTER_WIDTH).max(1.0);

    if let Some(left) = settings.left_column_width {
        settings.left_column_ratio = left / shared;
    }

    if let Some(right) = settings.right_column_width {
        settings.right_column_ratio = right / shared;
    }

    settings.left_column_width = None;
    settings.right_column_width = None;
}

fn sanitize_recent_libraries(entries: Vec<RecentLibrary>) -> Vec<RecentLibrary> {
    let mut sanitized = Vec::with_capacity(entries.len().min(MAX_RECENT_LIBRARIES));

    for entry in entries {
        if entry.path.trim().is_empty() {
            continue;
        }

        sanitized.push(entry);

        if sanitized.len() == MAX_RECENT_LIBRARIES {
            break;
        }
    }

    sanitized
}

fn sanitize_dialog_sizes(sizes: BTreeMap<String, WindowSize>) -> BTreeMap<String, WindowSize> {
    let mut sanitized = BTreeMap::new();

    for (key, size) in sizes {
        let trimmed = key.trim();

        if trimmed.is_empty() || !is_usable_size(size.width) || !is_usable_size(size.height) {
            continue;
        }

        insert_dialog_size(&mut sanitized, trimmed, size);
    }

    sanitized
}

/// 以大小写不敏感方式写入弹窗尺寸，保留已有键的写法（对应旧版不区分大小写的字典索引器）。
fn insert_dialog_size(sizes: &mut BTreeMap<String, WindowSize>, key: &str, size: WindowSize) {
    if let Some(existing_key) = sizes
        .keys()
        .find(|existing| equals_ignore_case(existing, key))
        .cloned()
    {
        sizes.insert(existing_key, size);
    } else {
        sizes.insert(key.to_string(), size);
    }
}

fn is_usable_size(value: f64) -> bool {
    value.is_finite() && value > 0.0 && value <= MAX_STORED_WINDOW_SIZE
}

fn sanitize_range(value: f64, minimum: f64, maximum: f64, default_value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(minimum, maximum)
    } else {
        default_value
    }
}

fn sanitize_size(value: f64, default_value: f64, minimum: f64) -> f64 {
    if value.is_finite() {
        value.max(minimum)
    } else {
        default_value
    }
}

fn sanitize_ratio(value: f64) -> f64 {
    sanitize_range(value, MIN_TOP_RATIO, MAX_TOP_RATIO, DEFAULT_TOP_RATIO)
}

fn sanitize_coordinate(value: Option<f64>) -> Option<f64> {
    value.filter(|coordinate| coordinate.is_finite())
}

/// 把资源库移到最近列表顶部并去重（按路径不区分大小写），最多保留 10 条。
///
/// `now` 为写入 `lastOpened` 的时间文本（旧版使用 `DateTimeOffset.UtcNow` 的 ISO 8601 表示）。
pub fn add_recent_library(settings: &mut AppSettings, library: &Library, now: impl Into<String>) {
    let root_path = library.root_path();
    settings
        .recent_libraries
        .retain(|entry| !equals_ignore_case(&entry.path, root_path));

    settings.recent_libraries.insert(
        0,
        RecentLibrary {
            path: root_path.to_string(),
            name: library.name().to_string(),
            last_opened: now.into(),
        },
    );

    if settings.recent_libraries.len() > MAX_RECENT_LIBRARIES {
        settings.recent_libraries.truncate(MAX_RECENT_LIBRARIES);
    }
}

/// 从最近列表移除指定根路径的资源库（按路径不区分大小写）。
///
/// 空或仅空白的路径不做任何修改（对应旧版 `string.IsNullOrWhiteSpace` 提前返回）。
pub fn remove_recent_library(settings: &mut AppSettings, root_path: &str) {
    if root_path.trim().is_empty() {
        return;
    }

    settings
        .recent_libraries
        .retain(|entry| !equals_ignore_case(&entry.path, root_path));
}

/// 近似旧版 `StringComparison.OrdinalIgnoreCase`：按 Unicode 大写映射比较。
/// 对常用路径（含 ASCII 与中文）与旧版一致，极端 Unicode 字符可能有细微差异。
fn equals_ignore_case(left: &str, right: &str) -> bool {
    left.to_lowercase() == right.to_lowercase()
}

fn is_blank_path(path: &Path) -> bool {
    path.as_os_str().is_empty() || path.to_str().is_some_and(|text| text.trim().is_empty())
}

/// 把路径解析为绝对路径并做词法规范化（不访问文件系统）。
fn make_absolute(path: &Path) -> Result<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };

    Ok(lexically_normalize(&absolute))
}

fn lexically_normalize(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();

    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            Component::Prefix(prefix) => normalized.push(prefix.as_os_str()),
            Component::RootDir => normalized.push(std::path::MAIN_SEPARATOR_STR),
            Component::Normal(part) => normalized.push(part),
        }
    }

    normalized
}

fn default_path_from_local_appdata(local_app_data: Option<OsString>) -> Option<PathBuf> {
    let base = local_app_data?;

    if base.is_empty() {
        return None;
    }

    Some(
        PathBuf::from(base)
            .join(SETTINGS_DIRECTORY_NAME)
            .join(SETTINGS_FILE_NAME),
    )
}

fn create_temp_file(directory: &Path, file_name: &OsStr) -> Result<(PathBuf, File)> {
    for _ in 0..16 {
        let token = temp_file_token();
        let mut temp_name = OsString::from(".");
        temp_name.push(file_name);
        temp_name.push(".");
        temp_name.push(token);
        temp_name.push(".tmp");
        let temp_path = directory.join(temp_name);

        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
        {
            Ok(file) => return Ok((temp_path, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(Error::Io(error)),
        }
    }

    Err(Error::Other("无法创建设置临时文件。".to_string()))
}

/// 原子替换目标文件。目标被短暂占用（杀毒软件、索引服务、另一个保存）时重试几次，
/// 而不是立刻让整次保存失败。
fn replace_with_retry(temp_path: &Path, target: &Path) -> std::io::Result<()> {
    const ATTEMPTS: usize = 3;
    const RETRY_DELAY: std::time::Duration = std::time::Duration::from_millis(50);

    let mut last_error = None;
    for attempt in 1..=ATTEMPTS {
        match std::fs::rename(temp_path, target) {
            Ok(()) => return Ok(()),
            Err(error) => {
                last_error = Some(error);
                if attempt < ATTEMPTS {
                    std::thread::sleep(RETRY_DELAY);
                }
            }
        }
    }

    Err(last_error.unwrap_or_else(|| std::io::Error::other("无法替换设置文件")))
}

fn temp_file_token() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0);
    let counter = TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    format!("{nanos:016x}{pid:08x}{counter:08x}")
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};

    use serde_json::{Value, json};
    use tempfile::{TempDir, tempdir};

    use super::*;
    use crate::models::{AppSettings, AppTheme, Library, RecentLibrary, WindowSize};

    const LEGACY_FIXTURE: &str = include_str!("../../../../tests/fixtures/legacy-settings.json");
    const NOW_ISO: &str = "2026-12-19T08:30:00+00:00";

    fn write_file(path: &Path, contents: &str) {
        std::fs::write(path, contents).unwrap();
    }

    fn service_at(path: &Path) -> AppSettingsService {
        AppSettingsService::new(path).unwrap()
    }

    fn library_in(workspace: &TempDir, folder: &str, name: &str) -> Library {
        Library::new(
            workspace.path().join(folder).to_string_lossy().into_owned(),
            name,
        )
    }

    fn bad_path_for(path: &Path) -> PathBuf {
        let mut bad_path = path.as_os_str().to_os_string();
        bad_path.push(".bad");
        PathBuf::from(bad_path)
    }

    /// 同目录下所有 `<文件名>.bad*` 备份（按名称排序）。
    fn bad_files_for(path: &Path) -> Vec<PathBuf> {
        let file_name = path.file_name().unwrap().to_string_lossy().into_owned();
        let prefix = format!("{file_name}.bad");
        let mut found: Vec<PathBuf> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .flatten()
            .map(|entry| entry.path())
            .filter(|candidate| {
                candidate
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with(&prefix))
            })
            .collect();
        found.sort();
        found
    }

    fn directory_entries(directory: &Path) -> Vec<OsString> {
        let mut names: Vec<OsString> = std::fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn missing_file_loads_defaults() {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("settings.json");
        let service = service_at(&path);

        let settings = service.load();

        assert_eq!(settings, AppSettings::default());
        assert_eq!(settings.window_width, 1320.0);
        assert_eq!(settings.window_height, 840.0);
        assert_eq!(settings.left_column_ratio, column_ratios::DEFAULT_LEFT);
        assert_eq!(settings.right_column_ratio, column_ratios::DEFAULT_RIGHT);
        assert_eq!(
            settings.duplicate_preview_ratio,
            AppSettings::DEFAULT_DUPLICATE_PREVIEW_RATIO
        );
        assert_eq!(
            settings.duplicate_tolerance_ms,
            duplicate_scan::default_tolerance().tolerance_ms
        );
        assert_eq!(
            settings.duplicate_picture_tolerance_percent,
            duplicate_scan::default_picture_tolerance().percent
        );
        assert_eq!(settings.items_per_row, browse_zoom::DEFAULT_ITEMS_PER_ROW);
        assert_eq!(settings.playback_rate, playback_rates::NORMAL);
        assert_eq!(
            settings.thumbnail_cache_limit_bytes,
            AppSettings::DEFAULT_THUMBNAIL_CACHE_LIMIT_BYTES
        );
        assert!(settings.recent_libraries.is_empty());
        assert!(!path.exists(), "加载缺失文件不应创建它");
    }

    #[test]
    fn defaults_match_rule_constants() {
        let defaults = AppSettings::default();

        assert_eq!(defaults.left_column_ratio, column_ratios::DEFAULT_LEFT);
        assert_eq!(defaults.right_column_ratio, column_ratios::DEFAULT_RIGHT);
        assert_eq!(defaults.items_per_row, browse_zoom::DEFAULT_ITEMS_PER_ROW);
        assert_eq!(defaults.playback_rate, playback_rates::NORMAL);
        assert_eq!(
            defaults.duplicate_tolerance_ms,
            duplicate_scan::default_tolerance().tolerance_ms
        );
        assert_eq!(
            defaults.duplicate_picture_tolerance_percent,
            duplicate_scan::default_picture_tolerance().percent
        );
        assert_eq!(
            defaults.duplicate_preview_ratio,
            AppSettings::DEFAULT_DUPLICATE_PREVIEW_RATIO
        );
        assert_eq!(
            defaults.thumbnail_cache_limit_bytes,
            AppSettings::DEFAULT_THUMBNAIL_CACHE_LIMIT_BYTES
        );
        assert_eq!(defaults.window_width, 1320.0);
        assert_eq!(defaults.window_height, 840.0);
        assert_eq!(defaults.left_top_ratio, 0.6);
        assert_eq!(defaults.right_top_ratio, 0.6);
        assert_eq!(defaults.rating_note, "");
    }

    #[test]
    fn save_then_load_round_trips_values() {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("config").join("settings.json");
        let first = service_at(&path);
        let mut settings = first.load();
        let library = library_in(&workspace, "库一", "库一");

        settings.window_width = 1500.0;
        settings.window_height = 900.0;
        settings.window_maximized = true;
        settings.left_column_ratio = 0.25;
        settings.right_column_ratio = 0.3;
        settings.duplicate_preview_ratio = 0.4;
        settings.duplicate_tolerance_ms = 500;
        settings.duplicate_picture_tolerance_percent = 95;
        settings.left_top_ratio = 0.7;
        settings.right_top_ratio = 0.4;
        settings.items_per_row = 8;
        settings.playback_rate = 1.5;
        settings.playback_volume = 65;
        settings.playback_muted = true;
        settings.thumbnail_cache_limit_bytes = 512 * 1024 * 1024;
        add_recent_library(&mut settings, &library, NOW_ISO);

        first.save(&settings).unwrap();

        let second = service_at(&path).load();

        assert_eq!(second.window_width, 1500.0);
        assert_eq!(second.window_height, 900.0);
        assert!(second.window_maximized);
        assert_eq!(second.left_column_ratio, 0.25);
        assert_eq!(second.right_column_ratio, 0.3);
        assert_eq!(second.duplicate_preview_ratio, 0.4);
        assert_eq!(second.duplicate_tolerance_ms, 500);
        assert_eq!(second.duplicate_picture_tolerance_percent, 95);
        assert_eq!(second.left_top_ratio, 0.7);
        assert_eq!(second.right_top_ratio, 0.4);
        assert_eq!(second.items_per_row, 8);
        assert_eq!(second.playback_rate, 1.5);
        assert_eq!(second.playback_volume, 65);
        assert!(second.playback_muted);
        assert_eq!(second.thumbnail_cache_limit_bytes, 512 * 1024 * 1024);

        assert_eq!(second.recent_libraries.len(), 1);
        let recent = &second.recent_libraries[0];
        assert_eq!(recent.name, "库一");
        assert_eq!(recent.path, library.root_path());
        assert_eq!(recent.last_opened, NOW_ISO);
    }

    #[test]
    fn rating_note_round_trips_and_is_trimmed() {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("settings.json");
        let service = service_at(&path);
        let mut settings = service.load();

        settings.rating_note = "  用来记录值得收藏的片子  ".to_string();
        service.save(&settings).unwrap();

        let loaded = service_at(&path).load();
        assert_eq!(loaded.rating_note, "用来记录值得收藏的片子");
    }

    #[test]
    fn overlong_rating_note_is_truncated_when_loaded() {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("settings.json");
        let note = "评".repeat(rating_note::MAX_LENGTH + 10);
        write_file(
            &path,
            &serde_json::to_string(&json!({ "ratingNote": note })).unwrap(),
        );

        let loaded = service_at(&path).load();

        assert_eq!(
            loaded.rating_note.encode_utf16().count(),
            rating_note::MAX_LENGTH
        );
        assert_eq!(loaded.rating_note.chars().count(), rating_note::MAX_LENGTH);
        assert_eq!(loaded.rating_note, "评".repeat(rating_note::MAX_LENGTH));
    }

    #[test]
    fn missing_rating_note_loads_as_empty() {
        let workspace = tempdir().unwrap();
        let service = service_at(&workspace.path().join("settings.json"));

        let loaded = service.load();

        assert_eq!(loaded.rating_note, "");
    }

    #[test]
    fn corrupt_file_is_moved_aside_and_defaults_are_used() {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("settings.json");
        write_file(&path, "{ definitely not json");

        let loaded = service_at(&path).load();

        assert_eq!(loaded.window_width, 1320.0);
        assert!(loaded.recent_libraries.is_empty());
        assert!(!path.exists());
        let backups = bad_files_for(&path);
        assert_eq!(backups.len(), 1, "{backups:?}");
        assert_eq!(
            std::fs::read_to_string(&backups[0]).unwrap(),
            "{ definitely not json"
        );
    }

    #[test]
    fn load_with_notice_reports_discarded_corrupt_settings() {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("settings.json");
        write_file(&path, "{ definitely not json");

        let (loaded, notice) = service_at(&path).load_with_notice();

        assert_eq!(loaded, AppSettings::default());
        let notice = notice.expect("应返回读取失败提示");
        assert!(notice.contains("使用新版默认设置"), "notice={notice}");
        assert!(!path.exists());
        assert_eq!(bad_files_for(&path).len(), 1);

        let clean_path = workspace.path().join("clean.json");
        let (_, notice) = service_at(&clean_path).load_with_notice();
        assert!(notice.is_none());
    }

    #[test]
    fn corrupt_file_rename_keeps_existing_bad_file() {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("settings.json");
        let bad_path = bad_path_for(&path);
        write_file(&bad_path, "older corrupted settings");
        write_file(&path, "{ still not json");

        let loaded = service_at(&path).load();

        assert_eq!(loaded, AppSettings::default());
        assert!(!path.exists());
        // 旧备份原样保留，新备份使用唯一名称。
        assert_eq!(
            std::fs::read_to_string(&bad_path).unwrap(),
            "older corrupted settings"
        );
        let backups = bad_files_for(&path);
        assert_eq!(backups.len(), 2, "{backups:?}");
        assert!(
            backups
                .iter()
                .any(|backup| std::fs::read_to_string(backup).unwrap() == "{ still not json")
        );
    }

    #[test]
    fn unreadable_file_is_not_renamed_and_is_reported_separately() {
        use std::os::windows::fs::OpenOptionsExt;

        let workspace = tempdir().unwrap();
        let path = workspace.path().join("settings.json");
        write_file(&path, r#"{ "windowWidth": 1500 }"#);

        // 独占打开模拟另一个进程占用文件（备份工具、杀软、同步盘）。
        let _lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&path)
            .unwrap();

        let load = service_at(&path).load_checked();

        assert!(
            matches!(load, SettingsLoad::Unreadable { .. }),
            "unexpected load result: {load:?}"
        );
        assert!(path.exists(), "暂时无法读取的文件必须保持原样");
        assert!(bad_files_for(&path).is_empty());
        drop(_lock);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            r#"{ "windowWidth": 1500 }"#
        );
    }

    #[test]
    fn load_checked_classifies_missing_and_corrupt_files() {
        let workspace = tempdir().unwrap();
        let missing = workspace.path().join("missing.json");
        assert_eq!(
            service_at(&missing).load_checked(),
            SettingsLoad::Loaded(AppSettings::default())
        );

        let corrupt = workspace.path().join("settings.json");
        write_file(&corrupt, "[]");
        assert!(matches!(
            service_at(&corrupt).load_checked(),
            SettingsLoad::Discarded { .. }
        ));
        assert_eq!(bad_files_for(&corrupt).len(), 1);
    }

    #[test]
    fn non_object_and_wrong_type_json_are_treated_as_corrupt() {
        let cases = [
            "null",
            "[]",
            r#"{ "itemsPerRow": null }"#,
            r#"{ "windowWidth": "wide" }"#,
            r#"{ "recentLibraries": "not an array" }"#,
            "",
        ];

        for contents in cases {
            let workspace = tempdir().unwrap();
            let path = workspace.path().join("settings.json");
            write_file(&path, contents);

            let loaded = service_at(&path).load();

            assert_eq!(loaded, AppSettings::default(), "{contents}");
            assert!(!path.exists(), "{contents}");
            assert_eq!(bad_files_for(&path).len(), 1, "{contents}");
        }
    }

    #[test]
    fn loaded_values_are_clamped_and_sanitized() {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("settings.json");
        write_file(
            &path,
            r#"{
              "windowWidth": 100,
              "windowHeight": 100,
              "windowLeft": 12.5,
              "windowTop": null,
              "windowMaximized": false,
              "leftColumnRatio": 0.001,
              "rightColumnRatio": 2,
              "leftTopRatio": 0.01,
              "rightTopRatio": 2,
              "itemsPerRow": 99,
              "playbackRate": 1.9,
              "playbackVolume": 150,
              "playbackMuted": true,
              "ffmpegPath": "",
              "thumbnailCacheLimitBytes": -5,
              "recentLibraries": [
                { "path": "C:\\Library", "name": "Library", "lastOpened": "2024-01-01T00:00:00+00:00" },
                { "path": "", "name": "ignored", "lastOpened": "2024-01-01T00:00:00+00:00" }
              ]
            }"#,
        );

        let loaded = service_at(&path).load();

        assert_eq!(loaded.window_width, 800.0);
        assert_eq!(loaded.window_height, 500.0);
        assert_eq!(loaded.window_left, Some(12.5));
        assert_eq!(loaded.window_top, None);
        assert_eq!(loaded.left_column_ratio, column_ratios::MIN_SIDE);
        assert_eq!(loaded.right_column_ratio, column_ratios::MAX_SIDE);
        assert_eq!(loaded.left_top_ratio, 0.15);
        assert_eq!(loaded.right_top_ratio, 0.85);
        assert_eq!(loaded.items_per_row, browse_zoom::MAX_ITEMS_PER_ROW);
        assert_eq!(loaded.playback_rate, 2.0);
        assert_eq!(loaded.playback_volume, 100);
        assert!(loaded.playback_muted);
        assert_eq!(
            loaded.thumbnail_cache_limit_bytes,
            AppSettings::DEFAULT_THUMBNAIL_CACHE_LIMIT_BYTES
        );

        assert_eq!(loaded.recent_libraries.len(), 1);
        assert_eq!(loaded.recent_libraries[0].path, r"C:\Library");
    }

    #[test]
    fn legacy_pixel_column_widths_are_migrated_to_shares() {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("settings.json");
        write_file(
            &path,
            r#"{
              "windowWidth": 1320,
              "windowHeight": 840,
              "leftColumnWidth": 300,
              "rightColumnWidth": 420
            }"#,
        );
        let service = service_at(&path);

        let settings = service.load();

        // 三列共同分配窗口宽度减去两个 5 px 分隔条后的空间。
        assert!((settings.left_column_ratio - 300.0 / 1310.0).abs() < 1e-9);
        assert!((settings.right_column_ratio - 420.0 / 1310.0).abs() < 1e-9);
        assert_eq!(settings.left_column_width, None);
        assert_eq!(settings.right_column_width, None);

        service.save(&settings).unwrap();

        let json = std::fs::read_to_string(&path).unwrap();
        assert!(!json.contains("leftColumnWidth"));
        assert!(!json.contains("rightColumnWidth"));
        assert!(json.contains("leftColumnRatio"));

        // 重新加载不应再发生变化。
        let reloaded = service.load();
        assert_eq!(reloaded, settings);
    }

    #[test]
    fn duplicate_preview_ratio_is_clamped() {
        for (stored, expected) in [("5", 0.75), ("-1", 0.15), ("0.4", 0.4)] {
            let workspace = tempdir().unwrap();
            let path = workspace.path().join("settings.json");
            write_file(
                &path,
                &format!(r#"{{ "duplicatePreviewRatio": {stored} }}"#),
            );

            let loaded = service_at(&path).load();

            assert!(
                (loaded.duplicate_preview_ratio - expected).abs() < 1e-6,
                "stored={stored}, actual={}",
                loaded.duplicate_preview_ratio
            );
        }
    }

    #[test]
    fn duplicate_tolerance_is_snapped_to_offered_options() {
        for (stored, expected) in [
            ("0", 0),
            ("50", 50),
            ("75", 50),
            ("100", 100),
            ("200", 200),
            ("300", 200),
            ("500", 500),
            ("2000", 1000),
            ("60000", 1000),
        ] {
            let workspace = tempdir().unwrap();
            let path = workspace.path().join("settings.json");
            write_file(&path, &format!(r#"{{ "duplicateToleranceMs": {stored} }}"#));

            let loaded = service_at(&path).load();

            assert_eq!(loaded.duplicate_tolerance_ms, expected, "stored={stored}");
        }
    }

    #[test]
    fn duplicate_picture_tolerance_is_snapped_to_offered_options() {
        for (stored, expected) in [
            ("90", 90),
            ("95", 95),
            ("100", 100),
            ("97", 95),
            ("93", 90),
            ("50", 90),
            ("0", 90),
            ("120", 100),
        ] {
            let workspace = tempdir().unwrap();
            let path = workspace.path().join("settings.json");
            write_file(
                &path,
                &format!(r#"{{ "duplicatePictureTolerancePercent": {stored} }}"#),
            );

            let loaded = service_at(&path).load();

            assert_eq!(
                loaded.duplicate_picture_tolerance_percent, expected,
                "stored={stored}"
            );
        }
    }

    #[test]
    fn columns_that_would_collapse_the_middle_are_scaled_down() {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("settings.json");
        write_file(
            &path,
            r#"{ "leftColumnRatio": 0.6, "rightColumnRatio": 0.6 }"#,
        );

        let loaded = service_at(&path).load();

        assert!(
            ((loaded.left_column_ratio + loaded.right_column_ratio)
                - (1.0 - column_ratios::MIN_MIDDLE))
                .abs()
                < 1e-6
        );
        assert!((loaded.left_column_ratio - loaded.right_column_ratio).abs() < 1e-6);
    }

    #[test]
    fn thumbnail_cache_limit_of_zero_is_kept_as_unlimited() {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("settings.json");
        write_file(&path, r#"{ "thumbnailCacheLimitBytes": 0 }"#);

        let loaded = service_at(&path).load();

        assert_eq!(loaded.thumbnail_cache_limit_bytes, 0);
    }

    #[test]
    fn dialog_sizes_round_trip() {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("settings.json");
        let first = service_at(&path);
        let mut settings = first.load();
        settings.set_dialog_size(
            AppSettings::DIALOG_SIZE_DUPLICATE_VIDEOS,
            WindowSize {
                width: 1440.0,
                height: 960.0,
            },
        );
        settings.set_dialog_size(
            AppSettings::DIALOG_SIZE_MOVE_TO,
            WindowSize {
                width: 520.0,
                height: 600.0,
            },
        );

        first.save(&settings).unwrap();

        let second = service_at(&path).load();

        assert_eq!(second.dialog_sizes.len(), 2);
        let duplicate = second.dialog_size("duplicateVideos").unwrap();
        assert_eq!(duplicate.width, 1440.0);
        assert_eq!(duplicate.height, 960.0);
        let move_to = second.dialog_size("moveTo").unwrap();
        assert_eq!(move_to.width, 520.0);
        assert_eq!(move_to.height, 600.0);
        assert!(second.dialog_sizes.contains_key("duplicateVideos"));
        assert!(second.dialog_sizes.contains_key("moveTo"));
    }

    #[test]
    fn unusable_dialog_sizes_are_dropped() {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("settings.json");
        write_file(
            &path,
            r#"{
              "dialogSizes": {
                "duplicateVideos": { "width": 1440, "height": 960 },
                "": { "width": 700, "height": 500 },
                "  ": { "width": 700, "height": 500 },
                "zeroWidth": { "width": 0, "height": 900 },
                "zeroHeight": { "width": 1360, "height": 0 },
                "negative": { "width": -1360, "height": 900 },
                "absurd": { "width": 1000000000, "height": 900 }
              }
            }"#,
        );

        let loaded = service_at(&path).load();

        assert_eq!(loaded.dialog_sizes.len(), 1);
        assert!(loaded.contains_dialog_size("duplicateVideos"));
        let size = loaded.dialog_size("duplicateVideos").unwrap();
        assert_eq!(size.width, 1440.0);
        assert_eq!(size.height, 960.0);
    }

    #[test]
    fn dialog_sizes_are_keyed_without_case() {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("settings.json");
        let first = service_at(&path);
        let mut settings = first.load();
        settings.set_dialog_size(
            "duplicateVideos",
            WindowSize {
                width: 1440.0,
                height: 960.0,
            },
        );
        first.save(&settings).unwrap();

        let second = service_at(&path).load();

        assert!(second.contains_dialog_size("duplicatevideos"));
        assert_eq!(second.dialog_size("DUPLICATEVIDEOS").unwrap().width, 1440.0);
        assert!(second.dialog_sizes.contains_key("duplicateVideos"));
    }

    #[test]
    fn dialog_size_sanitization_keeps_any_usable_key_and_trims_whitespace() {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("settings.json");
        write_file(
            &path,
            r#"{
              "dialogSizes": {
                "  futureDialog  ": { "width": 640, "height": 480 },
                "duplicateVideos": { "width": 1440, "height": 960 }
              }
            }"#,
        );

        let loaded = service_at(&path).load();

        assert_eq!(loaded.dialog_sizes.len(), 2);
        assert!(loaded.dialog_sizes.contains_key("futureDialog"));
        assert!(loaded.contains_dialog_size("duplicateVideos"));
    }

    #[test]
    fn recent_libraries_are_ordered_deduplicated_and_limited() {
        let workspace = tempdir().unwrap();
        let mut settings = service_at(&workspace.path().join("settings.json")).load();
        let mut libraries = Vec::new();

        for index in 1..=12 {
            let name = format!("库{index}");
            let library = library_in(&workspace, &name, &name);
            let now = format!("2026-12-19T08:30:{index:02}+00:00");
            add_recent_library(&mut settings, &library, now);
            libraries.push(library);
        }

        assert_eq!(settings.recent_libraries.len(), 10);
        assert_eq!(settings.recent_libraries[0].path, libraries[11].root_path());
        assert_eq!(settings.recent_libraries[9].path, libraries[2].root_path());

        add_recent_library(&mut settings, &libraries[4], "2026-12-19T09:00:00+00:00");

        assert_eq!(settings.recent_libraries.len(), 10);
        assert_eq!(settings.recent_libraries[0].path, libraries[4].root_path());
        assert_eq!(
            settings
                .recent_libraries
                .iter()
                .filter(|entry| equals_ignore_case(&entry.path, libraries[4].root_path()))
                .count(),
            1
        );

        remove_recent_library(&mut settings, &libraries[4].root_path().to_uppercase());

        assert!(
            !settings
                .recent_libraries
                .iter()
                .any(|entry| equals_ignore_case(&entry.path, libraries[4].root_path()))
        );
        assert_eq!(settings.recent_libraries.len(), 9);
    }

    #[test]
    fn recent_library_uses_library_root_path_and_preserves_other_settings() {
        let workspace = tempdir().unwrap();
        let mut settings = service_at(&workspace.path().join("settings.json")).load();
        settings.window_width = 1500.0;
        let library = library_in(&workspace, "库", "库");

        add_recent_library(&mut settings, &library, NOW_ISO);

        assert_eq!(settings.recent_libraries[0].path, library.root_path());
        assert_eq!(settings.recent_libraries[0].name, "库");
        assert_eq!(settings.recent_libraries[0].last_opened, NOW_ISO);
        assert_ne!(settings.recent_libraries[0].last_opened, String::new());
        assert_eq!(settings.window_width, 1500.0);
    }

    #[test]
    fn pure_recent_library_helpers_deduplicate_ignoring_case_and_ignore_blank_roots() {
        let root = r"C:\Media\Library";
        let mut settings = AppSettings::default();
        add_recent_library(
            &mut settings,
            &Library::new(root, "First"),
            "2026-12-19T08:00:00+00:00",
        );
        add_recent_library(
            &mut settings,
            &Library::new(r"D:\Media\Other", "Other"),
            "2026-12-19T08:01:00+00:00",
        );
        add_recent_library(
            &mut settings,
            &Library::new(r"c:\media\library", "Renamed"),
            "2026-12-19T08:02:00+00:00",
        );

        assert_eq!(settings.recent_libraries.len(), 2);
        assert_eq!(
            settings.recent_libraries[0].last_opened,
            "2026-12-19T08:02:00+00:00"
        );
        assert_eq!(settings.recent_libraries[0].name, "Renamed");

        let before = settings.clone();
        remove_recent_library(&mut settings, "");
        remove_recent_library(&mut settings, "   ");
        assert_eq!(settings, before);

        remove_recent_library(&mut settings, r"C:\MEDIA\LIBRARY");
        assert_eq!(settings.recent_libraries.len(), 1);
        assert_eq!(settings.recent_libraries[0].path, r"D:\Media\Other");
    }

    #[test]
    fn recent_libraries_skip_blank_paths_and_keep_first_ten_on_load() {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("settings.json");
        let mut parts = vec![
            r#"{ "path": "   ", "name": "blank", "lastOpened": "2024-01-01T00:00:00+00:00" }"#
                .to_string(),
        ];
        for index in 0..12 {
            parts.push(format!(
                r#"{{ "path": "C:\\Lib{index}", "name": "Lib{index}", "lastOpened": "2024-01-01T00:00:00+00:00" }}"#
            ));
        }
        let json = format!(r#"{{ "recentLibraries": [{}] }}"#, parts.join(","));
        write_file(&path, &json);

        let loaded = service_at(&path).load();

        assert_eq!(loaded.recent_libraries.len(), 10);
        assert_eq!(loaded.recent_libraries[0].path, r"C:\Lib0");
        assert_eq!(loaded.recent_libraries[9].path, r"C:\Lib9");
        assert!(
            loaded
                .recent_libraries
                .iter()
                .all(|entry| entry.name != "blank")
        );
    }

    #[test]
    fn null_reference_fields_follow_legacy_sanitization() {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("settings.json");
        write_file(
            &path,
            r#"{ "ratingNote": null, "recentLibraries": null, "dialogSizes": null }"#,
        );
        let service = service_at(&path);

        let loaded = service.load();
        assert_eq!(loaded, AppSettings::default());
        assert!(path.exists());
        assert!(!bad_path_for(&path).exists());

        write_file(
            &path,
            r#"{
              "recentLibraries": [
                null,
                { "path": null, "name": "ignored", "lastOpened": "2024-01-01T00:00:00+00:00" },
                { "path": "C:\\Library", "name": null, "lastOpened": "2024-01-01T00:00:00+00:00" }
              ],
              "dialogSizes": {
                "duplicateVideos": null,
                "moveTo": { "width": 520, "height": 600 }
              }
            }"#,
        );

        let loaded = service.load();
        assert!(path.exists());
        assert!(!bad_path_for(&path).exists());
        assert_eq!(loaded.recent_libraries.len(), 1);
        assert_eq!(loaded.recent_libraries[0].path, r"C:\Library");
        assert_eq!(loaded.recent_libraries[0].name, "");
        assert_eq!(loaded.dialog_sizes.len(), 1);
        assert_eq!(loaded.dialog_size("moveTo").unwrap().width, 520.0);
    }

    #[test]
    fn unknown_fields_are_ignored_and_missing_fields_use_defaults() {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("settings.json");
        write_file(
            &path,
            r#"{
              "unknownFutureField": { "nested": [1, 2, 3] },
              "duplicatePreviewRatio": 0.4
            }"#,
        );
        let service = service_at(&path);

        let loaded = service.load();

        assert_eq!(loaded.duplicate_preview_ratio, 0.4);
        assert_eq!(loaded.window_width, AppSettings::default().window_width);
        assert_eq!(loaded.items_per_row, AppSettings::default().items_per_row);
        assert_eq!(loaded.rating_note, "");

        service.save(&loaded).unwrap();
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let object = saved.as_object().unwrap();
        assert!(!object.contains_key("unknownFutureField"));
        assert_eq!(object.len(), 22);
        assert_eq!(saved["duplicatePreviewRatio"].as_f64(), Some(0.4));
        assert_eq!(saved["duplicatePictureTolerancePercent"], json!(90));
        assert_eq!(saved["autoCheckUpdate"], json!(true));
        assert_eq!(saved["theme"], json!("dark"));

        assert_eq!(service.load(), loaded);
    }

    #[test]
    fn theme_preference_round_trips_and_defaults_to_dark_for_legacy_files() {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("settings.json");
        let service = service_at(&path);

        // 旧版设置没有 theme 字段：读取后默认暗色主题。
        write_file(&path, r#"{ "windowWidth": 1320 }"#);
        let legacy = service.load();
        assert_eq!(legacy.theme, AppTheme::Dark);

        let mut settings = legacy;
        settings.theme = AppTheme::Light;
        service.save(&settings).unwrap();
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved["theme"], json!("light"));
        assert_eq!(service.load().theme, AppTheme::Light);

        settings.theme = AppTheme::Dark;
        service.save(&settings).unwrap();
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved["theme"], json!("dark"));
        assert_eq!(service.load().theme, AppTheme::Dark);
    }

    #[test]
    fn legacy_fixture_loads_and_saves_without_legacy_width_fields() {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("settings.json");
        write_file(&path, LEGACY_FIXTURE);
        let service = service_at(&path);

        let settings = service.load();

        assert_eq!(settings.window_width, 1320.0);
        assert_eq!(settings.window_height, 840.0);
        assert_eq!(settings.window_left, Some(120.0));
        assert_eq!(settings.window_top, Some(80.0));
        assert!(!settings.window_maximized);
        assert!((settings.left_column_ratio - 0.229_007_633_587_786_25).abs() < 1e-9);
        assert!((settings.left_column_ratio - 300.0 / 1310.0).abs() < 1e-9);
        assert!((settings.right_column_ratio - 0.320_610_687_022_900_74).abs() < 1e-9);
        assert!((settings.right_column_ratio - 420.0 / 1310.0).abs() < 1e-9);
        assert_eq!(settings.left_column_width, None);
        assert_eq!(settings.right_column_width, None);
        assert_eq!(settings.duplicate_preview_ratio, 0.4);
        assert_eq!(settings.duplicate_tolerance_ms, 500);
        assert_eq!(settings.duplicate_picture_tolerance_percent, 90);
        assert_eq!(settings.left_top_ratio, 0.6);
        assert_eq!(settings.right_top_ratio, 0.6);
        assert_eq!(settings.items_per_row, 6);
        assert_eq!(settings.playback_rate, 1.5);
        assert_eq!(settings.rating_note, "周末重看清单：优先保留导演剪辑版");
        assert_eq!(settings.thumbnail_cache_limit_bytes, 1_073_741_824);

        assert_eq!(settings.recent_libraries.len(), 2);
        assert_eq!(
            settings.recent_libraries[0],
            RecentLibrary {
                path: r"C:\FrameShelfFixtures\示例资源库".to_string(),
                name: "示例资源库".to_string(),
                last_opened: "2026-12-18T10:15:30+00:00".to_string(),
            }
        );
        assert_eq!(
            settings.recent_libraries[1],
            RecentLibrary {
                path: r"D:\Media\家庭影像库".to_string(),
                name: "家庭影像库".to_string(),
                last_opened: "2026-12-10T08:05:00+00:00".to_string(),
            }
        );

        assert_eq!(settings.dialog_sizes.len(), 4);
        for key in AppSettings::DIALOG_SIZE_KEYS {
            assert!(settings.dialog_sizes.contains_key(key));
        }
        assert_eq!(
            settings.dialog_size("duplicateVideos"),
            Some(&WindowSize {
                width: 1440.0,
                height: 960.0,
            })
        );
        assert_eq!(
            settings.dialog_size("importMedia"),
            Some(&WindowSize {
                width: 900.0,
                height: 640.0,
            })
        );
        assert_eq!(
            settings.dialog_size("moveTo"),
            Some(&WindowSize {
                width: 520.0,
                height: 600.0,
            })
        );
        assert_eq!(
            settings.dialog_size("tagPicker"),
            Some(&WindowSize {
                width: 560.0,
                height: 640.0,
            })
        );

        service.save(&settings).unwrap();

        let saved_text = std::fs::read_to_string(&path).unwrap();
        assert!(saved_text.starts_with("{\n  \"windowWidth\":"));
        assert!(!saved_text.contains("leftColumnWidth"));
        assert!(!saved_text.contains("rightColumnWidth"));

        let saved: Value = serde_json::from_str(&saved_text).unwrap();
        let object = saved.as_object().unwrap();
        assert_eq!(object.len(), 22);
        assert!(!object.contains_key("leftColumnWidth"));
        assert!(!object.contains_key("rightColumnWidth"));
        assert!(!object.contains_key("ffmpegPath"));
        assert_eq!(saved["windowWidth"].as_f64(), Some(1320.0));
        assert_eq!(saved["windowHeight"].as_f64(), Some(840.0));
        assert_eq!(saved["windowLeft"].as_f64(), Some(120.0));
        assert_eq!(saved["windowTop"].as_f64(), Some(80.0));
        assert_eq!(saved["windowMaximized"], json!(false));
        assert!((saved["leftColumnRatio"].as_f64().unwrap() - 300.0 / 1310.0).abs() < 1e-9);
        assert!((saved["rightColumnRatio"].as_f64().unwrap() - 420.0 / 1310.0).abs() < 1e-9);
        assert_eq!(saved["duplicatePreviewRatio"].as_f64(), Some(0.4));
        assert_eq!(saved["duplicateToleranceMs"].as_i64(), Some(500));
        assert_eq!(saved["duplicatePictureTolerancePercent"].as_i64(), Some(90));
        assert_eq!(saved["leftTopRatio"].as_f64(), Some(0.6));
        assert_eq!(saved["rightTopRatio"].as_f64(), Some(0.6));
        assert_eq!(saved["itemsPerRow"].as_i64(), Some(6));
        assert!(!object.contains_key("ffmpegPath"));
        assert_eq!(saved["playbackRate"].as_f64(), Some(1.5));
        assert_eq!(saved["playbackVolume"], json!(80));
        assert_eq!(saved["playbackMuted"], json!(false));
        assert_eq!(
            saved["ratingNote"],
            json!("周末重看清单：优先保留导演剪辑版")
        );
        assert_eq!(
            saved["thumbnailCacheLimitBytes"].as_i64(),
            Some(1_073_741_824)
        );
        assert_eq!(saved["theme"], json!("dark"));
        assert_eq!(saved["recentLibraries"].as_array().unwrap().len(), 2);
        assert_eq!(
            saved["recentLibraries"][0]["path"],
            json!(r"C:\FrameShelfFixtures\示例资源库")
        );
        assert_eq!(saved["recentLibraries"][0]["name"], json!("示例资源库"));
        assert_eq!(
            saved["recentLibraries"][0]["lastOpened"],
            json!("2026-12-18T10:15:30+00:00")
        );
        assert_eq!(
            saved["recentLibraries"][1]["path"],
            json!(r"D:\Media\家庭影像库")
        );
        assert_eq!(saved["recentLibraries"][1]["name"], json!("家庭影像库"));
        assert_eq!(
            saved["recentLibraries"][1]["lastOpened"],
            json!("2026-12-10T08:05:00+00:00")
        );
        assert_eq!(saved["dialogSizes"].as_object().unwrap().len(), 4);
        assert_eq!(
            saved["dialogSizes"]["duplicateVideos"],
            json!({ "width": 1440.0, "height": 960.0 })
        );
        assert_eq!(
            saved["dialogSizes"]["tagPicker"],
            json!({ "width": 560.0, "height": 640.0 })
        );

        let reloaded = service.load();
        assert_eq!(reloaded, settings);
    }

    #[test]
    fn legacy_widths_override_existing_ratios_and_use_sanitized_window_width() {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("settings.json");
        write_file(
            &path,
            r#"{
              "windowWidth": 100,
              "leftColumnWidth": 300,
              "leftColumnRatio": 0.5,
              "rightColumnRatio": 0.25
            }"#,
        );

        let loaded = service_at(&path).load();

        assert_eq!(loaded.window_width, 800.0);
        assert!((loaded.left_column_ratio - 300.0 / 790.0).abs() < 1e-9);
        assert_eq!(loaded.right_column_ratio, 0.25);
        assert_eq!(loaded.left_column_width, None);
        assert_eq!(loaded.right_column_width, None);
    }

    #[test]
    fn sanitize_handles_non_finite_and_extreme_values() {
        let mut settings = AppSettings {
            window_width: f64::NAN,
            window_height: f64::INFINITY,
            window_left: Some(f64::NAN),
            window_top: Some(f64::NEG_INFINITY),
            duplicate_preview_ratio: f64::NAN,
            duplicate_tolerance_ms: 250,
            duplicate_picture_tolerance_percent: 97,
            left_top_ratio: f64::INFINITY,
            right_top_ratio: f64::NAN,
            items_per_row: 1,
            playback_rate: 1.9,
            rating_note: "  备注  ".to_string(),
            thumbnail_cache_limit_bytes: -5,
            ..AppSettings::default()
        };

        sanitize(&mut settings);

        assert_eq!(settings.window_width, 1320.0);
        assert_eq!(settings.window_height, 840.0);
        assert_eq!(settings.window_left, None);
        assert_eq!(settings.window_top, None);
        assert_eq!(
            settings.duplicate_preview_ratio,
            AppSettings::DEFAULT_DUPLICATE_PREVIEW_RATIO
        );
        assert_eq!(settings.duplicate_tolerance_ms, 200);
        assert_eq!(settings.duplicate_picture_tolerance_percent, 95);
        assert_eq!(settings.left_top_ratio, 0.6);
        assert_eq!(settings.right_top_ratio, 0.6);
        assert_eq!(settings.items_per_row, 2);
        assert_eq!(settings.playback_rate, 2.0);
        assert_eq!(settings.rating_note, "备注");
        assert_eq!(
            settings.thumbnail_cache_limit_bytes,
            AppSettings::DEFAULT_THUMBNAIL_CACHE_LIMIT_BYTES
        );

        let mut settings = AppSettings {
            window_width: -10.0,
            window_height: 0.0,
            window_left: Some(-12.0),
            window_top: Some(0.0),
            duplicate_preview_ratio: 100.0,
            duplicate_tolerance_ms: -99,
            duplicate_picture_tolerance_percent: -5,
            left_top_ratio: -1.0,
            right_top_ratio: 9.0,
            items_per_row: 99,
            playback_rate: 0.0,
            thumbnail_cache_limit_bytes: 0,
            ..AppSettings::default()
        };

        sanitize(&mut settings);

        assert_eq!(settings.window_width, 800.0);
        assert_eq!(settings.window_height, 500.0);
        assert_eq!(settings.window_left, Some(-12.0));
        assert_eq!(settings.window_top, Some(0.0));
        assert_eq!(settings.duplicate_preview_ratio, 0.75);
        assert_eq!(settings.duplicate_tolerance_ms, 0);
        assert_eq!(settings.duplicate_picture_tolerance_percent, 90);
        assert_eq!(settings.left_top_ratio, 0.15);
        assert_eq!(settings.right_top_ratio, 0.85);
        assert_eq!(settings.items_per_row, 10);
        assert_eq!(settings.playback_rate, 1.0);
        assert_eq!(settings.thumbnail_cache_limit_bytes, 0);
    }

    #[test]
    fn atomic_save_leaves_no_temp_files_and_overwrites_existing_file() {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("config").join("settings.json");
        let service = service_at(&path);
        let mut settings = service.load();
        settings.window_width = 1500.0;

        service.save(&settings).unwrap();

        let directory = path.parent().unwrap();
        assert_eq!(
            directory_entries(directory),
            vec![OsString::from("settings.json")]
        );
        assert!(std::fs::read_dir(directory).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".tmp")
        }));

        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(saved["windowLeft"].is_null());
        assert!(saved["windowTop"].is_null());
        assert!(!saved.as_object().unwrap().contains_key("ffmpegPath"));
        assert!(!saved.as_object().unwrap().contains_key("leftColumnWidth"));
        assert!(!saved.as_object().unwrap().contains_key("rightColumnWidth"));

        settings.window_height = 950.0;
        service.save(&settings).unwrap();

        assert_eq!(
            directory_entries(directory),
            vec![OsString::from("settings.json")]
        );
        let reloaded = service.load();
        assert_eq!(reloaded.window_width, 1500.0);
        assert_eq!(reloaded.window_height, 950.0);
    }

    #[test]
    fn save_failure_returns_error_and_cleans_up_temp_files() {
        let workspace = tempdir().unwrap();
        let target_as_directory = workspace.path().join("settings.json");
        std::fs::create_dir(&target_as_directory).unwrap();
        let service = service_at(&target_as_directory);

        let result = service.save(&AppSettings::default());

        assert!(matches!(result, Err(Error::Io(_))));
        assert_eq!(
            directory_entries(workspace.path()),
            vec![OsString::from("settings.json")]
        );

        let blocker = workspace.path().join("blocker");
        write_file(&blocker, "not a directory");
        let blocked_service = service_at(&blocker.join("settings.json"));

        let blocked_result = blocked_service.save(&AppSettings::default());

        assert!(blocked_result.is_err());
        assert_eq!(
            directory_entries(workspace.path()),
            vec![OsString::from("blocker"), OsString::from("settings.json")]
        );
    }

    #[test]
    fn new_rejects_blank_paths_and_normalizes_relative_components() {
        assert!(matches!(
            AppSettingsService::new(""),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            AppSettingsService::new("   "),
            Err(Error::Invalid(_))
        ));

        let workspace = tempdir().unwrap();
        let unnormalized = workspace
            .path()
            .join("a")
            .join(".")
            .join("b")
            .join("..")
            .join("settings.json");
        let service = AppSettingsService::new(unnormalized).unwrap();

        assert_eq!(
            service.path(),
            workspace.path().join("a").join("settings.json")
        );
    }

    #[test]
    fn default_path_uses_local_appdata_environment_variable() {
        let base = OsString::from(r"C:\Users\example\AppData\Local");
        let expected = PathBuf::from(&base)
            .join("FrameShelf")
            .join("settings.json");

        assert_eq!(default_path_from_local_appdata(Some(base)), Some(expected));
        assert_eq!(default_path_from_local_appdata(None), None);
        assert_eq!(default_path_from_local_appdata(Some(OsString::new())), None);

        if let Some(actual_base) =
            std::env::var_os("LOCALAPPDATA").filter(|value| !value.is_empty())
        {
            assert_eq!(
                AppSettingsService::default_path(),
                Some(
                    PathBuf::from(actual_base)
                        .join("FrameShelf")
                        .join("settings.json")
                )
            );
        }
    }

    #[test]
    fn service_path_and_load_are_reusable() {
        let workspace = tempdir().unwrap();
        let path = workspace.path().join("settings.json");
        let service = service_at(&path);
        assert_eq!(service.path(), path);

        write_file(&path, r#"{ "itemsPerRow": 7 }"#);
        let first = service.load();
        let second = service.load();

        assert_eq!(first.items_per_row, 7);
        assert_eq!(first, second);
    }
}

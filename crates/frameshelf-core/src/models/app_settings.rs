//! 应用级偏好设置（对应旧版 `Models/AppSettings.cs`）。
//!
//! 字段覆盖 `settings.json` 的全部顶层字段，JSON 名称严格 camelCase
//! （旧版额外的 `ffmpegPath` 字段已废弃；`theme` 为 Rust 版新增的界面主题偏好，
//! 旧版设置缺少该字段时默认使用暗色主题）。
//! 旧版 `leftColumnWidth` / `rightColumnWidth` 标有
//! `[JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)]`，因此为 `None`
//! 时不序列化；其余可空字段（`windowLeft`、`windowTop`）保持写出 `null`。
//! 旧版 `ffmpegPath` 字段已废弃：读取时忽略，写出时不再包含。
//! 清洗边界、旧字段换算等属于设置服务（`AppSettingsService`）的职责，不在本模型内实现。

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// 时间戳字段（`RecentLibrary.last_opened`）为 RFC 3339 / ISO 8601 文本。
/// 旧版使用 `DateTimeOffset`；这里保留原始字符串，以便逐字节往返。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RecentLibrary {
    /// 资源库根目录绝对路径（`Library.RootPath`）。
    pub path: String,
    /// 资源库显示名称。
    pub name: String,
    /// 最近一次打开时间；旧版为 `DateTimeOffset`（默认 `default`），Rust 侧保存 RFC 3339 文本。
    pub last_opened: String,
}

/// 窗口的外部尺寸，单位为设备无关像素（DIP）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct WindowSize {
    /// 弹窗外部宽度（DIP）。
    pub width: f64,
    /// 弹窗外部高度（DIP）。
    pub height: f64,
}

/// 界面配色主题。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AppTheme {
    /// 亮色主题。
    Light,
    /// 暗色主题（旧版设置缺少 `theme` 时的默认值）。
    #[default]
    Dark,
}

impl AppTheme {
    /// 返回 JSON / 设置文件使用的规范文本：`light`、`dark`。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    /// 是否为暗色主题。
    pub const fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }

    /// 返回另一种主题（亮色 ↔ 暗色）。
    pub const fn toggled(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::Light,
        }
    }
}

/// 应用级偏好设置，存储在资源库之外（窗口、布局、最近打开的资源库、界面主题）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    /// 主窗口默认宽度（旧版属性初始化器字面量）。
    pub window_width: f64,
    /// 主窗口默认高度（旧版属性初始化器字面量）。
    pub window_height: f64,
    /// 主窗口左侧位置；`None` 时旧版仍会写出 `null`。
    pub window_left: Option<f64>,
    /// 主窗口顶部位置；`None` 时旧版仍会写出 `null`。
    pub window_top: Option<f64>,
    /// 上次关闭时是否最大化。
    pub window_maximized: bool,
    /// 主窗口左侧栏占用的窗口宽度比例。
    ///
    /// 默认值来源：旧版 `ColumnRatios.DefaultLeft = 260d / 1296d`。
    pub left_column_ratio: f64,
    /// 主窗口右侧栏占用的窗口宽度比例。
    ///
    /// 默认值来源：旧版 `ColumnRatios.DefaultRight = 380d / 1296d`。
    pub right_column_ratio: f64,
    /// 左侧栏的像素宽度，由以像素保存水平分割的旧版本写入。
    ///
    /// 加载设置时由设置服务换算为 [`Self::left_column_ratio`] 并清空，因此绝不会再写回。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left_column_width: Option<f64>,
    /// 右侧栏的像素宽度；参见 [`Self::left_column_width`]。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub right_column_width: Option<f64>,
    /// 预览占用的查重窗口宽度比例。
    pub duplicate_preview_ratio: f64,
    /// 查重窗口上次选择的时长容差（毫秒）。
    ///
    /// 默认值来源：旧版 `DuplicateScanOptions.DefaultToleranceMs = 1000`。
    pub duplicate_tolerance_ms: i64,
    /// 查重窗口上次选择的画面相似度容差（百分比：100 / 95 / 90）。
    pub duplicate_picture_tolerance_percent: i32,
    /// 文件夹树占用的左栏高度比例（0–1）。
    pub left_top_ratio: f64,
    /// 预览占用的右栏高度比例（0–1）。
    pub right_top_ratio: f64,
    /// 浏览区每行显示的条目数。
    ///
    /// 默认值来源：旧版 `BrowseZoom.DefaultItemsPerRow = 5`。
    pub items_per_row: i32,
    /// 视频预览的播放速度，以正常速度的倍数表示。
    ///
    /// 默认值来源：旧版 `PlaybackRates.Normal = 1.0`。
    pub playback_rate: f64,
    /// 视频预览的音量（0–100）。
    pub playback_volume: i32,
    /// 视频预览是否静音。
    pub playback_muted: bool,
    /// 应用内唯一的评分备注。
    pub rating_note: String,
    /// 单个资源库内缩略图缓存可占用的最大磁盘空间（字节）；`0` 表示不限制。
    pub thumbnail_cache_limit_bytes: i64,
    /// 最近打开的资源库列表。
    pub recent_libraries: Vec<RecentLibrary>,
    /// 可调整大小的弹窗尺寸，键为每个弹窗稳定的 id。
    ///
    /// 旧版是大小写不敏感的字典；Rust 侧使用 [`BTreeMap`]，请通过
    /// [`Self::dialog_size`]、[`Self::set_dialog_size`]、[`Self::remove_dialog_size`]、
    /// [`Self::contains_dialog_size`] 进行大小写不敏感的读写。
    pub dialog_sizes: BTreeMap<String, WindowSize>,
    /// 界面配色主题（`light` / `dark`）；旧版设置缺少该字段时默认为暗色。
    pub theme: AppTheme,
    /// 启动后是否在后台自动检查更新（旧版设置缺少该字段时默认开启）。
    pub auto_check_update: bool,
    /// 用户选择“跳过此版本”的三段式版本号（例如 `1.1.0`）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped_version: Option<String>,
}

impl AppSettings {
    /// 为单个资源库的缩略图预留的默认磁盘空间：1 GiB。
    pub const DEFAULT_THUMBNAIL_CACHE_LIMIT_BYTES: i64 = 1024 * 1024 * 1024;

    /// 查重窗口中预览默认占用的宽度比例。
    pub const DEFAULT_DUPLICATE_PREVIEW_RATIO: f64 = 0.3134;

    /// 查重窗口中预览可占用的最小比例。
    pub const MIN_DUPLICATE_PREVIEW_RATIO: f64 = 0.15;

    /// 查重窗口中预览可占用的最大比例。
    pub const MAX_DUPLICATE_PREVIEW_RATIO: f64 = 0.75;

    /// 弹窗尺寸键：查重结果窗口。
    pub const DIALOG_SIZE_DUPLICATE_VIDEOS: &'static str = "duplicateVideos";

    /// 弹窗尺寸键：导入媒体弹窗。
    pub const DIALOG_SIZE_IMPORT_MEDIA: &'static str = "importMedia";

    /// 弹窗尺寸键：移动到弹窗。
    pub const DIALOG_SIZE_MOVE_TO: &'static str = "moveTo";

    /// 弹窗尺寸键：添加标签选择弹窗。
    pub const DIALOG_SIZE_TAG_PICKER: &'static str = "tagPicker";

    /// 旧版 `settings.json` 中固定的弹窗尺寸键（写入文件的 id，不可重命名）。
    pub const DIALOG_SIZE_KEYS: [&'static str; 4] = [
        Self::DIALOG_SIZE_DUPLICATE_VIDEOS,
        Self::DIALOG_SIZE_IMPORT_MEDIA,
        Self::DIALOG_SIZE_MOVE_TO,
        Self::DIALOG_SIZE_TAG_PICKER,
    ];

    /// 以大小写不敏感方式读取弹窗尺寸。
    pub fn dialog_size(&self, key: &str) -> Option<&WindowSize> {
        self.dialog_sizes
            .iter()
            .find(|(existing, _)| existing.eq_ignore_ascii_case(key))
            .map(|(_, size)| size)
    }

    /// 以大小写不敏感方式判断是否存在某个弹窗尺寸条目。
    pub fn contains_dialog_size(&self, key: &str) -> bool {
        self.dialog_size(key).is_some()
    }

    /// 以大小写不敏感方式写入弹窗尺寸。
    ///
    /// 若已存在仅大小写不同的键，则更新该条目并保留原有键的写法（与旧版
    /// `Dictionary<string, WindowSize>(StringComparer.OrdinalIgnoreCase)` 的索引器赋值一致）。
    pub fn set_dialog_size(&mut self, key: &str, size: WindowSize) {
        if let Some(existing_key) = self
            .dialog_sizes
            .keys()
            .find(|existing| existing.eq_ignore_ascii_case(key))
            .cloned()
        {
            self.dialog_sizes.insert(existing_key, size);
        } else {
            self.dialog_sizes.insert(key.to_string(), size);
        }
    }

    /// 以大小写不敏感方式移除弹窗尺寸条目。
    pub fn remove_dialog_size(&mut self, key: &str) -> Option<WindowSize> {
        let existing_key = self
            .dialog_sizes
            .keys()
            .find(|existing| existing.eq_ignore_ascii_case(key))
            .cloned()?;
        self.dialog_sizes.remove(&existing_key)
    }
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            window_width: 1320.0,
            window_height: 840.0,
            window_left: None,
            window_top: None,
            window_maximized: false,
            // 旧版 ColumnRatios.DefaultLeft = 260d / 1296d
            left_column_ratio: 260.0 / 1296.0,
            // 旧版 ColumnRatios.DefaultRight = 380d / 1296d
            right_column_ratio: 380.0 / 1296.0,
            left_column_width: None,
            right_column_width: None,
            duplicate_preview_ratio: Self::DEFAULT_DUPLICATE_PREVIEW_RATIO,
            // 旧版 DuplicateScanOptions.DefaultToleranceMs = 1000
            duplicate_tolerance_ms: 1000,
            // 画面比对的默认相似度容差：90%
            duplicate_picture_tolerance_percent: 90,
            left_top_ratio: 0.6,
            right_top_ratio: 0.6,
            // 旧版 BrowseZoom.DefaultItemsPerRow = 5
            items_per_row: 5,
            // 旧版 PlaybackRates.Normal = 1.0
            playback_rate: 1.0,
            playback_volume: 80,
            playback_muted: false,
            rating_note: String::new(),
            thumbnail_cache_limit_bytes: Self::DEFAULT_THUMBNAIL_CACHE_LIMIT_BYTES,
            recent_libraries: Vec::new(),
            dialog_sizes: BTreeMap::new(),
            theme: AppTheme::Dark,
            auto_check_update: true,
            skipped_version: None,
        }
    }
}

impl fmt::Display for WindowSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}

impl FromStr for WindowSize {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (width, height) = s
            .split_once(['x', 'X'])
            .ok_or_else(|| format!("invalid WindowSize: {s}"))?;
        let width = width
            .trim()
            .parse::<f64>()
            .map_err(|_| format!("invalid WindowSize width: {s}"))?;
        let height = height
            .trim()
            .parse::<f64>()
            .map_err(|_| format!("invalid WindowSize height: {s}"))?;
        Ok(Self { width, height })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn default_matches_legacy_defaults() {
        let settings = AppSettings::default();

        assert_eq!(settings.window_width, 1320.0);
        assert_eq!(settings.window_height, 840.0);
        assert_eq!(settings.window_left, None);
        assert_eq!(settings.window_top, None);
        assert!(!settings.window_maximized);
        assert_eq!(settings.left_column_ratio, 260.0 / 1296.0);
        assert_eq!(settings.right_column_ratio, 380.0 / 1296.0);
        assert_eq!(settings.left_column_width, None);
        assert_eq!(settings.right_column_width, None);
        assert_eq!(settings.duplicate_preview_ratio, 0.3134);
        assert_eq!(
            settings.duplicate_preview_ratio,
            AppSettings::DEFAULT_DUPLICATE_PREVIEW_RATIO
        );
        assert_eq!(settings.duplicate_tolerance_ms, 1000);
        assert_eq!(settings.duplicate_picture_tolerance_percent, 90);
        assert_eq!(settings.left_top_ratio, 0.6);
        assert_eq!(settings.right_top_ratio, 0.6);
        assert_eq!(settings.items_per_row, 5);
        assert_eq!(settings.playback_rate, 1.0);
        assert_eq!(settings.playback_volume, 80);
        assert!(!settings.playback_muted);
        assert_eq!(settings.rating_note, "");
        assert_eq!(settings.thumbnail_cache_limit_bytes, 1024 * 1024 * 1024);
        assert_eq!(
            settings.thumbnail_cache_limit_bytes,
            AppSettings::DEFAULT_THUMBNAIL_CACHE_LIMIT_BYTES
        );
        assert!(settings.recent_libraries.is_empty());
        assert!(settings.dialog_sizes.is_empty());
        assert_eq!(settings.theme, AppTheme::Dark);
        assert!(settings.auto_check_update);
        assert_eq!(settings.skipped_version, None);
        assert_eq!(
            AppSettings::DEFAULT_THUMBNAIL_CACHE_LIMIT_BYTES,
            1_073_741_824
        );
        assert_eq!(AppSettings::MIN_DUPLICATE_PREVIEW_RATIO, 0.15);
        assert_eq!(AppSettings::MAX_DUPLICATE_PREVIEW_RATIO, 0.75);
    }

    #[test]
    fn serializes_camel_case_and_omits_legacy_optional_widths() {
        let settings = AppSettings::default();
        let value = serde_json::to_value(&settings).unwrap();

        let object = value.as_object().unwrap();
        // 25 个顶层字段中 leftColumnWidth / rightColumnWidth / skippedVersion 为 None，不写出。
        assert_eq!(object.len(), 22);
        assert_eq!(object["windowWidth"], json!(1320.0));
        assert_eq!(object["windowHeight"], json!(840.0));
        assert!(object.contains_key("windowLeft"));
        assert!(object["windowLeft"].is_null());
        assert!(object.contains_key("windowTop"));
        assert!(object["windowTop"].is_null());
        assert_eq!(object["windowMaximized"], json!(false));
        assert_eq!(object["leftColumnRatio"], json!(260.0 / 1296.0));
        assert_eq!(object["rightColumnRatio"], json!(380.0 / 1296.0));
        assert!(!object.contains_key("leftColumnWidth"));
        assert!(!object.contains_key("rightColumnWidth"));
        assert_eq!(object["duplicatePreviewRatio"], json!(0.3134));
        assert_eq!(object["duplicateToleranceMs"], json!(1000));
        assert_eq!(object["duplicatePictureTolerancePercent"], json!(90));
        assert_eq!(object["leftTopRatio"], json!(0.6));
        assert_eq!(object["rightTopRatio"], json!(0.6));
        assert_eq!(object["itemsPerRow"], json!(5));
        assert!(!object.contains_key("ffmpegPath"));
        assert_eq!(object["playbackRate"], json!(1.0));
        assert_eq!(object["playbackVolume"], json!(80));
        assert_eq!(object["playbackMuted"], json!(false));
        assert_eq!(object["ratingNote"], json!(""));
        assert_eq!(object["thumbnailCacheLimitBytes"], json!(1_073_741_824i64));
        assert_eq!(object["recentLibraries"], json!([]));
        assert_eq!(object["dialogSizes"], json!({}));
        assert_eq!(object["theme"], json!("dark"));
        assert_eq!(object["autoCheckUpdate"], json!(true));
        assert!(!object.contains_key("skippedVersion"));
    }

    #[test]
    fn theme_round_trips_as_lowercase_and_toggles() {
        assert_eq!(AppTheme::default(), AppTheme::Dark);
        assert_eq!(AppTheme::Light.as_str(), "light");
        assert_eq!(AppTheme::Dark.as_str(), "dark");
        assert_eq!(AppTheme::Light.toggled(), AppTheme::Dark);
        assert_eq!(AppTheme::Dark.toggled(), AppTheme::Light);
        assert!(!AppTheme::Light.is_dark());
        assert!(AppTheme::Dark.is_dark());

        let settings = AppSettings {
            theme: AppTheme::Light,
            ..Default::default()
        };
        let value = serde_json::to_value(&settings).unwrap();
        assert_eq!(value["theme"], json!("light"));
        assert_eq!(
            serde_json::from_value::<AppSettings>(value).unwrap(),
            settings
        );
    }

    #[test]
    fn legacy_pixel_widths_round_trip_when_present_and_are_omitted_when_none() {
        let mut settings = AppSettings {
            left_column_width: Some(300.0),
            right_column_width: Some(420.0),
            ..Default::default()
        };

        let value = serde_json::to_value(&settings).unwrap();
        assert_eq!(value["leftColumnWidth"], json!(300.0));
        assert_eq!(value["rightColumnWidth"], json!(420.0));

        let parsed: AppSettings = serde_json::from_value(value).unwrap();
        assert_eq!(parsed.left_column_width, Some(300.0));
        assert_eq!(parsed.right_column_width, Some(420.0));

        settings.left_column_width = None;
        let value = serde_json::to_value(&settings).unwrap();
        assert!(!value.as_object().unwrap().contains_key("leftColumnWidth"));
        assert_eq!(value["rightColumnWidth"], json!(420.0));
    }

    #[test]
    fn missing_fields_deserialize_with_defaults() {
        let parsed: AppSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(parsed, AppSettings::default());

        let partial: AppSettings =
            serde_json::from_str(r#"{ "duplicatePreviewRatio": 0.4 }"#).unwrap();
        assert_eq!(partial.duplicate_preview_ratio, 0.4);
        assert_eq!(partial.window_width, 1320.0);
        assert_eq!(partial.items_per_row, 5);
    }

    #[test]
    fn parses_legacy_settings_fixture() {
        let json = include_str!("../../../../tests/fixtures/legacy-settings.json");
        let settings: AppSettings = serde_json::from_str(json).unwrap();

        assert_eq!(settings.window_width, 1320.0);
        assert_eq!(settings.window_height, 840.0);
        assert_eq!(settings.window_left, Some(120.0));
        assert_eq!(settings.window_top, Some(80.0));
        assert!(!settings.window_maximized);
        assert_eq!(settings.left_column_ratio, 0.200_617_283_950_617_3);
        assert_eq!(settings.right_column_ratio, 0.2932098765432099);
        assert_eq!(settings.left_column_width, Some(300.0));
        assert_eq!(settings.right_column_width, Some(420.0));
        assert_eq!(settings.duplicate_preview_ratio, 0.4);
        assert_eq!(settings.duplicate_tolerance_ms, 500);
        assert_eq!(settings.duplicate_picture_tolerance_percent, 90);
        assert_eq!(settings.left_top_ratio, 0.6);
        assert_eq!(settings.right_top_ratio, 0.6);
        assert_eq!(settings.items_per_row, 6);
        assert_eq!(settings.playback_rate, 1.5);
        assert!(!settings.rating_note.is_empty());
        assert_eq!(settings.thumbnail_cache_limit_bytes, 1_073_741_824);
        assert_eq!(settings.recent_libraries.len(), 2);
        assert_eq!(
            settings.recent_libraries[0].last_opened,
            "2026-12-18T10:15:30+00:00"
        );
        assert_eq!(
            settings.recent_libraries[1].last_opened,
            "2026-12-10T08:05:00+00:00"
        );
        assert_eq!(settings.dialog_sizes.len(), 4);
        assert_eq!(settings.theme, AppTheme::Dark);
        assert_eq!(
            settings.dialog_size("duplicateVideos"),
            Some(&WindowSize {
                width: 1440.0,
                height: 960.0
            })
        );
        assert_eq!(
            settings.dialog_size("tagPicker"),
            Some(&WindowSize {
                width: 560.0,
                height: 640.0
            })
        );

        // 读取夹具后再序列化：旧像素字段不再写回，其余字段仍为 camelCase。
        let mut settings = settings;
        settings.left_column_width = None;
        settings.right_column_width = None;
        let value: Value = serde_json::to_value(&settings).unwrap();
        assert!(!value.as_object().unwrap().contains_key("leftColumnWidth"));
        assert!(!value.as_object().unwrap().contains_key("rightColumnWidth"));
        assert_eq!(value["leftColumnRatio"], json!(0.200_617_283_950_617_3));
        assert_eq!(
            value["recentLibraries"][0]["lastOpened"],
            json!("2026-12-18T10:15:30+00:00")
        );
        assert_eq!(value["dialogSizes"]["moveTo"]["width"], json!(520.0));
        assert_eq!(value["theme"], json!("dark"));
    }

    #[test]
    fn recent_library_and_window_size_round_trip_camel_case() {
        let recent = RecentLibrary {
            path: r"D:\Media\示例".to_string(),
            name: "示例".to_string(),
            last_opened: "2026-12-19T08:30:00+00:00".to_string(),
        };
        let value = serde_json::to_value(&recent).unwrap();
        assert_eq!(
            value,
            json!({
                "path": r"D:\Media\示例",
                "name": "示例",
                "lastOpened": "2026-12-19T08:30:00+00:00"
            })
        );
        let back: RecentLibrary = serde_json::from_value(value).unwrap();
        assert_eq!(back, recent);

        let size = WindowSize {
            width: 1440.0,
            height: 960.0,
        };
        let value = serde_json::to_value(&size).unwrap();
        assert_eq!(value, json!({ "width": 1440.0, "height": 960.0 }));
        let back: WindowSize = serde_json::from_value(value).unwrap();
        assert_eq!(back, size);
    }

    #[test]
    fn dialog_sizes_are_case_insensitive() {
        let mut settings = AppSettings::default();
        settings.set_dialog_size(
            AppSettings::DIALOG_SIZE_DUPLICATE_VIDEOS,
            WindowSize {
                width: 1440.0,
                height: 960.0,
            },
        );

        assert!(settings.contains_dialog_size("duplicatevideos"));
        assert!(settings.contains_dialog_size("DUPLICATEVIDEOS"));
        assert_eq!(
            settings.dialog_size("DuPlIcAtEVIDEOS").unwrap().width,
            1440.0
        );

        // 以不同大小写写入同一逻辑键时更新值并保留已有键的写法。
        settings.set_dialog_size(
            "DuplicateVideos",
            WindowSize {
                width: 1600.0,
                height: 1000.0,
            },
        );
        assert_eq!(settings.dialog_sizes.len(), 1);
        assert_eq!(
            settings.dialog_sizes.get("duplicateVideos").unwrap().width,
            1600.0
        );
        assert_eq!(
            settings.dialog_size("duplicatevideos").unwrap().height,
            1000.0
        );

        let removed = settings.remove_dialog_size("DUPLICATEVIDEOS");
        assert_eq!(
            removed,
            Some(WindowSize {
                width: 1600.0,
                height: 1000.0
            })
        );
        assert!(settings.dialog_sizes.is_empty());
        assert_eq!(settings.remove_dialog_size("duplicateVideos"), None);
    }

    #[test]
    fn fixed_dialog_size_keys_match_legacy_ids() {
        assert_eq!(
            AppSettings::DIALOG_SIZE_KEYS,
            ["duplicateVideos", "importMedia", "moveTo", "tagPicker"]
        );
        let mut settings = AppSettings::default();
        for key in AppSettings::DIALOG_SIZE_KEYS {
            settings.set_dialog_size(
                key,
                WindowSize {
                    width: 500.0,
                    height: 400.0,
                },
            );
        }
        let value = serde_json::to_value(&settings).unwrap();
        let dialog_sizes = value["dialogSizes"].as_object().unwrap();
        assert_eq!(dialog_sizes.len(), 4);
        for key in AppSettings::DIALOG_SIZE_KEYS {
            assert_eq!(dialog_sizes[key]["width"], json!(500.0));
            assert_eq!(dialog_sizes[key]["height"], json!(400.0));
        }
    }

    #[test]
    fn window_size_display_and_from_str() {
        let size = WindowSize {
            width: 320.0,
            height: 240.0,
        };
        assert_eq!(size.to_string(), "320x240");
        assert_eq!("320x240".parse::<WindowSize>().unwrap(), size);
        assert_eq!("640X480".parse::<WindowSize>().unwrap().height, 480.0);
        assert!("not-a-size".parse::<WindowSize>().is_err());
    }
}

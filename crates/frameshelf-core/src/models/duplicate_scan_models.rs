//! 查重扫描模型（对应旧版 `Models/DuplicateScanModels.cs`）。

use std::str::FromStr;

use serde::{Deserialize, Serialize};

use super::media_record::MediaRecord;

/// 被扫描文件夹中的一个视频，连同存储在 `media_metadata` 中的时长。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoDurationEntry {
    /// 媒体记录。
    pub record: MediaRecord,
    /// 时长，单位为毫秒；文件没有已存时长时为 0。
    pub duration_ms: i64,
    /// 宽度（像素）。
    pub width: Option<i32>,
    /// 高度（像素）。
    pub height: Option<i32>,
    /// 缓存缩略图的指纹，由查重扫描填入。
    pub visual_hash: Option<u64>,
}

/// 查重扫描比较哪些内容，以及两个时长需要接近到什么程度。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DuplicateScanOptions {
    /// 同一分组中最短与最长视频之间允许的差值（毫秒）。
    pub tolerance_ms: i64,
    /// 画面比对时仍算作相似的最低相似度百分比。
    ///
    /// 可选值为 100（完全相同）、95、90；更低的值会被吸附到 90。
    pub picture_tolerance_percent: i32,
    /// 为 `true` 时，所选文件夹下各子文件夹中的视频也一并参与。
    pub include_subfolders: bool,
    /// 为 `true` 时，候选视频的缩略图也会参与比较；关闭后扫描只比较时长且不生成缩略图。
    pub compare_thumbnails: bool,
}

impl DuplicateScanOptions {
    /// 构建「疑似重复」分组时采用的默认最大差值（毫秒）。
    pub const DEFAULT_TOLERANCE_MS: i64 = 1000;

    /// 画面比对的默认相似度容差（百分比）。
    pub const DEFAULT_PICTURE_TOLERANCE_PERCENT: i32 =
        crate::rules::thumbnail_fingerprint::DEFAULT_SIMILARITY_THRESHOLD_PERCENT;
}

impl Default for DuplicateScanOptions {
    fn default() -> Self {
        Self {
            tolerance_ms: Self::DEFAULT_TOLERANCE_MS,
            picture_tolerance_percent: Self::DEFAULT_PICTURE_TOLERANCE_PERCENT,
            include_subfolders: false,
            compare_thumbnails: true,
        }
    }
}

/// 参与比较的一个视频，以及比较时所用的时长。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateCandidate {
    /// 媒体记录。
    pub record: MediaRecord,
    /// 比较时所用的时长（毫秒）。
    pub duration_ms: i64,
    /// 宽度（像素）。
    pub width: Option<i32>,
    /// 高度（像素）。
    pub height: Option<i32>,
    /// 缩略图的指纹；未参与比较时为 `None`（选项已关闭，或缩略图无法生成）。
    /// 两个指纹相同的候选视频显示的是同一画面。
    pub visual_hash: Option<u64>,
    /// 处理分组时规则建议保留的条目为 `true`；在构建分组时赋值。
    pub is_suggested_keep: bool,
}

/// 同一分组内各成员在画面上的关系。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum DuplicateGroupVisualKind {
    /// 未比较画面；该分组只按相近的时长聚合（默认，对应枚举值 0）。
    #[default]
    NotCompared,
    /// 所有成员显示同一画面，即同一段素材的副本。
    SamePicture,
    /// 画面与其时长分组中其他所有成员都不同的视频（或画面未知的视频）。
    SinglePicture,
    /// 用户手动合并的分组，通常是因为这些视频互为副本但封面不同。
    Manual,
}

impl DuplicateGroupVisualKind {
    /// 返回规范文本：`notCompared`、`samePicture`、`singlePicture`、`manual`。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotCompared => "notCompared",
            Self::SamePicture => "samePicture",
            Self::SinglePicture => "singlePicture",
            Self::Manual => "manual",
        }
    }
}

impl FromStr for DuplicateGroupVisualKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.eq_ignore_ascii_case("notCompared") {
            Ok(Self::NotCompared)
        } else if s.eq_ignore_ascii_case("samePicture") {
            Ok(Self::SamePicture)
        } else if s.eq_ignore_ascii_case("singlePicture") {
            Ok(Self::SinglePicture)
        } else if s.eq_ignore_ascii_case("manual") {
            Ok(Self::Manual)
        } else {
            Err(format!("invalid DuplicateGroupVisualKind: {s}"))
        }
    }
}

impl std::fmt::Display for DuplicateGroupVisualKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 时长足够接近、可视为彼此可能副本的视频。
///
/// `items` 按时长排序，因此 `anchor_ms` 是最短成员，分组围绕它构建：
/// 其余每个成员都在该基准的容差范围内，这也使得 `max_delta_ms` 不会大于容差。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct DuplicateGroup {
    /// 分组内的候选视频，按时长升序排列。
    pub items: Vec<DuplicateCandidate>,
    /// 各成员是否共用同一画面；在比较完缩略图后确定。
    pub visual_kind: DuplicateGroupVisualKind,
}

impl DuplicateGroup {
    /// 最短成员的时长（毫秒）；空分组为 0。
    pub fn anchor_ms(&self) -> i64 {
        self.items.first().map_or(0, |item| item.duration_ms)
    }

    /// 最长成员与最短成员的时长差（毫秒）；空分组为 0。
    pub fn max_delta_ms(&self) -> i64 {
        match (self.items.first(), self.items.last()) {
            (Some(first), Some(last)) if self.items.len() > 1 => {
                last.duration_ms - first.duration_ms
            }
            _ => 0,
        }
    }
}

/// 一次查重扫描的结果：找到的分组以及不得不跳过的内容。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct DuplicateScanResult {
    /// 找到的疑似重复分组。
    pub groups: Vec<DuplicateGroup>,
    /// 参与比较的视频，以及比较时所用的时长。
    /// 保留这些数据，使弹窗在容差变化时可以重新分组，而无需再次读取资源库。
    pub candidates: Vec<DuplicateCandidate>,
    /// 扫描范围内的视频总数，无论其时长如何。
    pub video_count: i32,
    /// 时长可用、因而可以参与比较的视频数。
    pub compared_count: i32,
    /// 时长无法读取的视频数（MediaInfo 没有返回可用结果）。
    pub unreadable_count: i32,
    /// 文件已不存在、因而无可比较内容的视频数。
    pub missing_count: i32,
    /// 已计算缩略图指纹、因而画面可参与比较的候选视频数。
    pub fingerprinted_count: i32,
    /// 没有可用缩略图的候选视频数；它们的画面保持未知。
    pub fingerprint_missing_count: i32,
    /// 是否比较过缩略图；该选项被关闭时为 `false`。
    pub compared_thumbnails: bool,
    /// 本次扫描采用的时长容差（毫秒）。
    pub tolerance_ms: i64,
    /// 本次扫描采用的画面相似度容差（百分比）。
    pub picture_tolerance_percent: i32,
    /// 本次扫描是否包含子文件夹。
    pub include_subfolders: bool,
}

/// 扫描当前进行到哪个阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum DuplicateScanStage {
    /// 正在逐个读取从未分析过的视频时长（默认，对应枚举值 0）。
    #[default]
    MeasuringDurations,
    /// 正在计算候选视频缩略图的指纹，以便比较画面。
    ComparingThumbnails,
    /// 时长已全部获取，正在构建分组。
    Grouping,
}

impl DuplicateScanStage {
    /// 返回规范文本：`measuringDurations`、`comparingThumbnails`、`grouping`。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MeasuringDurations => "measuringDurations",
            Self::ComparingThumbnails => "comparingThumbnails",
            Self::Grouping => "grouping",
        }
    }
}

impl FromStr for DuplicateScanStage {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.eq_ignore_ascii_case("measuringDurations") {
            Ok(Self::MeasuringDurations)
        } else if s.eq_ignore_ascii_case("comparingThumbnails") {
            Ok(Self::ComparingThumbnails)
        } else if s.eq_ignore_ascii_case("grouping") {
            Ok(Self::Grouping)
        } else {
            Err(format!("invalid DuplicateScanStage: {s}"))
        }
    }
}

impl std::fmt::Display for DuplicateScanStage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 查重扫描的进度。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateScanProgress {
    /// 这些数字所属的扫描阶段。
    pub stage: DuplicateScanStage,
    /// 已测量的视频数（包括没有得出任何结果的视频）。
    pub completed: i32,
    /// 测量开始时需要测量的视频总数。
    pub total: i32,
}

impl DuplicateScanProgress {
    /// 创建查重扫描进度快照。
    pub const fn new(stage: DuplicateScanStage, completed: i32, total: i32) -> Self {
        Self {
            stage,
            completed,
            total,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{MediaKind, MediaLocationKind};
    use serde_json::json;

    fn sample_record(id: i64, file_name: &str) -> MediaRecord {
        MediaRecord {
            id,
            location_kind: MediaLocationKind::Library,
            stored_path: format!("视频\\{file_name}"),
            folder: "视频".to_string(),
            file_name: file_name.to_string(),
            kind: MediaKind::Video,
            size_bytes: 1000,
            last_write_time: "2026-12-19T08:30:00+00:00".to_string(),
            imported_at: "2026-12-19T08:31:00+00:00".to_string(),
            rating: 0,
        }
    }

    fn candidate(id: i64, duration_ms: i64) -> DuplicateCandidate {
        DuplicateCandidate {
            record: sample_record(id, &format!("clip{id}.mp4")),
            duration_ms,
            width: Some(1280),
            height: Some(720),
            visual_hash: None,
            is_suggested_keep: false,
        }
    }

    #[test]
    fn options_defaults_match_legacy() {
        let options = DuplicateScanOptions::default();
        assert_eq!(options.tolerance_ms, 1000);
        assert_eq!(
            options.tolerance_ms,
            DuplicateScanOptions::DEFAULT_TOLERANCE_MS
        );
        assert_eq!(options.picture_tolerance_percent, 90);
        assert_eq!(
            options.picture_tolerance_percent,
            DuplicateScanOptions::DEFAULT_PICTURE_TOLERANCE_PERCENT
        );
        assert!(!options.include_subfolders);
        assert!(options.compare_thumbnails);

        let partial: DuplicateScanOptions = serde_json::from_str("{}").unwrap();
        assert_eq!(partial, options);
    }

    #[test]
    fn options_serialize_camel_case() {
        let options = DuplicateScanOptions {
            tolerance_ms: 500,
            picture_tolerance_percent: 95,
            include_subfolders: true,
            compare_thumbnails: false,
        };
        let value = serde_json::to_value(&options).unwrap();
        assert_eq!(
            value,
            json!({
                "toleranceMs": 500,
                "pictureTolerancePercent": 95,
                "includeSubfolders": true,
                "compareThumbnails": false
            })
        );
        let back: DuplicateScanOptions = serde_json::from_value(value).unwrap();
        assert_eq!(back, options);
    }

    #[test]
    fn visual_kind_and_stage_text_round_trip() {
        for (kind, text) in [
            (DuplicateGroupVisualKind::NotCompared, "notCompared"),
            (DuplicateGroupVisualKind::SamePicture, "samePicture"),
            (DuplicateGroupVisualKind::SinglePicture, "singlePicture"),
            (DuplicateGroupVisualKind::Manual, "manual"),
        ] {
            assert_eq!(kind.as_str(), text);
            assert_eq!(text.parse::<DuplicateGroupVisualKind>().unwrap(), kind);
            assert_eq!(kind.to_string(), text);
        }
        assert!("other".parse::<DuplicateGroupVisualKind>().is_err());

        for (stage, text) in [
            (DuplicateScanStage::MeasuringDurations, "measuringDurations"),
            (
                DuplicateScanStage::ComparingThumbnails,
                "comparingThumbnails",
            ),
            (DuplicateScanStage::Grouping, "grouping"),
        ] {
            assert_eq!(stage.as_str(), text);
            assert_eq!(text.parse::<DuplicateScanStage>().unwrap(), stage);
            assert_eq!(stage.to_string(), text);
        }
        assert!("done".parse::<DuplicateScanStage>().is_err());
    }

    #[test]
    fn group_anchor_and_delta_derive_from_sorted_items() {
        let empty = DuplicateGroup::default();
        assert_eq!(empty.anchor_ms(), 0);
        assert_eq!(empty.max_delta_ms(), 0);

        let single = DuplicateGroup {
            items: vec![candidate(1, 5000)],
            visual_kind: DuplicateGroupVisualKind::SinglePicture,
        };
        assert_eq!(single.anchor_ms(), 5000);
        assert_eq!(single.max_delta_ms(), 0);

        let group = DuplicateGroup {
            items: vec![candidate(1, 5000), candidate(2, 5300), candidate(3, 6000)],
            visual_kind: DuplicateGroupVisualKind::SamePicture,
        };
        assert_eq!(group.anchor_ms(), 5000);
        assert_eq!(group.max_delta_ms(), 1000);
    }

    #[test]
    fn serde_round_trips_candidates_entries_groups_and_results() {
        let entry = VideoDurationEntry {
            record: sample_record(1, "clip1.mp4"),
            duration_ms: 2000,
            width: Some(1920),
            height: None,
            visual_hash: Some(0xDEAD_BEEF_u64),
        };
        let value = serde_json::to_value(&entry).unwrap();
        assert_eq!(
            value,
            json!({
                "record": {
                    "id": 1,
                    "locationKind": "library",
                    "storedPath": "视频\\clip1.mp4",
                    "folder": "视频",
                    "fileName": "clip1.mp4",
                    "kind": "video",
                    "sizeBytes": 1000,
                    "lastWriteTime": "2026-12-19T08:30:00+00:00",
                    "importedAt": "2026-12-19T08:31:00+00:00",
                    "rating": 0
                },
                "durationMs": 2000,
                "width": 1920,
                "height": null,
                "visualHash": 3735928559_u64
            })
        );
        let back: VideoDurationEntry = serde_json::from_value(value).unwrap();
        assert_eq!(back, entry);

        let mut candidate = candidate(2, 2500);
        candidate.is_suggested_keep = true;
        candidate.visual_hash = Some(42);
        let value = serde_json::to_value(&candidate).unwrap();
        assert_eq!(value["isSuggestedKeep"], json!(true));
        assert_eq!(value["visualHash"], json!(42));
        let back: DuplicateCandidate = serde_json::from_value(value).unwrap();
        assert_eq!(back, candidate);

        let group = DuplicateGroup {
            items: vec![candidate.clone()],
            visual_kind: DuplicateGroupVisualKind::SamePicture,
        };
        let value = serde_json::to_value(&group).unwrap();
        assert_eq!(value["visualKind"], json!("samePicture"));
        assert!(!value.as_object().unwrap().contains_key("anchorMs"));
        assert!(!value.as_object().unwrap().contains_key("maxDeltaMs"));
        let back: DuplicateGroup = serde_json::from_value(value).unwrap();
        assert_eq!(back, group);

        let result = DuplicateScanResult {
            groups: vec![group],
            candidates: vec![candidate],
            video_count: 4,
            compared_count: 3,
            unreadable_count: 1,
            missing_count: 0,
            fingerprinted_count: 2,
            fingerprint_missing_count: 1,
            compared_thumbnails: true,
            tolerance_ms: 1000,
            picture_tolerance_percent: 90,
            include_subfolders: true,
        };
        let value = serde_json::to_value(&result).unwrap();
        assert_eq!(value["videoCount"], json!(4));
        assert_eq!(value["unreadableCount"], json!(1));
        assert_eq!(value["fingerprintMissingCount"], json!(1));
        assert_eq!(value["comparedThumbnails"], json!(true));
        assert_eq!(value["toleranceMs"], json!(1000));
        assert_eq!(value["pictureTolerancePercent"], json!(90));
        assert_eq!(value["includeSubfolders"], json!(true));
        let back: DuplicateScanResult = serde_json::from_value(value).unwrap();
        assert_eq!(back, result);

        assert_eq!(
            DuplicateScanResult::default(),
            DuplicateScanResult {
                groups: vec![],
                candidates: vec![],
                video_count: 0,
                compared_count: 0,
                unreadable_count: 0,
                missing_count: 0,
                fingerprinted_count: 0,
                fingerprint_missing_count: 0,
                compared_thumbnails: false,
                tolerance_ms: 0,
                picture_tolerance_percent: 0,
                include_subfolders: false,
            }
        );
    }

    #[test]
    fn scan_progress_defaults_and_serde() {
        let progress = DuplicateScanProgress::new(DuplicateScanStage::ComparingThumbnails, 2, 5);
        assert_eq!(progress.stage, DuplicateScanStage::ComparingThumbnails);
        let value = serde_json::to_value(&progress).unwrap();
        assert_eq!(
            value,
            json!({
                "stage": "comparingThumbnails",
                "completed": 2,
                "total": 5
            })
        );
        let back: DuplicateScanProgress = serde_json::from_value(value).unwrap();
        assert_eq!(back, progress);

        let default = DuplicateScanProgress::default();
        assert_eq!(default.stage, DuplicateScanStage::MeasuringDurations);
        assert_eq!(default.completed, 0);
        assert_eq!(default.total, 0);
    }
}

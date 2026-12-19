//! 导入媒体的请求与结果（对应旧版 `Models/ImportModels.cs`）。

use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// 导入文件的处理方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ImportMode {
    /// 把文件复制到资源库文件夹中（默认，对应枚举值 0）。
    #[default]
    Copy,
    /// 保持文件在原位置，只记录它们的路径。
    Reference,
    /// 把文件移动到资源库文件夹中；原位置的文件会被移除。
    Move,
}

impl ImportMode {
    /// 返回规范文本：`copy`、`reference`、`move`。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::Reference => "reference",
            Self::Move => "move",
        }
    }
}

impl FromStr for ImportMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.eq_ignore_ascii_case("copy") {
            Ok(Self::Copy)
        } else if s.eq_ignore_ascii_case("reference") {
            Ok(Self::Reference)
        } else if s.eq_ignore_ascii_case("move") {
            Ok(Self::Move)
        } else {
            Err(format!("invalid ImportMode: {s}"))
        }
    }
}

impl std::fmt::Display for ImportMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 一次导入请求。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ImportRequest {
    /// 用户选中的文件和文件夹。
    pub source_paths: Vec<String>,
    /// 导入模式；默认 [`ImportMode::Copy`]。
    pub mode: ImportMode,
    /// 用于接收复制或移动文件的资源库相对文件夹；`None` 或空表示资源库根目录。
    /// 对 [`ImportMode::Reference`] 以及已在资源库内的源文件忽略此项。
    pub target_folder: Option<String>,
    /// 是否递归扫描文件夹；默认 `true`。
    pub recursive: bool,
}

impl Default for ImportRequest {
    fn default() -> Self {
        Self {
            source_paths: Vec::new(),
            mode: ImportMode::Copy,
            target_folder: None,
            recursive: true,
        }
    }
}

/// 导入进度。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ImportProgress {
    /// 已处理的文件数。
    pub processed_files: i32,
    /// 待处理的文件总数。
    pub total_files: i32,
    /// 已复制的字节数。
    pub copied_bytes: i64,
    /// 待复制的总字节数。
    pub total_bytes: i64,
    /// 当前正在处理的文件名；`None` 时仍会写出 `null`（旧版未标 WhenWritingNull）。
    pub current_file: Option<String>,
}

/// 一次导入的结果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ImportResult {
    /// 已登记到资源库中的文件数。
    pub imported_count: i32,
    /// 因已在资源库中或已存在完全相同的副本而跳过的文件数。
    pub skipped_count: i32,
    /// 导入失败的项数。
    pub failed_count: i32,
    /// 逐个文件的失败信息，以及关于保持原位的文件的说明。
    pub errors: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn import_mode_text_round_trips() {
        for mode in [ImportMode::Copy, ImportMode::Reference, ImportMode::Move] {
            assert_eq!(mode.as_str().parse::<ImportMode>().unwrap(), mode);
            assert_eq!(mode.to_string(), mode.as_str());
        }
        assert_eq!("COPY".parse::<ImportMode>().unwrap(), ImportMode::Copy);
        assert_eq!(
            "reference".parse::<ImportMode>().unwrap(),
            ImportMode::Reference
        );
        assert_eq!("move".parse::<ImportMode>().unwrap(), ImportMode::Move);
        assert!("link".parse::<ImportMode>().is_err());
        assert_eq!(ImportMode::default(), ImportMode::Copy);
    }

    #[test]
    fn import_request_defaults_and_serde() {
        let request = ImportRequest::default();
        assert!(request.source_paths.is_empty());
        assert_eq!(request.mode, ImportMode::Copy);
        assert_eq!(request.target_folder, None);
        assert!(request.recursive);

        let request = ImportRequest {
            source_paths: vec![r"D:\源\a.jpg".to_string()],
            mode: ImportMode::Move,
            target_folder: Some(r"旅行\2024".to_string()),
            recursive: false,
        };
        let value = serde_json::to_value(&request).unwrap();
        assert_eq!(
            value,
            json!({
                "sourcePaths": [r"D:\源\a.jpg"],
                "mode": "move",
                "targetFolder": r"旅行\2024",
                "recursive": false
            })
        );
        let back: ImportRequest = serde_json::from_value(value).unwrap();
        assert_eq!(back, request);

        // 缺失字段：recursive 默认为 true，其它使用默认值。
        let partial: ImportRequest =
            serde_json::from_str(r#"{ "sourcePaths": ["a.jpg"] }"#).unwrap();
        assert!(partial.recursive);
        assert_eq!(partial.mode, ImportMode::Copy);
        assert_eq!(partial.target_folder, None);
    }

    #[test]
    fn progress_and_result_serialize_camel_case() {
        let progress = ImportProgress {
            processed_files: 2,
            total_files: 5,
            copied_bytes: 2048,
            total_bytes: 8192,
            current_file: None,
        };
        let value = serde_json::to_value(&progress).unwrap();
        assert_eq!(
            value,
            json!({
                "processedFiles": 2,
                "totalFiles": 5,
                "copiedBytes": 2048,
                "totalBytes": 8192,
                "currentFile": null
            })
        );
        let back: ImportProgress = serde_json::from_value(value).unwrap();
        assert_eq!(back, progress);

        let result = ImportResult {
            imported_count: 3,
            skipped_count: 1,
            failed_count: 1,
            errors: vec!["c.jpg：无法读取".to_string()],
        };
        let value = serde_json::to_value(&result).unwrap();
        assert_eq!(
            value,
            json!({
                "importedCount": 3,
                "skippedCount": 1,
                "failedCount": 1,
                "errors": ["c.jpg：无法读取"]
            })
        );
        let back: ImportResult = serde_json::from_value(value).unwrap();
        assert_eq!(back, result);
    }
}

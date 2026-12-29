use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::cancel::CancelToken;
use crate::error::Error;
use crate::models::{Library, MediaOperationProgress};
use crate::services::file_ops;

/// 报告批处理目前已经处理到媒体列表的多少。
pub(super) fn report_progress(
    progress: Option<&dyn Fn(MediaOperationProgress)>,
    total: usize,
    completed: usize,
) {
    if let Some(report) = progress {
        report(MediaOperationProgress::new(total as i32, completed as i32));
    }
}

/// 媒体记录被永久移出资源库时清理其缩略图与自定义封面；失败忽略（缩略图可重新生成）。
pub(super) fn delete_thumbnails(library: &Library, media_ids: &[i64]) {
    for id in media_ids {
        let thumbnail_path = library.thumbnail_directory().join(format!("{id}.jpg"));
        let _ = fs::remove_file(thumbnail_path);
        let cover_path = library.cover_directory().join(format!("{id}.jpg"));
        let _ = fs::remove_file(cover_path);
    }
}

pub(super) fn try_move_back(moved_path: &Path, original_path: &Path) -> bool {
    if !moved_path.is_file() {
        return false;
    }

    // 仅改变大小写的重命名仍会把原路径视为已存在，因为两个名称指向同一个文件；
    // 这种情况下允许移回原位。
    let same_file = eq_ignore_case(&path_text(moved_path), &path_text(original_path));

    if !same_file && original_path.exists() {
        return false;
    }

    // 文件会留在目标文件夹中；错误会报告给调用方。
    if same_file {
        fs::rename(moved_path, original_path).is_ok()
    } else {
        file_ops::move_file_no_replace(moved_path, original_path, &CancelToken::new()).is_ok()
    }
}

/// 把路径转为绝对路径并做词法规范化（折叠 `.` 与 `..`），不访问文件系统。
pub(super) fn normalize_path(path: &Path) -> PathBuf {
    let combined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        match std::env::current_dir() {
            Ok(current) => current.join(path),
            Err(_) => path.to_path_buf(),
        }
    };

    let mut normalized = PathBuf::new();

    for component in combined.components() {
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

pub(super) fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

pub(super) fn eq_ignore_case(left: &str, right: &str) -> bool {
    left.to_lowercase() == right.to_lowercase()
}

/// 取面向用户的错误文本：保留旧版 `exception.Message` 对应的中文或底层错误文本，
/// 不附加核心层错误枚举的英文前缀。
pub(super) fn error_text(error: &Error) -> String {
    match error {
        Error::Io(error) => error.to_string(),
        Error::Json(error) => error.to_string(),
        Error::Sqlite(error) => error.to_string(),
        Error::Invalid(message)
        | Error::NotFound(message)
        | Error::Corrupt(message)
        | Error::Unsupported(message)
        | Error::Other(message) => message.clone(),
        Error::Cancelled => "已取消。".to_string(),
    }
}

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use crate::error::Result;

/// 默认路径中的目录名。
const SETTINGS_DIRECTORY_NAME: &str = "FrameShelf";

/// 默认路径中的文件名。
const SETTINGS_FILE_NAME: &str = "settings.json";

pub(super) fn is_blank_path(path: &Path) -> bool {
    path.as_os_str().is_empty() || path.to_str().is_some_and(|text| text.trim().is_empty())
}

/// 把路径解析为绝对路径并做词法规范化（不访问文件系统）。
pub(super) fn make_absolute(path: &Path) -> Result<PathBuf> {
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

pub(super) fn default_path_from_local_appdata(local_app_data: Option<OsString>) -> Option<PathBuf> {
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

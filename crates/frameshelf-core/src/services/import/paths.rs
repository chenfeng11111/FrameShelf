use std::path::Path;

use crate::models::Library;

/// 判断路径的任意一段是否名为 `.frameshelf`（不区分大小写）。
pub(super) fn is_inside_data_directory(path: &str) -> bool {
    path.split(['\\', '/'])
        .filter(|segment| !segment.is_empty())
        .any(|segment| segment.eq_ignore_ascii_case(Library::DATA_DIRECTORY_NAME))
}

/// 生成用于不区分大小写比较的路径键。
pub(super) fn path_key(path: &str) -> String {
    path.to_lowercase()
}

/// 路径规范化（绝对路径并做词法规范化，与旧版 `Path.GetFullPath` 对齐）。
pub(super) fn normalize_full_path(path: &str) -> String {
    Library::new(path, String::new()).root_path().to_string()
}

/// 把相对路径拼到资源库根目录下，并规范化为完整路径。
pub(super) fn join_root(root_path: &str, relative_path: &str) -> String {
    let combined = Path::new(root_path).join(relative_path);
    normalize_full_path(&combined.to_string_lossy())
}

/// 取存储路径的目录部分；位于根目录（没有目录）时返回空字符串。
pub(super) fn folder_of(stored_path: &str) -> String {
    Path::new(stored_path)
        .parent()
        .map(|parent| parent.to_string_lossy().into_owned())
        .unwrap_or_default()
}

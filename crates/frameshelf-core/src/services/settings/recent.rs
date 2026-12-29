use crate::models::{AppSettings, Library, RecentLibrary};

/// 最近打开的资源库最多保留的条数。
pub const MAX_RECENT_LIBRARIES: usize = 10;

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
pub(super) fn equals_ignore_case(left: &str, right: &str) -> bool {
    left.to_lowercase() == right.to_lowercase()
}

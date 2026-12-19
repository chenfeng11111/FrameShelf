//! 文件夹树定位规则（对应旧版 `ViewModels/RevealRules.cs`）。
//!
//! 决定文件夹树的哪个节点展示某个媒体项，以及树能否选中该节点。
//! 库内文件记录的是相对于资源库根目录的文件夹，外部引用文件记录的是绝对路径。
//! 资源库根目录没有自己的节点：其中的媒体会连同所有其他文件夹一起在「全部媒体」中显示，
//! 因此直接存放在根目录下的文件无法在树中定位。

use crate::models::{MediaLocationKind, MediaRecord};

/// 展示 `record` 的树节点。类型为 `None` 表示选中「全部媒体」，
/// 对于直接存放在资源库根目录下的文件，答案同样是它。
///
/// 旧版在 `record` 为 `null` 时抛 `ArgumentNullException`；Rust 参数是引用，
/// 不存在空引用，因此不会出现该错误。
pub fn target(record: &MediaRecord) -> (Option<MediaLocationKind>, Option<&str>) {
    let kind = if record.location_kind == MediaLocationKind::Library && record.folder.is_empty() {
        None
    } else {
        Some(record.location_kind)
    };

    // 旧版仅在 kind 为 null 时把 folder 也置为 null；外部引用没有文件夹时
    // 仍是 (Referenced, "")，只是 CanReveal 为 false。
    let folder = kind.map(|_| record.folder.as_str());

    (kind, folder)
}

/// 当选中 `record` 所在的文件夹会改变树时为 `true`：位于根目录的库内文件没有
/// 自己的节点，没有文件夹的外部引用文件同样没有。
pub fn can_reveal(record: &MediaRecord) -> bool {
    target(record).1.is_some_and(|folder| !folder.is_empty())
}

/// 详情面板中显示的文件夹名称。
///
/// 库内根目录文件显示「资源库根目录」，没有文件夹的外部引用显示「—」。
pub fn folder_label(record: &MediaRecord) -> &str {
    if !record.folder.is_empty() {
        return record.folder.as_str();
    }

    if record.location_kind == MediaLocationKind::Library {
        "资源库根目录"
    } else {
        "—"
    }
}

#[cfg(test)]
mod tests {
    use super::{can_reveal, folder_label, target};
    use crate::models::{MediaKind, MediaLocationKind, MediaRecord};

    fn parent_folder(path: &str) -> String {
        match path.rsplit_once(['\\', '/']) {
            Some((parent, _)) => parent.to_owned(),
            None => String::new(),
        }
    }

    fn library(stored_path: &str, file_name: &str) -> MediaRecord {
        MediaRecord {
            id: 0,
            location_kind: MediaLocationKind::Library,
            stored_path: stored_path.to_owned(),
            folder: parent_folder(stored_path),
            file_name: file_name.to_owned(),
            kind: MediaKind::Image,
            size_bytes: 100,
            last_write_time: "2024-01-01T00:00:00.0000000+00:00".to_owned(),
            imported_at: "2024-01-01T00:00:00.0000000+00:00".to_owned(),
            rating: 0,
        }
    }

    fn referenced(full_path: &str) -> MediaRecord {
        let file_name = full_path
            .rsplit_once(['\\', '/'])
            .map_or(full_path, |(_, name)| name);
        MediaRecord {
            id: 0,
            location_kind: MediaLocationKind::Referenced,
            stored_path: full_path.to_owned(),
            folder: parent_folder(full_path),
            file_name: file_name.to_owned(),
            kind: MediaKind::Image,
            size_bytes: 100,
            last_write_time: "2024-01-01T00:00:00.0000000+00:00".to_owned(),
            imported_at: "2024-01-01T00:00:00.0000000+00:00".to_owned(),
            rating: 0,
        }
    }

    #[test]
    fn a_file_in_a_subfolder_is_located_in_that_folder() {
        let record = library(r"旅行\a.jpg", "a.jpg");

        let (kind, folder) = target(&record);

        assert_eq!(kind, Some(MediaLocationKind::Library));
        assert_eq!(folder, Some("旅行"));
        assert!(can_reveal(&record));
        assert_eq!(folder_label(&record), "旅行");
    }

    #[test]
    fn a_file_in_the_library_root_cannot_be_located() {
        // 「全部媒体」是显示资源库根部媒体的节点，并混有其他所有文件夹的内容，
        // 因此没有可以跳转的节点。
        let record = library("root.jpg", "root.jpg");

        let (kind, folder) = target(&record);

        assert_eq!(kind, None);
        assert_eq!(folder, None);
        assert!(!can_reveal(&record));
        assert_eq!(folder_label(&record), "资源库根目录");
    }

    #[test]
    fn a_referenced_file_is_located_in_its_absolute_folder() {
        let record = referenced(r"D:\照片\a.jpg");

        let (kind, folder) = target(&record);

        assert_eq!(kind, Some(MediaLocationKind::Referenced));
        assert_eq!(folder, Some(r"D:\照片"));
        assert!(can_reveal(&record));
        assert_eq!(folder_label(&record), r"D:\照片");
    }

    #[test]
    fn a_folder_is_named_by_its_relative_path_so_that_it_can_be_found_in_the_tree() {
        let record = library(r"旅行\2024\第一天\a.jpg", "a.jpg");

        assert_eq!(folder_label(&record), r"旅行\2024\第一天");
    }

    #[test]
    fn a_referenced_file_without_a_folder_cannot_be_located() {
        let mut record = referenced(r"a.jpg");
        record.folder = String::new();

        let (kind, folder) = target(&record);

        assert_eq!(kind, Some(MediaLocationKind::Referenced));
        assert_eq!(folder, Some(""));
        assert!(!can_reveal(&record));
        assert_eq!(folder_label(&record), "—");
    }

    #[test]
    fn parent_folder_handles_both_separators() {
        let record = library("旅行/2024/a.jpg", "a.jpg");

        assert_eq!(folder_label(&record), "旅行/2024");
        assert!(can_reveal(&record));
    }
}

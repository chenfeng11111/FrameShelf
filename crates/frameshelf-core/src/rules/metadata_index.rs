//! 后台时长提取的读取范围规则（对应旧版 `ViewModels/MetadataIndexRules.cs`）。
//!
//! 决定后台时长提取可以读取哪些视图中的视频文件。只有按时长排序时才需要时长，
//! 并且只有真实的文件夹才有视频可读：「全部媒体」和「外部引用」都是跨文件夹的汇总视图。

use crate::models::{MediaLocationKind, MediaSortField};

/// 返回需要测量视频时长的文件夹；当浏览区按其他字段排序，或所选节点没有自己的文件夹时，
/// 返回 `None`，表示不允许读取任何内容。
///
/// 旧版在参数为 `null` 时返回 `null`；这里用 `None` 表示缺失的位置类型或文件夹。
/// 文件夹为空字符串时同样返回 `None`；空白字符串不是空字符串，与旧版
/// `string.IsNullOrEmpty` 一致，会被当作真实文件夹返回。
pub fn resolve_scope(
    sort_field: MediaSortField,
    location_kind: Option<MediaLocationKind>,
    folder: Option<&str>,
) -> Option<(MediaLocationKind, &str)> {
    if sort_field != MediaSortField::Duration {
        return None;
    }

    let kind = location_kind?;
    let folder = folder?;

    if folder.is_empty() {
        return None;
    }

    Some((kind, folder))
}

#[cfg(test)]
mod tests {
    use super::resolve_scope;
    use crate::models::{MediaLocationKind, MediaSortField};

    #[test]
    fn duration_sort_reads_the_selected_folder() {
        let scope = resolve_scope(
            MediaSortField::Duration,
            Some(MediaLocationKind::Library),
            Some(r"2024\trip"),
        );

        assert_eq!(scope, Some((MediaLocationKind::Library, r"2024\trip")));
    }

    #[test]
    fn duration_sort_reads_referenced_folders() {
        let scope = resolve_scope(
            MediaSortField::Duration,
            Some(MediaLocationKind::Referenced),
            Some(r"D:\media"),
        );

        assert_eq!(scope, Some((MediaLocationKind::Referenced, r"D:\media")));
    }

    #[test]
    fn other_sorts_read_nothing() {
        let other_sorts = [
            MediaSortField::FileName,
            MediaSortField::Size,
            MediaSortField::LastWriteTime,
            MediaSortField::Rating,
            MediaSortField::ImportedAt,
            MediaSortField::Random,
        ];

        for sort_field in other_sorts {
            assert_eq!(
                resolve_scope(sort_field, Some(MediaLocationKind::Library), Some("clips")),
                None,
                "{sort_field:?}"
            );
        }
    }

    #[test]
    fn aggregate_nodes_read_nothing() {
        assert_eq!(resolve_scope(MediaSortField::Duration, None, None), None);
    }

    #[test]
    fn node_without_folder_reads_nothing() {
        assert_eq!(
            resolve_scope(
                MediaSortField::Duration,
                Some(MediaLocationKind::Referenced),
                None
            ),
            None
        );
    }

    #[test]
    fn empty_folder_reads_nothing() {
        assert_eq!(
            resolve_scope(
                MediaSortField::Duration,
                Some(MediaLocationKind::Library),
                Some("")
            ),
            None
        );
        assert_eq!(
            resolve_scope(
                MediaSortField::Duration,
                Some(MediaLocationKind::Referenced),
                Some("")
            ),
            None
        );
    }

    #[test]
    fn whitespace_folder_is_not_empty() {
        // 旧版使用 string.IsNullOrEmpty，只有 null 与 "" 被拒绝。
        assert_eq!(
            resolve_scope(
                MediaSortField::Duration,
                Some(MediaLocationKind::Library),
                Some("   ")
            ),
            Some((MediaLocationKind::Library, "   "))
        );
    }
}

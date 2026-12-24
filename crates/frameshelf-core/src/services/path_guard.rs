//! 资源库路径边界校验：词法包含性 + 解析目录联接/符号链接后的真实路径包含性。
//!
//! 模型层（[`Library`]）只做词法判断；任何会改动磁盘文件的操作（移动、重命名、删除、
//! 导入落盘）都必须经过这里，确保：
//!
//! - 数据库里畸形或被篡改的 `stored_path`（绝对路径、含 `..`、含 `.frameshelf` 段）
//!   不会让文件操作落到资源库之外；
//! - 资源库内指向外部的目录联接/符号链接不会被当成库内路径；
//! - `.frameshelf` 数据目录在任意层级都被排除。

use std::ffi::OsStr;
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::models::{Library, MediaLocationKind, MediaRecord};

/// 路径中是否有任意一段名为 `.frameshelf`（不区分大小写）。
pub fn has_data_directory_component(path: &Path) -> bool {
    path.components().any(|component| match component {
        Component::Normal(name) => name
            .to_string_lossy()
            .eq_ignore_ascii_case(Library::DATA_DIRECTORY_NAME),
        _ => false,
    })
}

/// 库内记录的存储路径是否安全：非空、相对路径、只含普通组件、不含 `.frameshelf` 段。
pub fn is_safe_stored_path(stored_path: &str) -> bool {
    if stored_path.trim().is_empty() {
        return false;
    }
    let path = Path::new(stored_path);
    if path.is_absolute() {
        return false;
    }

    let mut saw_component = false;
    for component in path.components() {
        match component {
            Component::Normal(name) => {
                if name
                    .to_string_lossy()
                    .eq_ignore_ascii_case(Library::DATA_DIRECTORY_NAME)
                {
                    return false;
                }
                saw_component = true;
            }
            // `..`、盘符前缀、根目录等一律拒绝。
            _ => return false,
        }
    }
    saw_component
}

/// 解析路径的真实位置：向上找到第一个存在的祖先并解析它（跟随目录联接与符号链接），
/// 再把不存在的尾部按词法拼回去。
fn real_path(path: &Path) -> Option<PathBuf> {
    let mut tail: Vec<&OsStr> = Vec::new();
    let mut current = path;

    loop {
        if let Ok(mut resolved) = fs::canonicalize(current) {
            for part in tail.iter().rev() {
                resolved.push(part);
            }
            return Some(resolved);
        }
        let name = current.file_name()?;
        tail.push(name);
        current = current.parent()?;
    }
}

fn component_eq(left: &Component<'_>, right: &Component<'_>) -> bool {
    left.as_os_str().to_string_lossy().to_lowercase()
        == right.as_os_str().to_string_lossy().to_lowercase()
}

/// 路径是否是重解析点（符号链接、目录联接等）。
///
/// `DirEntry::file_type().is_symlink()` 只识别符号链接，目录联接会被报告为普通目录；
/// 因此这里读取文件属性中的 `FILE_ATTRIBUTE_REPARSE_POINT`。无法读取元数据时按重解析点
/// 处理：宁可不进入，也不跟随到未知位置。
pub fn is_reparse_point(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;

        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

        fs::symlink_metadata(path).map_or(true, |metadata| {
            metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        })
    }
    #[cfg(not(windows))]
    {
        fs::symlink_metadata(path).map_or(true, |metadata| metadata.file_type().is_symlink())
    }
}

fn starts_with_ignore_case(path: &Path, prefix: &Path) -> bool {
    let mut components = path.components();
    for expected in prefix.components() {
        match components.next() {
            Some(actual) if component_eq(&actual, &expected) => {}
            _ => return false,
        }
    }
    true
}

/// `path` 是否位于资源库内：先做词法判断，再确认解析联接/符号链接后的真实路径仍在库内。
///
/// 路径可以尚不存在（例如移动目标）；不存在部分按词法处理，其已存在的祖先仍会被解析。
pub fn is_within_library(library: &Library, path: &Path) -> bool {
    let Some(relative) = library.try_get_relative_path(&path.to_string_lossy()) else {
        return false;
    };
    if has_data_directory_component(Path::new(&relative)) {
        return false;
    }

    let (Some(real), Some(real_root)) =
        (real_path(path), real_path(Path::new(library.root_path())))
    else {
        return false;
    };
    starts_with_ignore_case(&real, &real_root)
}

/// 库内记录对应的、确认位于资源库内的磁盘路径；记录路径畸形或经真实路径逃逸时返回 `None`。
pub fn resolve_library_record_path(library: &Library, stored_path: &str) -> Option<PathBuf> {
    if !is_safe_stored_path(stored_path) {
        return None;
    }
    let path = Path::new(library.root_path()).join(stored_path);
    is_within_library(library, &path).then_some(path)
}

/// 媒体记录的磁盘路径：库内记录必须通过真实路径包含性检查；外部引用使用其绝对路径。
pub fn resolve_record_path(library: &Library, record: &MediaRecord) -> Option<PathBuf> {
    if record.location_kind == MediaLocationKind::Library {
        resolve_library_record_path(library, &record.stored_path)
    } else {
        record.resolve_path_checked(library.root_path())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library_in(workspace: &tempfile::TempDir) -> Library {
        let root = workspace.path().join("Library");
        std::fs::create_dir_all(&root).unwrap();
        Library::new(root.to_string_lossy().into_owned(), "测试库")
    }

    #[test]
    fn stored_path_safety_rejects_escapes_and_data_directory() {
        for safe in ["a.jpg", r"旅行\2024\a.jpg", "旅行/2024/a.jpg", "a.b.c.jpg"] {
            assert!(is_safe_stored_path(safe), "{safe}");
        }
        for unsafe_path in [
            "",
            "   ",
            r"C:\Windows\a.jpg",
            r"..\a.jpg",
            r"旅行\..\..\a.jpg",
            ".frameshelf/library.db",
            r"sub\.FRAMESHELF\a.jpg",
            r"C:a.jpg",
        ] {
            assert!(!is_safe_stored_path(unsafe_path), "{unsafe_path}");
        }
    }

    #[test]
    fn within_library_accepts_inner_paths_and_rejects_outside_or_data_paths() {
        let workspace = tempfile::tempdir().unwrap();
        let library = library_in(&workspace);
        let root = Path::new(library.root_path());

        std::fs::create_dir_all(root.join("旅行")).unwrap();
        std::fs::write(root.join("旅行").join("a.jpg"), b"a").unwrap();

        assert!(is_within_library(&library, root));
        assert!(is_within_library(&library, &root.join("旅行")));
        assert!(is_within_library(
            &library,
            &root.join("旅行").join("a.jpg")
        ));
        // 尚不存在的目标按词法判断。
        assert!(is_within_library(
            &library,
            &root.join("新文件夹").join("b.jpg")
        ));

        assert!(!is_within_library(&library, workspace.path()));
        assert!(!is_within_library(
            &library,
            &workspace.path().join("other.jpg")
        ));
        assert!(!is_within_library(&library, &root.join(".frameshelf")));
        assert!(!is_within_library(
            &library,
            &root.join("旅行").join(".frameshelf").join("x.jpg")
        ));
    }

    #[test]
    fn record_path_resolution_rejects_malformed_stored_paths() {
        let workspace = tempfile::tempdir().unwrap();
        let library = library_in(&workspace);
        let root = Path::new(library.root_path());
        std::fs::write(root.join("a.jpg"), b"a").unwrap();

        assert_eq!(
            resolve_library_record_path(&library, "a.jpg"),
            Some(root.join("a.jpg"))
        );
        assert_eq!(resolve_library_record_path(&library, r"..\..\a.jpg"), None);
        assert_eq!(
            resolve_library_record_path(&library, r"C:\Windows\a.jpg"),
            None
        );
        assert_eq!(
            resolve_library_record_path(&library, ".frameshelf/library.db"),
            None
        );
    }

    #[test]
    fn directory_link_escaping_the_library_is_rejected() {
        let workspace = tempfile::tempdir().unwrap();
        let library = library_in(&workspace);
        let root = Path::new(library.root_path());

        let outside = workspace.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.jpg"), b"secret").unwrap();

        let link = root.join("escape");
        // 创建符号链接需要特权；没有特权时跳过本测试。
        if std::os::windows::fs::symlink_dir(&outside, &link).is_err() {
            return;
        }

        assert!(is_reparse_point(&link));
        assert!(!is_reparse_point(root));
        assert!(!is_reparse_point(&outside));

        assert!(!is_within_library(&library, &link.join("secret.jpg")));
        assert!(!is_within_library(&library, &link));
        assert_eq!(
            resolve_library_record_path(&library, r"escape\secret.jpg"),
            None
        );
    }

    #[test]
    fn unreadable_paths_are_treated_as_reparse_points() {
        let workspace = tempfile::tempdir().unwrap();
        assert!(is_reparse_point(&workspace.path().join("missing")));
    }
}

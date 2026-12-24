//! 资源库目录布局与路径辅助（对应旧版 `Models/Library.cs`）。
//!
//! 路径组合与包含关系判断只使用 `std::path` 进行词法处理，不访问文件系统。

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::media_record::MediaRecord;

/// 一个已打开的资源库：存放媒体集合及其全部数据的文件夹。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Library {
    /// 资源库文件夹的绝对路径（构造时规范化为完整路径并去掉末尾目录分隔符）。
    pub root_path: String,
    /// 资源库显示名称。
    pub name: String,
}

impl Library {
    /// 存放全部资源库数据的隐藏目录名。
    pub const DATA_DIRECTORY_NAME: &'static str = ".frameshelf";
    /// 资源库标识文件名。
    pub const MANIFEST_FILE_NAME: &'static str = "library.json";
    /// 资源库数据库文件名。
    pub const DATABASE_FILE_NAME: &'static str = "library.db";
    /// 缩略图缓存目录名。
    pub const THUMBNAIL_DIRECTORY_NAME: &'static str = "thumbnails";
    /// 用户自定义封面目录名（独立于可自动回收的缩略图缓存）。
    pub const COVER_DIRECTORY_NAME: &'static str = "covers";
    /// 本版本写入的格式版本；由更新版本创建的资源库会被拒绝。
    pub const CURRENT_FORMAT_VERSION: i32 = 1;

    /// 创建资源库模型，并把根路径规范化为绝对路径、去掉末尾目录分隔符
    /// （对应旧版 `Path.TrimEndingDirectorySeparator(Path.GetFullPath(rootPath))`）。
    pub fn new(root_path: impl Into<String>, name: impl Into<String>) -> Self {
        let root_path = root_path.into();
        let normalized = if root_path.trim().is_empty() {
            root_path
        } else {
            absolute_path(&root_path)
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or(root_path)
        };

        Self {
            root_path: normalized,
            name: name.into(),
        }
    }

    /// 资源库文件夹的绝对路径。
    pub fn root_path(&self) -> &str {
        &self.root_path
    }

    /// 资源库显示名称。
    pub fn name(&self) -> &str {
        &self.name
    }

    /// 存放全部资源库数据的隐藏目录：`<根>/.frameshelf`。
    pub fn data_directory(&self) -> PathBuf {
        Path::new(&self.root_path).join(Self::DATA_DIRECTORY_NAME)
    }

    /// 资源库标识文件：`<根>/.frameshelf/library.json`。
    pub fn manifest_path(&self) -> PathBuf {
        self.data_directory().join(Self::MANIFEST_FILE_NAME)
    }

    /// 资源库数据库：`<根>/.frameshelf/library.db`。
    pub fn database_path(&self) -> PathBuf {
        self.data_directory().join(Self::DATABASE_FILE_NAME)
    }

    /// 缩略图缓存目录：`<根>/.frameshelf/thumbnails`。
    pub fn thumbnail_directory(&self) -> PathBuf {
        self.data_directory().join(Self::THUMBNAIL_DIRECTORY_NAME)
    }

    /// 自定义封面目录：`<根>/.frameshelf/covers`。
    ///
    /// 自定义封面单独存放，不参与缩略图缓存的按大小 LRU 回收。
    pub fn cover_directory(&self) -> PathBuf {
        self.data_directory().join(Self::COVER_DIRECTORY_NAME)
    }

    /// 解析媒体记录对应的实际文件路径。
    pub fn resolve_path(&self, record: &MediaRecord) -> Option<PathBuf> {
        record.resolve_path(&self.root_path)
    }

    /// 当路径位于资源库文件夹内、且不在数据目录中时返回 `true`。
    ///
    /// 数据目录指任意层级中名为 `.frameshelf` 的目录（不区分大小写）。
    pub fn contains_file(&self, full_path: &str) -> bool {
        self.try_get_relative_path(full_path)
            .is_some_and(|relative| relative != "." && !is_data_path(Path::new(&relative)))
    }

    /// 当路径为资源库文件夹本身或其内部的某个文件夹（不含数据目录）时返回 `true`。
    ///
    /// 数据目录指任意层级中名为 `.frameshelf` 的目录（不区分大小写）。
    pub fn contains_folder(&self, full_path: &str) -> bool {
        self.try_get_relative_path(full_path)
            .is_some_and(|relative| !is_data_path(Path::new(&relative)))
    }

    /// 获取资源库文件夹内某个文件相对资源库的路径（例如 `旅行\2024\a.jpg`）。
    ///
    /// 与旧版 `TryGetRelativePath` 对应：路径在资源库之外时返回 `None`；
    /// 路径就是资源库根目录本身时返回 `Some(".")`。
    pub fn try_get_relative_path(&self, full_path: &str) -> Option<String> {
        let root = absolute_path(&self.root_path)?;
        let target = absolute_path(full_path)?;
        let root_components: Vec<Component<'_>> = root.components().collect();
        let target_components: Vec<Component<'_>> = target.components().collect();

        if root_components.is_empty() || target_components.len() < root_components.len() {
            return None;
        }

        for (root_part, target_part) in root_components.iter().zip(&target_components) {
            if !component_eq(root_part, target_part) {
                return None;
            }
        }

        let remainder = &target_components[root_components.len()..];
        if remainder.is_empty() {
            return Some(".".to_string());
        }

        let mut relative = PathBuf::new();
        for component in remainder {
            match component {
                Component::Normal(part) => relative.push(part),
                Component::CurDir => {}
                _ => return None,
            }
        }

        Some(relative.to_string_lossy().into_owned())
    }
}

/// 判断相对路径是否位于 `.frameshelf` 数据目录中（任意层级，不区分大小写）。
pub(crate) fn is_data_path(relative_path: &Path) -> bool {
    relative_path.components().any(|component| {
        matches!(
            component,
            Component::Normal(name)
                if name
                    .to_string_lossy()
                    .eq_ignore_ascii_case(Library::DATA_DIRECTORY_NAME)
        )
    })
}

/// 把路径转为绝对路径并做词法规范化（折叠 `.` 与 `..`），不访问文件系统。
fn absolute_path(path: &str) -> Option<PathBuf> {
    let parsed = Path::new(path);
    let combined = if parsed.is_absolute() {
        parsed.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(parsed)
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

    Some(normalized)
}

/// 比较路径组件；Windows 路径名为大小写不敏感，这里统一按 Unicode 小写比较。
pub(crate) fn component_eq(left: &Component<'_>, right: &Component<'_>) -> bool {
    left.as_os_str().to_string_lossy().to_lowercase()
        == right.as_os_str().to_string_lossy().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{MediaKind, MediaLocationKind};
    use serde_json::json;

    fn sample_root() -> String {
        std::env::temp_dir()
            .join("FrameShelfModelsTest")
            .join("LibraryRoot")
            .to_string_lossy()
            .into_owned()
    }

    fn sample_record(location_kind: MediaLocationKind, stored_path: &str) -> MediaRecord {
        MediaRecord {
            id: 7,
            location_kind,
            stored_path: stored_path.to_string(),
            folder: "旅行\\2024".to_string(),
            file_name: "a.jpg".to_string(),
            kind: MediaKind::Image,
            size_bytes: 123,
            last_write_time: "2026-12-19T08:30:00.0000000+00:00".to_string(),
            imported_at: "2026-12-19T08:31:00.0000000+00:00".to_string(),
            rating: 3,
        }
    }

    #[test]
    fn new_normalizes_root_path_and_trims_trailing_separator() {
        let root = sample_root();
        let with_trailing = format!("{root}{}", std::path::MAIN_SEPARATOR);
        let library = Library::new(with_trailing, "测试库");

        assert_eq!(library.root_path(), root);
        assert_eq!(library.name(), "测试库");
    }

    #[test]
    fn new_resolves_relative_paths_to_absolute_paths() {
        let library = Library::new("relative-library-folder", "相对路径");
        let expected = std::env::current_dir()
            .unwrap()
            .join("relative-library-folder")
            .to_string_lossy()
            .into_owned();

        assert_eq!(library.root_path(), expected);
        assert!(Path::new(library.root_path()).is_absolute());
    }

    #[test]
    fn path_accessors_combine_expected_names() {
        let root = sample_root();
        let library = Library::new(&root, "库");

        assert_eq!(
            library.data_directory(),
            Path::new(&root).join(".frameshelf")
        );
        assert_eq!(
            library.manifest_path(),
            Path::new(&root).join(".frameshelf").join("library.json")
        );
        assert_eq!(
            library.database_path(),
            Path::new(&root).join(".frameshelf").join("library.db")
        );
        assert_eq!(
            library.thumbnail_directory(),
            Path::new(&root).join(".frameshelf").join("thumbnails")
        );
        assert_eq!(
            library.cover_directory(),
            Path::new(&root).join(".frameshelf").join("covers")
        );
        assert_eq!(Library::DATA_DIRECTORY_NAME, ".frameshelf");
        assert_eq!(Library::MANIFEST_FILE_NAME, "library.json");
        assert_eq!(Library::DATABASE_FILE_NAME, "library.db");
        assert_eq!(Library::THUMBNAIL_DIRECTORY_NAME, "thumbnails");
        assert_eq!(Library::COVER_DIRECTORY_NAME, "covers");
        assert_eq!(Library::CURRENT_FORMAT_VERSION, 1);
    }

    #[test]
    fn resolve_path_uses_relative_for_library_and_absolute_for_referenced() {
        let root = sample_root();
        let library = Library::new(&root, "库");

        let owned = sample_record(MediaLocationKind::Library, "旅行\\2024\\a.jpg");
        assert_eq!(
            library.resolve_path(&owned),
            Some(Path::new(&root).join("旅行\\2024\\a.jpg"))
        );
        assert_eq!(
            owned.resolve_path(&root),
            Some(Path::new(&root).join("旅行\\2024\\a.jpg"))
        );

        let external = r"D:\外部素材\clip.mp4";
        let referenced = sample_record(MediaLocationKind::Referenced, external);
        assert_eq!(
            library.resolve_path(&referenced),
            Some(PathBuf::from(external))
        );
        assert_eq!(
            referenced.resolve_path(&root),
            Some(PathBuf::from(external))
        );
    }

    #[test]
    fn try_get_relative_path_handles_root_inside_outside_and_normalization() {
        let root = sample_root();
        let library = Library::new(&root, "库");

        assert_eq!(library.try_get_relative_path(&root), Some(".".to_string()));

        let nested = Path::new(&root).join("旅行").join("2024").join("a.jpg");
        assert_eq!(
            library.try_get_relative_path(&nested.to_string_lossy()),
            Some(
                Path::new("旅行")
                    .join("2024")
                    .join("a.jpg")
                    .to_string_lossy()
                    .into_owned()
            )
        );

        let with_dotdot = Path::new(&root)
            .join("旅行")
            .join("..")
            .join("照片")
            .join("b.png");
        assert_eq!(
            library.try_get_relative_path(&with_dotdot.to_string_lossy()),
            Some(
                Path::new("照片")
                    .join("b.png")
                    .to_string_lossy()
                    .into_owned()
            )
        );

        // 大小写不同的根路径在 Windows 语义下仍视为位于资源库内。
        let upper_root = root.to_uppercase();
        let upper_library = Library::new(&upper_root, "库");
        assert_eq!(
            upper_library.try_get_relative_path(&nested.to_string_lossy()),
            Some(
                Path::new("旅行")
                    .join("2024")
                    .join("a.jpg")
                    .to_string_lossy()
                    .into_owned()
            )
        );

        let sibling = format!("{root}Sibling");
        assert_eq!(library.try_get_relative_path(&sibling), None);
        assert_eq!(
            library.try_get_relative_path(r"D:\完全不同的路径\a.jpg"),
            None
        );
    }

    #[test]
    fn contains_file_and_folder_exclude_data_directory() {
        let root = sample_root();
        let library = Library::new(&root, "库");

        assert!(!library.contains_file(&root));
        assert!(library.contains_folder(&root));

        let nested_file = Path::new(&root).join("照片").join("a.jpg");
        assert!(library.contains_file(&nested_file.to_string_lossy()));
        let nested_folder = Path::new(&root).join("照片");
        assert!(library.contains_folder(&nested_folder.to_string_lossy()));

        let data_dir = Path::new(&root).join(".frameshelf");
        assert!(!library.contains_folder(&data_dir.to_string_lossy()));
        assert!(!library.contains_file(&data_dir.to_string_lossy()));

        let manifest = Path::new(&root).join(".frameshelf").join("library.json");
        assert!(!library.contains_file(&manifest.to_string_lossy()));
        assert!(!library.contains_folder(&manifest.to_string_lossy()));

        // 大小写不同也视为数据目录。
        let upper_data_dir = Path::new(&root).join(".FRAMESHELF").join("thumbnails");
        assert!(!library.contains_folder(&upper_data_dir.to_string_lossy()));

        // 前缀相同的普通目录不属于数据目录。
        let similarly_named = Path::new(&root).join(".frameshelf_backup").join("a.jpg");
        assert!(library.contains_file(&similarly_named.to_string_lossy()));

        let sibling_file = Path::new(&format!("{root}Sibling")).join("a.jpg");
        assert!(!library.contains_file(&sibling_file.to_string_lossy()));
        assert!(!library.contains_folder(&sibling_file.to_string_lossy()));
    }

    #[test]
    fn serializes_camel_case_fields() {
        let library = Library::new(r"D:\Media\库", "库");
        let value = serde_json::to_value(&library).unwrap();
        assert_eq!(
            value,
            json!({
                "rootPath": r"D:\Media\库",
                "name": "库"
            })
        );
        let back: Library = serde_json::from_value(value).unwrap();
        assert_eq!(back, library);
    }
}

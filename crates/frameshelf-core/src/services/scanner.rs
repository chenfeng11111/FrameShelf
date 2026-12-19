//! 文件夹扫描（按受支持的扩展名枚举媒体文件）。
//!
//! 对应旧版 `Services/FolderScanner.cs`（以及 `IFolderScanner.cs`）：枚举受支持的图片和视频
//! 文件，用于收集导入候选；永远不会进入资源库的 `.frameshelf` 数据目录（目录名比较不区分
//! 大小写）。
//!
//! 与旧版保持一致的行为细节：
//! - 先校验根目录存在，不存在时返回 [`Error::NotFound`]（消息 `文件夹不存在：<路径>`）；
//! - 递归扫描时使用栈深度优先，文件与目录的最终顺序按文件名忽略大小写排序（稳定排序）；
//! - 每个目录单独吞掉枚举/权限/IO 错误（该目录视为空，继续扫描其他目录）；
//! - 只跳过名为 `.frameshelf` 的子目录，不跳过隐藏目录或符号链接目录；
//! - 只按扩展名筛选（[`crate::rules::media_formats::get_kind`]），不读取文件内容。
//!
//! 返回的 [`MediaItem`] 使用完整绝对路径、文件名、类型、字节大小和最后写入时间；由于
//! [`MediaItem::last_write_time`] 是字符串字段，这里写入与数据库契约一致的 UTC `"O"` 格式
//! 文本（`yyyy-MM-ddTHH:mm:ss.fffffff+00:00`）。旧版模型保存的是本地 `DateTime`，导入时
//! 会再转换回 UTC；Rust 侧直接保存 UTC 文本，避免平台时区依赖。

use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::models::{Library, MediaItem, MediaKind};
use crate::rules::media_formats;

use super::library::format_utc_time;

const EMPTY_FOLDER_MESSAGE: &str = "文件夹路径不能为空。";

/// 文件夹扫描器的无状态包装类型（对应旧版 `FolderScanner`）。
#[derive(Debug, Clone, Copy, Default)]
pub struct FolderScanner;

impl FolderScanner {
    /// 创建扫描器实例。
    pub const fn new() -> Self {
        Self
    }

    /// 枚举文件夹中受支持的图片和视频文件。
    ///
    /// `recursive` 对应旧版 `ScanAsync` 的 `recursive` 参数（旧版默认值为 `true`，Rust 中
    /// 由调用方显式传入）。
    pub fn scan(&self, folder_path: &str, recursive: bool) -> Result<Vec<MediaItem>> {
        scan_folder(folder_path, recursive)
    }
}

/// 枚举文件夹中受支持的图片和视频文件。
///
/// 默认语义为递归（调用方传 `recursive = true`）；不进入任何名为 `.frameshelf` 的子目录
/// （忽略大小写）。目录不存在时返回 [`Error::NotFound`]，路径为空白时返回
/// [`Error::Invalid`]；单个子目录无法访问时跳过该目录。
pub fn scan_folder(folder_path: &str, recursive: bool) -> Result<Vec<MediaItem>> {
    if folder_path.trim().is_empty() {
        return Err(Error::Invalid(EMPTY_FOLDER_MESSAGE.to_string()));
    }

    let root = Path::new(folder_path);

    if !root.is_dir() {
        return Err(Error::NotFound(format!("文件夹不存在：{folder_path}")));
    }

    let mut items = Vec::new();
    let mut pending: Vec<PathBuf> = vec![root.to_path_buf()];

    while let Some(current) = pending.pop() {
        let Some(entries) = read_entries_safely(&current) else {
            continue;
        };

        let mut directories = Vec::new();

        for entry in entries {
            let path = entry.path();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };

            let is_directory = file_type.is_dir() || (file_type.is_symlink() && path.is_dir());

            if is_directory {
                if recursive {
                    directories.push(path);
                }
                continue;
            }

            let is_file = file_type.is_file() || (file_type.is_symlink() && path.is_file());

            if !is_file {
                continue;
            }

            let path_text = path.to_string_lossy();
            let Some(kind) = media_formats::get_kind(&path_text) else {
                continue;
            };

            items.push(build_media_item(&path, kind)?);
        }

        for directory in directories {
            let is_data_directory = directory.file_name().is_some_and(|name| {
                name.to_string_lossy()
                    .eq_ignore_ascii_case(Library::DATA_DIRECTORY_NAME)
            });

            if !is_data_directory {
                pending.push(directory);
            }
        }
    }

    items.sort_by_key(|item| item.file_name.to_lowercase());

    Ok(items)
}

/// 读取目录项；对应旧版 `EnumerateSafely`：任何枚举错误都视为空目录。
fn read_entries_safely(directory: &Path) -> Option<Vec<fs::DirEntry>> {
    let read_dir = fs::read_dir(directory).ok()?;
    let mut entries = Vec::new();

    for entry in read_dir {
        match entry {
            Ok(entry) => entries.push(entry),
            Err(_) => return None,
        }
    }

    Some(entries)
}

/// 读取文件信息并构造 [`MediaItem`]（对应旧版 `MediaItem.FromFile`）。
fn build_media_item(path: &Path, kind: MediaKind) -> Result<MediaItem> {
    let metadata = fs::metadata(path)?;
    let file_path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let modified = metadata.modified()?;
    let size_bytes = i64::try_from(metadata.len()).unwrap_or(i64::MAX);

    Ok(MediaItem {
        file_path: file_path.to_string_lossy().into_owned(),
        file_name,
        kind,
        size_bytes,
        last_write_time: format_utc_time(modified),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn root_text(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    fn write_file(root: &Path, relative: &str, bytes: &[u8]) -> PathBuf {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, bytes).unwrap();
        path
    }

    fn file_names(items: &[MediaItem]) -> Vec<&str> {
        items.iter().map(|item| item.file_name.as_str()).collect()
    }

    fn assert_utc_roundtrip_timestamp(value: &str) {
        let bytes = value.as_bytes();
        assert_eq!(bytes.len(), 33, "unexpected timestamp: {value}");

        for (index, byte) in bytes.iter().enumerate() {
            match index {
                4 | 7 => assert_eq!(*byte, b'-'),
                10 => assert_eq!(*byte, b'T'),
                13 | 16 => assert_eq!(*byte, b':'),
                19 => assert_eq!(*byte, b'.'),
                27 => assert_eq!(*byte, b'+'),
                30 => assert_eq!(*byte, b':'),
                _ => assert!(byte.is_ascii_digit(), "unexpected timestamp: {value}"),
            }
        }
    }

    #[test]
    fn scan_is_recursive_by_default_and_sorts_by_file_name_ignoring_case() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().join("Media");
        write_file(&root, "b.jpg", b"bb");
        write_file(&root, "A.png", b"a");
        write_file(&root, "notes.txt", b"ignored");
        write_file(&root, "without_extension", b"ignored");
        write_file(&root, "sub/c.mp4", b"ccc");
        write_file(&root, "sub/nested/d.webp", b"dddd");
        write_file(&root, "sub/nested/Z.MP4", b"zzzzz");

        let all = scan_folder(&root_text(&root), true).unwrap();

        assert_eq!(
            file_names(&all),
            ["A.png", "b.jpg", "c.mp4", "d.webp", "Z.MP4"]
        );
        assert_eq!(all[0].kind, MediaKind::Image);
        assert_eq!(all[1].kind, MediaKind::Image);
        assert_eq!(all[2].kind, MediaKind::Video);
        assert_eq!(all[3].kind, MediaKind::Image);
        assert_eq!(all[4].kind, MediaKind::Video);

        let flat = scan_folder(&root_text(&root), false).unwrap();
        assert_eq!(file_names(&flat), ["A.png", "b.jpg"]);
    }

    #[test]
    fn scan_skips_data_directory_but_keeps_other_directories() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().join("Media");
        write_file(&root, "visible.jpg", b"v");
        write_file(&root, ".frameshelf/hidden.jpg", b"h");
        write_file(&root, ".frameshelf/nested/deep.png", b"d");
        write_file(&root, ".frameshelf_backup/kept.jpg", b"k");
        write_file(&root, "sub/.FrameShelf/skipped.mp4", b"s");
        write_file(&root, ".hidden/inside.png", b"i");

        let items = scan_folder(&root_text(&root), true).unwrap();

        assert_eq!(
            file_names(&items),
            ["inside.png", "kept.jpg", "visible.jpg"]
        );
    }

    #[test]
    fn scan_filters_extensions_including_mixed_case() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().join("Media");
        for name in [
            "a.jpg",
            "b.JPEG",
            "c.GiF",
            "d.Mp4",
            "e.MKV",
            "f.3Gp",
            "g.txt",
            "h.psd",
            "i.jpg.bak",
            "j.",
        ] {
            write_file(&root, name, b"x");
        }

        let items = scan_folder(&root_text(&root), true).unwrap();
        let names = file_names(&items);

        assert_eq!(
            names,
            ["a.jpg", "b.JPEG", "c.GiF", "d.Mp4", "e.MKV", "f.3Gp"]
        );
        assert_eq!(
            items.iter().map(|item| item.kind).collect::<Vec<_>>(),
            [
                MediaKind::Image,
                MediaKind::Image,
                MediaKind::Image,
                MediaKind::Video,
                MediaKind::Video,
                MediaKind::Video,
            ]
        );
    }

    #[test]
    fn scan_empty_and_nested_empty_directories_returns_empty_list() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().join("Empty");
        fs::create_dir_all(root.join("child")).unwrap();

        assert!(scan_folder(&root_text(&root), true).unwrap().is_empty());
        assert!(scan_folder(&root_text(&root), false).unwrap().is_empty());
    }

    #[test]
    fn scan_populates_item_metadata() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path().join("Media");
        let path = write_file(&root, "sub/photo.JPG", &[1, 2, 3, 4, 5]);

        let items = scan_folder(&root_text(&root), true).unwrap();

        assert_eq!(items.len(), 1);
        let item = &items[0];
        assert_eq!(
            item.file_path,
            std::path::absolute(&path)
                .unwrap()
                .to_string_lossy()
                .into_owned()
        );
        assert_eq!(item.file_name, "photo.JPG");
        assert_eq!(item.kind, MediaKind::Image);
        assert_eq!(item.size_bytes, 5);
        assert_utc_roundtrip_timestamp(&item.last_write_time);
        assert_eq!(item.extension(), "JPG");
    }

    #[test]
    fn scan_rejects_missing_folder_with_legacy_message() {
        let workspace = tempfile::tempdir().unwrap();
        let missing = workspace.path().join("Missing");
        let missing_text = root_text(&missing);

        match scan_folder(&missing_text, true) {
            Err(Error::NotFound(message)) => {
                assert_eq!(message, format!("文件夹不存在：{missing_text}"));
            }
            other => panic!("expected NotFound, got {other:?}"),
        }
    }

    #[test]
    fn scan_rejects_file_path_and_blank_path() {
        let workspace = tempfile::tempdir().unwrap();
        let file = write_file(workspace.path(), "photo.jpg", b"x");
        let file_text = root_text(&file);

        match scan_folder(&file_text, true) {
            Err(Error::NotFound(message)) => {
                assert_eq!(message, format!("文件夹不存在：{file_text}"));
            }
            other => panic!("expected NotFound, got {other:?}"),
        }

        for blank in ["", "   "] {
            match scan_folder(blank, true) {
                Err(Error::Invalid(_)) => {}
                other => panic!("expected Invalid, got {other:?}"),
            }
        }
    }

    #[test]
    fn folder_scanner_wrapper_delegates_to_scan_folder() {
        let workspace: TempDir = tempfile::tempdir().unwrap();
        let root = workspace.path().join("Media");
        write_file(&root, "top.jpg", b"t");
        write_file(&root, "sub/nested.mp4", b"n");

        let scanner = FolderScanner::new();
        assert_eq!(
            file_names(&scanner.scan(&root_text(&root), false).unwrap()),
            ["top.jpg"]
        );
        assert_eq!(
            file_names(&scanner.scan(&root_text(&root), true).unwrap()),
            ["nested.mp4", "top.jpg"]
        );
    }
}

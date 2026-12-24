//! 自定义视频封面存储。
//!
//! 自定义封面保存在资源库的独立目录 `<根>/.frameshelf/covers/<media.id>.jpg`，
//! 与缩略图缓存目录 `<根>/.frameshelf/thumbnails/` 完全分离：
//!
//! - 只要自定义封面存在，缩略图服务就优先返回它，而不是生成/复用缓存缩略图；
//! - 缩略图缓存按容量 LRU 清理时只扫描 `thumbnails/`，不会删除自定义封面；
//! - 写入先落到同目录的临时文件再原子重命名，成功后不会残留临时文件。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::{Error, Result};
use crate::models::Library;

static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 某个媒体记录的自定义封面路径：`<根>/.frameshelf/covers/<media_id>.jpg`。
pub fn cover_path(library: &Library, media_id: i64) -> PathBuf {
    library
        .cover_directory()
        .join(format!("{media_id}.jpg"))
}

/// 某个媒体记录是否存在自定义封面文件。
pub fn has_cover(library: &Library, media_id: i64) -> bool {
    cover_path(library, media_id).is_file()
}

/// 把 `source_path` 的图片保存为该媒体的自定义封面。
///
/// 目录不存在时自动创建；源文件不存在或为空时返回错误；替换已有封面时先写入临时文件，
/// 再原子重命名到最终路径，失败时清理临时文件并保留旧封面。
pub fn save_cover(library: &Library, media_id: i64, source_path: &Path) -> Result<PathBuf> {
    let metadata = fs::metadata(source_path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            Error::NotFound(format!("封面源文件不存在：{}", source_path.display()))
        } else {
            Error::Io(error)
        }
    })?;
    if !metadata.is_file() || metadata.len() == 0 {
        return Err(Error::Invalid("封面源文件为空。".to_string()));
    }

    let directory = library.cover_directory();
    fs::create_dir_all(&directory)?;
    let final_path = cover_path(library, media_id);
    let temp_path = directory.join(format!("{media_id}.{}.tmp", new_file_token()));

    let result = (|| -> Result<()> {
        fs::copy(source_path, &temp_path)?;
        let written = fs::metadata(&temp_path)?.len();
        if written == 0 {
            return Err(Error::Invalid("封面图像为空。".to_string()));
        }
        // 改名之前先落盘，避免断电后封面只有半截内容。
        fs::OpenOptions::new()
            .write(true)
            .open(&temp_path)?
            .sync_all()?;
        fs::rename(&temp_path, &final_path)?;
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }

    result?;
    Ok(final_path)
}

/// 删除某个媒体的自定义封面；封面不存在时视为成功。
pub fn remove_cover(library: &Library, media_id: i64) -> Result<()> {
    let path = cover_path(library, media_id);
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(Error::Io(error)),
    }
}

/// 生成 32 位小写十六进制唯一标识，用于同目录临时文件，避免并发写入互相覆盖。
fn new_file_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let sequence = u128::from(TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed));
    let pid = u128::from(std::process::id());
    let mixed = nanos
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(sequence.wrapping_mul(0xBF58_476D_1CE4_E5B9))
        .wrapping_add(pid << 64);

    format!("{mixed:032x}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn library_in(temp: &tempfile::TempDir) -> Library {
        Library::new(
            temp.path().join("Library").to_string_lossy().into_owned(),
            "测试库",
        )
    }

    #[test]
    fn cover_path_uses_the_separate_covers_directory() {
        let temp = tempdir().unwrap();
        let library = library_in(&temp);
        let path = cover_path(&library, 42);
        assert_eq!(
            path,
            library.cover_directory().join("42.jpg"),
            "自定义封面应位于独立的 covers 目录"
        );
        assert_ne!(path, library.thumbnail_directory().join("42.jpg"));
    }

    #[test]
    fn save_cover_writes_file_atomically_and_overwrites_existing_cover() {
        let temp = tempdir().unwrap();
        let library = library_in(&temp);
        let source = temp.path().join("frame.jpg");
        fs::write(&source, b"first").unwrap();

        let path = save_cover(&library, 7, &source).unwrap();
        assert_eq!(path, cover_path(&library, 7));
        assert_eq!(fs::read(&path).unwrap(), b"first");
        assert!(has_cover(&library, 7));

        fs::write(&source, b"second").unwrap();
        let path = save_cover(&library, 7, &source).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");

        let entries: Vec<_> = fs::read_dir(library.cover_directory())
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["7.jpg".to_string()]);
    }

    #[test]
    fn save_cover_rejects_missing_or_empty_sources() {
        let temp = tempdir().unwrap();
        let library = library_in(&temp);
        let missing = temp.path().join("missing.jpg");

        assert!(matches!(
            save_cover(&library, 1, &missing),
            Err(Error::NotFound(_))
        ));

        let empty = temp.path().join("empty.jpg");
        fs::write(&empty, b"").unwrap();
        assert!(matches!(
            save_cover(&library, 1, &empty),
            Err(Error::Invalid(_))
        ));
        assert!(!has_cover(&library, 1));
    }

    #[test]
    fn remove_cover_is_idempotent() {
        let temp = tempdir().unwrap();
        let library = library_in(&temp);
        let source = temp.path().join("frame.jpg");
        fs::write(&source, b"frame").unwrap();
        save_cover(&library, 9, &source).unwrap();

        remove_cover(&library, 9).unwrap();
        assert!(!has_cover(&library, 9));
        remove_cover(&library, 9).unwrap();
    }
}

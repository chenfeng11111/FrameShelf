use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::models::{Library, MediaRecord};

/// 缩略图在媒体文件写入后的一秒之内仍然有效；这点容差用于吸收文件系统粗糙的时间戳精度。
const STALE_TOLERANCE: Duration = Duration::from_secs(1);

/// 构造某条记录的缩略图缓存路径：`<资源库根>/.frameshelf/thumbnails/<id>.jpg`。
pub fn thumbnail_path(library: &Library, record: &MediaRecord) -> PathBuf {
    library
        .thumbnail_directory()
        .join(format!("{}.jpg", record.id))
}

/// 报告媒体文件已缓存的缩略图是否可以复用。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CacheStatus {
    /// 媒体文件本身已不存在；无法显示缩略图。
    MediaMissing,
    /// 缓存的缩略图是最新的。
    Fresh,
    /// 媒体文件在缩略图生成之后被修改过。
    Stale,
}

/// 检查媒体文件及其缓存的缩略图。
pub(super) fn check_cache(thumbnail_path: &Path, media_path: &Path) -> CacheStatus {
    if !media_path.is_file() {
        return CacheStatus::MediaMissing;
    }

    if is_fresh(thumbnail_path, media_path) {
        CacheStatus::Fresh
    } else {
        CacheStatus::Stale
    }
}

/// 当缓存的缩略图比媒体文件更新（允许 1 秒容差）时返回 `true`。
fn is_fresh(thumbnail_path: &Path, media_path: &Path) -> bool {
    if !thumbnail_path.is_file() {
        return false;
    }

    let (Ok(thumbnail_metadata), Ok(media_metadata)) =
        (fs::metadata(thumbnail_path), fs::metadata(media_path))
    else {
        return false;
    };

    let (Ok(thumbnail_write), Ok(media_write)) =
        (thumbnail_metadata.modified(), media_metadata.modified())
    else {
        return false;
    };

    match media_write.duration_since(thumbnail_write) {
        Ok(elapsed) => elapsed <= STALE_TOLERANCE,
        // 缩略图比媒体文件新：差值为负，旧版同样视为新鲜。
        Err(_) => true,
    }
}

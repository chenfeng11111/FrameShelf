//! 视频元数据读取与入库（对应旧版 `Services/VideoDurationReader.cs`）。
//!
//! 浏览区的后台时长索引和查重都会在用户等待时读取时长，而且二者都必须对资源库数据库
//! 遵守同样的约定：
//!
//! - 已经读取、但没有得到任何可用信息的文件会保存一条空的元数据行，因为该行就是这次尝试的
//!   记录，可以避免同一个损坏的文件被反复打开；
//! - 读取器本身失败（基础设施故障）时不写入任何行，让文件保持待处理状态；
//! - 暂时缺失的文件则完全不写入，等它回来之后会再分析一次。
//!
//! 读取本身通过 [`MetadataReader`] 抽象完成（Windows 上由 `frameshelf-media` 的 MediaInfo 实现），
//! 本模块只负责等待播放占用、判断文件是否存在、写入结果并报告是否得到了可用时长。

use crate::cancel::CancelToken;
use crate::error::{Error, Result};
use crate::models::{Library, MediaMetadata, MediaRecord};
use crate::services::library::format_utc_now;
use crate::services::playback::MediaPlaybackCoordinator;
use crate::traits::{LibraryBackend, MetadataReader};

/// 分析一个视频并保存结果。找到时长时返回 `true`。
///
/// - 文件正在预览播放时（提供了 `playback`），先等待播放暂停、结束、出错或切换到其他媒体；
/// - 文件不存在时不写入任何行，直接返回 `false`；
/// - 读取器返回 `None`（文件本身读不出信息）时写入一条只有提取时间的空行，返回 `false`；
/// - 读取器失败（取消除外，属于基础设施故障）时**不写入任何行**，返回 `false`，下次会重试；
/// - 读取器返回的元数据没有提取时间时由这里补上当前 UTC 时间；
/// - 取消时返回 [`Error::Cancelled`]，不写入任何行。
pub fn ensure_video_metadata(
    record: &MediaRecord,
    library: &Library,
    store: &dyn LibraryBackend,
    reader: &dyn MetadataReader,
    cancel: &CancelToken,
    playback: Option<&MediaPlaybackCoordinator>,
) -> Result<bool> {
    let Some(path) = crate::services::path_guard::resolve_record_path(library, record) else {
        return Ok(false);
    };

    if let Some(coordinator) = playback {
        // 该文件正在预览播放时，延后读取元数据，避免与播放争抢磁盘。
        coordinator.wait_while_playing(path.to_string_lossy().as_ref(), cancel)?;
    }

    if !path.is_file() {
        return Ok(false);
    }

    let extracted = match reader.extract(&path, record.kind, cancel) {
        Ok(value) => value,
        Err(Error::Cancelled) => return Err(Error::Cancelled),
        // 读取器本身失败（原生库不可用等基础设施故障）不是文件的属性：什么都不写入，
        // 让它保持待处理状态，下次再试；否则整库都会被永久记为“已分析但没有结果”。
        Err(_) => return Ok(false),
    };

    // 读取器可能不响应取消（阻塞到返回才成功）；与旧版存储层「取消后跳过写入」一致，
    // 写入前再检查一次，避免停止或切换范围后仍写入该文件的元数据。
    cancel.check()?;

    let found_duration = extracted
        .as_ref()
        .and_then(|metadata| metadata.duration_ms)
        .is_some_and(|duration_ms| duration_ms > 0);

    let metadata = match extracted {
        Some(mut metadata) => {
            if metadata.extracted_at.trim().is_empty() {
                metadata.extracted_at = format_utc_now();
            }
            metadata
        }
        None => MediaMetadata {
            extracted_at: format_utc_now(),
            ..MediaMetadata::default()
        },
    };

    store.save_metadata(record.id, &metadata)?;

    Ok(found_duration)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{MediaKind, MediaLocationKind, MediaQuery};
    use crate::services::library::{create, open_store};
    use crate::store::SqliteLibraryStore;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::thread;
    use std::time::Duration;

    enum Outcome {
        None,
        Metadata(MediaMetadata),
        Failed,
        Cancelled,
        CancelThenMetadata(MediaMetadata),
    }

    struct FakeReader(Outcome);

    impl MetadataReader for FakeReader {
        fn extract(
            &self,
            _file_path: &Path,
            _kind: MediaKind,
            cancel: &CancelToken,
        ) -> Result<Option<MediaMetadata>> {
            cancel.check()?;
            match &self.0 {
                Outcome::None => Ok(None),
                Outcome::Metadata(metadata) => Ok(Some(metadata.clone())),
                Outcome::Failed => Err(Error::Other("读取失败".to_string())),
                Outcome::Cancelled => Err(Error::Cancelled),
                Outcome::CancelThenMetadata(metadata) => {
                    // 模拟不响应取消的读取器：读取期间被取消，但仍返回成功。
                    cancel.cancel();
                    Ok(Some(metadata.clone()))
                }
            }
        }
    }

    fn video_record(file_name: &str) -> MediaRecord {
        MediaRecord {
            id: 0,
            location_kind: MediaLocationKind::Library,
            stored_path: file_name.to_string(),
            folder: String::new(),
            file_name: file_name.to_string(),
            kind: MediaKind::Video,
            size_bytes: 0,
            last_write_time: String::new(),
            imported_at: String::new(),
            rating: 0,
        }
    }

    fn setup(root: &Path, file_name: &str) -> (Library, Arc<SqliteLibraryStore>, MediaRecord) {
        let library = create(root.to_str().unwrap(), "测试库").unwrap();
        let store = open_store(&library).unwrap();
        std::fs::write(library.root_path().to_string() + "/" + file_name, b"video").unwrap();
        let inserted = store.add_media(&[video_record(file_name)]).unwrap();
        (library, store, inserted.into_iter().next().unwrap())
    }

    fn all_media() -> MediaQuery {
        MediaQuery::default()
    }

    #[test]
    fn missing_file_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (library, store, record) = setup(dir.path(), "clip.mp4");
        std::fs::remove_file(record.resolve_path(library.root_path()).unwrap()).unwrap();

        let cancel = CancelToken::new();
        let found = ensure_video_metadata(
            &record,
            &library,
            store.as_ref(),
            &FakeReader(Outcome::None),
            &cancel,
            None,
        )
        .unwrap();

        assert!(!found);
        assert!(store.get_metadata(record.id).unwrap().is_none());
    }

    #[test]
    fn unreadable_file_writes_empty_row() {
        let dir = tempfile::tempdir().unwrap();
        let (library, store, record) = setup(dir.path(), "clip.mp4");

        let cancel = CancelToken::new();
        let found = ensure_video_metadata(
            &record,
            &library,
            store.as_ref(),
            &FakeReader(Outcome::None),
            &cancel,
            None,
        )
        .unwrap();

        assert!(!found);
        let metadata = store.get_metadata(record.id).unwrap().expect("空行");
        assert_eq!(metadata.duration_ms, None);
        assert_eq!(metadata.width, None);
        assert!(!metadata.extracted_at.is_empty());
    }

    #[test]
    fn reader_failure_writes_nothing_so_the_file_stays_pending() {
        let dir = tempfile::tempdir().unwrap();
        let (library, store, record) = setup(dir.path(), "clip.mp4");

        let cancel = CancelToken::new();
        let found = ensure_video_metadata(
            &record,
            &library,
            store.as_ref(),
            &FakeReader(Outcome::Failed),
            &cancel,
            None,
        )
        .unwrap();

        assert!(!found);
        assert!(store.get_metadata(record.id).unwrap().is_none());
        assert_eq!(
            store.count_videos_without_metadata(&all_media()).unwrap(),
            1
        );
    }

    #[test]
    fn zero_duration_is_not_a_usable_duration() {
        let dir = tempfile::tempdir().unwrap();
        let (library, store, record) = setup(dir.path(), "clip.mp4");

        let metadata = MediaMetadata {
            duration_ms: Some(0),
            ..MediaMetadata::default()
        };
        let cancel = CancelToken::new();
        let found = ensure_video_metadata(
            &record,
            &library,
            store.as_ref(),
            &FakeReader(Outcome::Metadata(metadata)),
            &cancel,
            None,
        )
        .unwrap();

        assert!(!found);
        assert_eq!(
            store.get_metadata(record.id).unwrap().unwrap().duration_ms,
            Some(0)
        );
    }

    #[test]
    fn positive_duration_is_saved_and_reported() {
        let dir = tempfile::tempdir().unwrap();
        let (library, store, record) = setup(dir.path(), "clip.mp4");

        let metadata = MediaMetadata {
            width: Some(1920),
            height: Some(1080),
            duration_ms: Some(12_345),
            video_codec: Some("AVC".to_string()),
            extracted_at: "2026-01-01T00:00:00.0000000+00:00".to_string(),
            ..MediaMetadata::default()
        };
        let cancel = CancelToken::new();
        let found = ensure_video_metadata(
            &record,
            &library,
            store.as_ref(),
            &FakeReader(Outcome::Metadata(metadata.clone())),
            &cancel,
            None,
        )
        .unwrap();

        assert!(found);
        let saved = store.get_metadata(record.id).unwrap().unwrap();
        assert_eq!(saved.duration_ms, Some(12_345));
        assert_eq!(saved.video_codec.as_deref(), Some("AVC"));
        // 读取器已给出提取时间时原样保留。
        assert_eq!(saved.extracted_at, metadata.extracted_at);
        assert_eq!(
            store.count_videos_without_metadata(&all_media()).unwrap(),
            0
        );
    }

    #[test]
    fn empty_extracted_at_is_filled() {
        let dir = tempfile::tempdir().unwrap();
        let (library, store, record) = setup(dir.path(), "clip.mp4");

        let metadata = MediaMetadata {
            duration_ms: Some(1_000),
            ..MediaMetadata::default()
        };
        let cancel = CancelToken::new();
        ensure_video_metadata(
            &record,
            &library,
            store.as_ref(),
            &FakeReader(Outcome::Metadata(metadata)),
            &cancel,
            None,
        )
        .unwrap();

        let saved = store.get_metadata(record.id).unwrap().unwrap();
        assert!(!saved.extracted_at.is_empty());
    }

    #[test]
    fn cancellation_propagates_without_writing() {
        let dir = tempfile::tempdir().unwrap();
        let (library, store, record) = setup(dir.path(), "clip.mp4");

        let cancel = CancelToken::new();
        let result = ensure_video_metadata(
            &record,
            &library,
            store.as_ref(),
            &FakeReader(Outcome::Cancelled),
            &cancel,
            None,
        );

        assert!(matches!(result, Err(Error::Cancelled)));
        assert!(store.get_metadata(record.id).unwrap().is_none());
    }

    #[test]
    fn cancellation_after_extract_skips_write() {
        let dir = tempfile::tempdir().unwrap();
        let (library, store, record) = setup(dir.path(), "clip.mp4");

        let cancel = CancelToken::new();
        let result = ensure_video_metadata(
            &record,
            &library,
            store.as_ref(),
            &FakeReader(Outcome::CancelThenMetadata(MediaMetadata {
                duration_ms: Some(3_000),
                ..MediaMetadata::default()
            })),
            &cancel,
            None,
        );

        assert!(matches!(result, Err(Error::Cancelled)));
        assert!(store.get_metadata(record.id).unwrap().is_none());
    }

    #[test]
    fn waits_for_playback_to_release_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let (library, store, record) = setup(dir.path(), "clip.mp4");
        let path: PathBuf = record.resolve_path(library.root_path()).unwrap();

        let coordinator = Arc::new(MediaPlaybackCoordinator::new());
        let lease = coordinator
            .begin_playback(path.to_string_lossy().as_ref())
            .unwrap();
        let cancel = CancelToken::new();

        let worker = {
            let library = library.clone();
            let store = Arc::clone(&store);
            let record = record.clone();
            let coordinator = Arc::clone(&coordinator);
            thread::spawn(move || {
                ensure_video_metadata(
                    &record,
                    &library,
                    store.as_ref(),
                    &FakeReader(Outcome::Metadata(MediaMetadata {
                        duration_ms: Some(2_000),
                        ..MediaMetadata::default()
                    })),
                    &cancel,
                    Some(coordinator.as_ref()),
                )
            })
        };

        thread::sleep(Duration::from_millis(50));
        assert!(!worker.is_finished());
        assert!(store.get_metadata(record.id).unwrap().is_none());

        drop(lease);
        assert!(worker.join().unwrap().unwrap());
        assert_eq!(
            store.get_metadata(record.id).unwrap().unwrap().duration_ms,
            Some(2_000)
        );
    }

    #[test]
    fn cancelled_while_waiting_for_playback() {
        let dir = tempfile::tempdir().unwrap();
        let (library, store, record) = setup(dir.path(), "clip.mp4");
        let path = record.resolve_path(library.root_path()).unwrap();

        let coordinator = Arc::new(MediaPlaybackCoordinator::new());
        let _lease = coordinator
            .begin_playback(path.to_string_lossy().as_ref())
            .unwrap();
        let cancel = CancelToken::new();
        cancel.cancel();

        let result = ensure_video_metadata(
            &record,
            &library,
            store.as_ref(),
            &FakeReader(Outcome::None),
            &cancel,
            Some(coordinator.as_ref()),
        );

        assert!(matches!(result, Err(Error::Cancelled)));
        assert!(store.get_metadata(record.id).unwrap().is_none());
    }
}

use super::*;

/// `add_media` 始终失败的后端，用于验证写库失败时的补偿。
struct FailingAddStore {
    inner: Arc<SqliteLibraryStore>,
}

macro_rules! delegate_backend {
    ($($method:ident($($arg:ident: $arg_ty:ty),*) -> $ret:ty;)*) => {
        $(
            fn $method(&self, $($arg: $arg_ty),*) -> $ret {
                self.inner.$method($($arg),*)
            }
        )*
    };
}

impl LibraryBackend for FailingAddStore {
    fn library(&self) -> &Library {
        self.inner.library()
    }

    fn add_media(&self, _records: &[MediaRecord]) -> Result<Vec<MediaRecord>> {
        Err(Error::Other("磁盘已满".to_string()))
    }

    delegate_backend! {
        query_media(query: &MediaQuery) -> Result<Vec<MediaRecord>>;
        count_media(query: &MediaQuery) -> Result<usize>;
        query_videos_without_metadata(scope: &MediaQuery, after_id: i64, limit: i64) -> Result<Vec<MediaRecord>>;
        count_videos_without_metadata(scope: &MediaQuery) -> Result<usize>;
        query_video_durations(scope: &MediaQuery) -> Result<Vec<VideoDurationEntry>>;
        remove_media(media_ids: &[i64]) -> Result<()>;
        remove_media_in_folder(folder: &str) -> Result<Vec<i64>>;
        move_media(media_id: i64, stored_path: &str, folder: &str) -> Result<()>;
        rename_media(media_id: i64, stored_path: &str, file_name: &str) -> Result<()>;
        rename_folder(old_folder: &str, new_folder: &str) -> Result<usize>;
        get_folders() -> Result<Vec<FolderEntry>>;
        get_folder_order() -> Result<FolderOrderState>;
        save_folder_order(state: &FolderOrderState) -> Result<()>;
        get_rating_note() -> Result<String>;
        save_rating_note(note: &str) -> Result<()>;
        set_rating(media_ids: &[i64], rating: i32) -> Result<()>;
        get_tags() -> Result<Vec<Tag>>;
        create_tag(name: &str, group_id: Option<i64>) -> Result<Tag>;
        rename_tag(tag_id: i64, name: &str) -> Result<()>;
        delete_tag(tag_id: i64) -> Result<()>;
        get_tag_groups() -> Result<Vec<TagGroup>>;
        create_tag_group(name: &str) -> Result<TagGroup>;
        rename_tag_group(group_id: i64, name: &str) -> Result<()>;
        delete_tag_group(group_id: i64) -> Result<()>;
        set_tag_group(tag_id: i64, group_id: Option<i64>) -> Result<()>;
        get_all_media_tags() -> Result<HashMap<i64, Vec<Tag>>>;
        add_tag_to_media(media_ids: &[i64], tag_id: i64) -> Result<()>;
        remove_tag_from_media(media_ids: &[i64], tag_id: i64) -> Result<()>;
        get_metadata(media_id: i64) -> Result<Option<MediaMetadata>>;
        save_metadata(media_id: i64, metadata: &MediaMetadata) -> Result<()>;
        get_markers(media_id: i64) -> Result<Vec<MediaMarker>>;
        add_marker(media_id: i64, position_ms: i64, note: Option<&str>) -> Result<MediaMarker>;
        update_marker_note(marker_id: i64, note: Option<&str>) -> Result<()>;
        remove_marker(marker_id: i64) -> Result<()>;
    }
}

#[test]
fn move_mode_restores_files_when_the_batch_cannot_be_written() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);
    let failing = FailingAddStore {
        inner: Arc::clone(&store),
    };

    let source_root = workspace_path(&workspace, "来源");
    let first = create_file(&workspace, r"来源\a.jpg", b"image-a", None);
    let second = create_file(&workspace, r"来源\旅行\b.mp4", b"video-b", None);

    let result = import(
        &library,
        &failing,
        &ImportRequest {
            source_paths: vec![path_text(&source_root)],
            mode: ImportMode::Move,
            target_folder: None,
            recursive: true,
        },
        None,
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(result.imported_count, 0);
    assert_eq!(result.failed_count, 2);
    assert!(
        result
            .errors
            .iter()
            .all(|error| error.contains("写入资源库失败") && error.contains("文件已恢复原状")),
        "{:?}",
        result.errors
    );
    // 文件已移回原处，库内没有未登记的文件。
    assert_eq!(read_string(&first), "image-a");
    assert_eq!(read_string(&second), "video-b");
    assert!(media_files(&library).is_empty());
    assert!(query_all(store.as_ref()).is_empty());
}

#[test]
fn copy_mode_removes_the_copy_when_the_batch_cannot_be_written() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_test_store(&library);
    let failing = FailingAddStore {
        inner: Arc::clone(&store),
    };

    let source = create_file(&workspace, r"来源\a.jpg", b"image-a", None);

    let result = import(
        &library,
        &failing,
        &ImportRequest {
            source_paths: vec![path_text(&source)],
            mode: ImportMode::Copy,
            target_folder: None,
            recursive: true,
        },
        None,
        &CancelToken::new(),
    )
    .unwrap();

    assert_eq!(result.imported_count, 0);
    assert_eq!(result.failed_count, 1);
    // 源文件完好，库内不留副本。
    assert_eq!(read_string(&source), "image-a");
    assert!(media_files(&library).is_empty());
    assert!(query_all(store.as_ref()).is_empty());
}

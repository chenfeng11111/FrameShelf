//! 串行化测试：多线程并发调用写操作全部成功且结果一致。

use std::fs;
use std::sync::Arc;
use std::thread;

use crate::error::Error;
use crate::models::{
    FolderSortMode, MediaKind, MediaMetadata, MediaQuery, MediaSortField, SortDirection,
};
use crate::store::worker::Worker;
use crate::traits::LibraryBackend;

use super::{TestLibrary, date_timestamp, library_record_full};

#[test]
fn a_panicking_job_reports_the_panic_and_leaves_the_worker_usable() {
    let test = TestLibrary::new();
    fs::create_dir_all(test.library().data_directory()).unwrap();
    let worker = Worker::spawn(test.database_path()).unwrap();

    let panicked: crate::error::Result<()> = worker.run(|_| panic!("boom in job"));
    match panicked {
        Err(Error::Other(message)) => assert!(message.contains("boom in job"), "{message}"),
        other => panic!("expected Other(..), got {other:?}"),
    }

    let count: i64 = worker
        .run(|connection| {
            let count =
                connection.query_row("SELECT COUNT(*) FROM media;", [], |row| row.get(0))?;
            Ok(count)
        })
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn concurrent_writes_are_serialized_and_consistent() {
    let test = TestLibrary::new();
    let backend: Arc<dyn LibraryBackend> = Arc::new(test.open_store());

    let thread_count = 8usize;
    let media_per_thread = 20usize;
    let mut handles = Vec::new();

    for thread_index in 0..thread_count {
        let backend = Arc::clone(&backend);
        handles.push(thread::spawn(move || {
            let tag = backend
                .create_tag(&format!("标签{thread_index}"), None)
                .unwrap();

            for index in 0..media_per_thread {
                let file_name = format!("t{thread_index}_{index:02}.jpg");
                let stored_path = format!("并发\\{file_name}");
                let record = library_record_full(
                    &stored_path,
                    &file_name,
                    100 + index as i64,
                    &date_timestamp(2024, 1, 1),
                    "",
                    0,
                    MediaKind::Image,
                );

                let inserted = backend.add_media(&[record]).unwrap();
                assert_eq!(inserted.len(), 1);
                let id = inserted[0].id;

                backend
                    .set_rating(&[id], ((thread_index % 5) + 1) as i32)
                    .unwrap();
                backend.add_tag_to_media(&[id], tag.id).unwrap();
                backend
                    .add_marker(id, (index as i64) * 1_000, Some(&format!("标记{index}")))
                    .unwrap();
                backend
                    .save_metadata(
                        id,
                        &MediaMetadata {
                            width: Some(640),
                            height: Some(480),
                            ..Default::default()
                        },
                    )
                    .unwrap();
            }

            // 同名标签并发创建：只有一个成功，其余映射为 Invalid。
            match backend.create_tag("共享", None) {
                Ok(_) => 1,
                Err(Error::Invalid(message)) => {
                    assert_eq!(message, "标签“共享”已存在。");
                    0
                }
                Err(other) => panic!("unexpected error: {other:?}"),
            }
        }));
    }

    let shared_successes: usize = handles
        .into_iter()
        .map(|handle| handle.join().unwrap())
        .sum();
    assert_eq!(shared_successes, 1);

    let total = thread_count * media_per_thread;
    assert_eq!(backend.count_media(&MediaQuery::default()).unwrap(), total);

    let tags = backend.get_tags().unwrap();
    assert_eq!(tags.len(), thread_count + 1);
    for tag in &tags {
        if tag.name == "共享" {
            assert_eq!(tag.media_count, 0);
        } else {
            assert_eq!(tag.media_count, media_per_thread as i32);
        }
    }

    let all_media_tags = backend.get_all_media_tags().unwrap();
    assert_eq!(all_media_tags.len(), total);
    assert!(all_media_tags.values().all(|tags| tags.len() == 1));

    let all_media = backend
        .query_media(&MediaQuery {
            sort_field: MediaSortField::Rating,
            sort_direction: SortDirection::Ascending,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(all_media.len(), total);
    assert_eq!(
        all_media.iter().filter(|record| record.rating == 4).count(),
        media_per_thread
    );

    for record in &all_media {
        assert_eq!(backend.get_markers(record.id).unwrap().len(), 1);
        let metadata = backend.get_metadata(record.id).unwrap().unwrap();
        assert_eq!(metadata.width, Some(640));
        assert_eq!(metadata.height, Some(480));
    }

    assert_eq!(
        backend.get_folder_order().unwrap().mode,
        FolderSortMode::Name
    );
}

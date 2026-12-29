use super::*;

#[test]
fn measures_durations_that_were_never_read_and_stores_them() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_store(&library).unwrap();

    for name in ["a.mp4", "b.mp4"] {
        write_library_file(&library, name, name);
    }

    let inserted = store
        .add_media(&[
            library_video("a.mp4", "a.mp4"),
            library_video("b.mp4", "b.mp4"),
        ])
        .unwrap();

    let metadata = FakeReader::new(|_path: &Path| {
        Ok(Some(MediaMetadata {
            duration_ms: Some(42_000),
            ..Default::default()
        }))
    });
    let progress_values = Arc::new(Mutex::new(Vec::new()));
    let progress_sink = Arc::clone(&progress_values);
    let progress = move |value: DuplicateScanProgress| {
        progress_sink.lock().unwrap().push(value);
    };

    let result = scan(
        &library,
        store.as_ref(),
        &folder_scope("", false),
        &DuplicateScanOptions::default(),
        &NullThumbnails,
        &NullFingerprinter,
        &metadata,
        None,
        Some(&progress),
        &CancelToken::new(),
    )
    .unwrap();

    let group = result.groups.first().expect("应有一个分组");
    assert_eq!(result.groups.len(), 1);
    assert_eq!(group.items.len(), 2);
    assert_eq!(metadata.requested(), ["a.mp4", "b.mp4"]);
    assert_eq!(group.items[0].duration_ms, 42_000);
    assert_eq!(
        store
            .get_metadata(inserted[0].id)
            .unwrap()
            .unwrap()
            .duration_ms,
        Some(42_000)
    );

    let values = progress_values.lock().unwrap().clone();

    // 首先上报测量阶段，然后是缩略图处理阶段，最后切换到分组。
    assert_eq!(values[0].stage, DuplicateScanStage::MeasuringDurations);
    assert_eq!(
        *values
            .iter()
            .rev()
            .find(|value| { value.stage == DuplicateScanStage::MeasuringDurations })
            .unwrap(),
        DuplicateScanProgress::new(DuplicateScanStage::MeasuringDurations, 2, 2)
    );
    assert!(
        values
            .iter()
            .any(|value| value.stage == DuplicateScanStage::ComparingThumbnails)
    );
    assert_eq!(values.last().unwrap().stage, DuplicateScanStage::Grouping);

    // 这里没有缩略图服务能生成图像，因此画面保持未知。
    assert_eq!(result.fingerprint_missing_count, 2);
    assert_eq!(result.fingerprinted_count, 0);
}

#[test]
fn cancelling_stops_the_scan_and_keeps_measured_durations() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_store(&library).unwrap();

    for index in 0..3 {
        let name = format!("v{index}.mp4");
        write_library_file(&library, &name, &name);
    }

    let inserted = store
        .add_media(&[
            library_video("v0.mp4", "v0.mp4"),
            library_video("v1.mp4", "v1.mp4"),
            library_video("v2.mp4", "v2.mp4"),
        ])
        .unwrap();

    let ids: HashMap<String, i64> = inserted
        .iter()
        .map(|record| (record.file_name.clone(), record.id))
        .collect();

    let reader = Arc::new(BlockingReader::new());
    let cancel = CancelToken::new();

    let scan_library = library.clone();
    let scan_store: Arc<SqliteLibraryStore> = Arc::clone(&store);
    let scan_reader = Arc::clone(&reader);
    let scan_cancel = cancel.clone();
    let scope = folder_scope("", false);
    let options = DuplicateScanOptions::default();

    let handle = thread::spawn(move || {
        scan(
            &scan_library,
            scan_store.as_ref(),
            &scope,
            &options,
            &NullThumbnails,
            &NullFingerprinter,
            scan_reader.as_ref(),
            None,
            None,
            &scan_cancel,
        )
    });

    reader.wait_started();
    cancel.cancel();
    reader.release();

    let result = handle.join().unwrap();

    assert!(matches!(result, Err(Error::Cancelled)));
    // 取消前已经测量并写入的时长仍保留在资源库中。
    assert_eq!(
        store
            .get_metadata(ids["v0.mp4"])
            .unwrap()
            .unwrap()
            .duration_ms,
        Some(1_000)
    );
}

#[test]
fn reader_failure_does_not_interrupt_the_scan_and_leaves_the_file_pending() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_store(&library).unwrap();

    for name in ["a.mp4", "b.mp4", "broken.mp4"] {
        write_library_file(&library, name, name);
    }

    let inserted = store
        .add_media(&[
            library_video("a.mp4", "a.mp4"),
            library_video("b.mp4", "b.mp4"),
            library_video("broken.mp4", "broken.mp4"),
        ])
        .unwrap();

    let ids: HashMap<String, i64> = inserted
        .iter()
        .map(|record| (record.file_name.clone(), record.id))
        .collect();

    save_duration(store.as_ref(), ids["a.mp4"], 10_000);
    save_duration(store.as_ref(), ids["b.mp4"], 10_100);

    let metadata = FakeReader::new(|path: &Path| {
        if path.to_string_lossy().contains("broken.mp4") {
            Err(Error::Other("无法读取损坏的视频".to_string()))
        } else {
            Ok(None)
        }
    });

    let result = scan(
        &library,
        store.as_ref(),
        &folder_scope("", false),
        &DuplicateScanOptions::default(),
        &NullThumbnails,
        &NullFingerprinter,
        &metadata,
        None,
        None,
        &CancelToken::new(),
    )
    .unwrap();

    let group = result.groups.first().expect("应有一个分组");
    assert_eq!(result.groups.len(), 1);
    assert_eq!(file_names(group), ["a.mp4", "b.mp4"]);
    assert_eq!(result.video_count, 3);
    assert_eq!(result.compared_count, 2);
    assert_eq!(result.unreadable_count, 1);
    assert_eq!(result.missing_count, 0);
    assert_eq!(metadata.requested(), ["broken.mp4"]);
    // 读取器失败属于基础设施故障：不写空行，文件保持待处理，下次扫描会重试。
    assert!(store.get_metadata(ids["broken.mp4"]).unwrap().is_none());
}

#[test]
fn all_durations_are_measured_before_thumbnails_or_grouping() {
    let workspace = tempfile::tempdir().unwrap();
    let library = create_test_library(&workspace);
    let store = open_store(&library).unwrap();

    for name in ["a.mp4", "b.mp4"] {
        write_library_file(&library, name, name);
    }

    store
        .add_media(&[
            library_video("a.mp4", "a.mp4"),
            library_video("b.mp4", "b.mp4"),
        ])
        .unwrap();

    #[derive(Default)]
    struct Probe {
        progress: Mutex<Vec<DuplicateScanProgress>>,
        thumbnail_requests: Mutex<Vec<String>>,
        violations: Mutex<Vec<String>>,
    }

    let probe = Arc::new(Probe::default());

    let reader_probe = Arc::clone(&probe);
    let reader = FakeReader::new(move |path: &Path| {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();

        {
            let progress = reader_probe.progress.lock().unwrap();
            if progress
                .iter()
                .any(|value| value.stage != DuplicateScanStage::MeasuringDurations)
            {
                reader_probe
                    .violations
                    .lock()
                    .unwrap()
                    .push(format!("{name}: 采集期间出现其他阶段进度"));
            }
        }

        if !reader_probe.thumbnail_requests.lock().unwrap().is_empty() {
            reader_probe
                .violations
                .lock()
                .unwrap()
                .push(format!("{name}: 采集期间请求了缩略图"));
        }

        let duration_ms = if name == "a.mp4" { 10_000 } else { 10_100 };

        Ok(Some(MediaMetadata {
            duration_ms: Some(duration_ms),
            ..Default::default()
        }))
    });

    let provider_probe = Arc::clone(&probe);
    let thumbnails = FakeThumbnails::new(
        move |_library: &Library, record: &MediaRecord, _cancel: &CancelToken| {
            provider_probe
                .thumbnail_requests
                .lock()
                .unwrap()
                .push(record.file_name.clone());
            None
        },
    );

    let progress_probe = Arc::clone(&probe);
    let progress = move |value: DuplicateScanProgress| {
        progress_probe.progress.lock().unwrap().push(value);
    };

    let result = scan(
        &library,
        store.as_ref(),
        &folder_scope("", false),
        &DuplicateScanOptions::default(),
        &thumbnails,
        &NullFingerprinter,
        &reader,
        None,
        Some(&progress),
        &CancelToken::new(),
    )
    .unwrap();

    assert!(probe.violations.lock().unwrap().is_empty());

    let events = probe.progress.lock().unwrap().clone();
    assert_eq!(events[0].stage, DuplicateScanStage::MeasuringDurations);

    let last_measure = events
        .iter()
        .rposition(|value| value.stage == DuplicateScanStage::MeasuringDurations)
        .expect("应有测量阶段进度");
    assert_eq!(
        events[last_measure],
        DuplicateScanProgress::new(DuplicateScanStage::MeasuringDurations, 2, 2)
    );
    assert!(
        events[..last_measure]
            .iter()
            .all(|value| value.stage == DuplicateScanStage::MeasuringDurations)
    );
    assert!(
        events[last_measure + 1..]
            .iter()
            .all(|value| value.stage != DuplicateScanStage::MeasuringDurations)
    );
    assert!(
        events
            .iter()
            .any(|value| value.stage == DuplicateScanStage::ComparingThumbnails)
    );
    assert_eq!(events.last().unwrap().stage, DuplicateScanStage::Grouping);

    let requested = probe.thumbnail_requests.lock().unwrap().clone();
    assert_eq!(requested, ["a.mp4", "b.mp4"]);
    assert_eq!(result.video_count, 2);
    assert_eq!(result.compared_count, 2);
}

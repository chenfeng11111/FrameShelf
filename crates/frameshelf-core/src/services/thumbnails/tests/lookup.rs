use super::*;

// ---- ThumbnailService 测试（移植自 ThumbnailServiceTests.cs 并补充） ----

#[test]
fn fresh_cache_entry_is_returned_without_calling_a_generator() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let record = create_record(11, "a.jpg", MediaKind::Image);
    let media_path = create_media_file(&library, &record);
    set_modified(&media_path, now_minus(Duration::from_secs(5 * 60)));

    let thumbnail = thumbnail_path(&library, &record);
    fs::create_dir_all(thumbnail.parent().unwrap()).unwrap();
    fs::write(&thumbnail, FAKE_JPEG).unwrap();

    let generator = Arc::new(FakeGenerator::new("shell"));
    let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

    let result = service
        .get_thumbnail(&library, &record, &CancelToken::new())
        .unwrap();

    assert_eq!(Some(thumbnail), result);
    assert_eq!(0, generator.calls());
}

#[test]
fn stale_cache_entry_is_regenerated_after_the_media_file_changed() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let record = create_record(12, "a.jpg", MediaKind::Image);
    let media_path = create_media_file(&library, &record);

    let thumbnail = thumbnail_path(&library, &record);
    fs::create_dir_all(thumbnail.parent().unwrap()).unwrap();
    fs::write(&thumbnail, FAKE_JPEG).unwrap();

    set_modified(&thumbnail, now_minus(Duration::from_secs(10 * 60)));

    // 缩略图生成之后，媒体文件又被修改过。
    set_modified(&media_path, now_minus(Duration::from_secs(60)));

    let generator = Arc::new(FakeGenerator::new("shell"));
    let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

    let result = service
        .get_thumbnail(&library, &record, &CancelToken::new())
        .unwrap();

    assert_eq!(1, generator.calls());
    assert_eq!(Some(thumbnail.clone()), result);
    assert!(thumbnail.exists());
}

#[test]
fn cache_limit_deletes_the_least_recently_used_thumbnails() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let thumbnails = library.thumbnail_directory();
    fs::create_dir_all(&thumbnails).unwrap();

    for (name, hours_ago) in [("1.jpg", 3.0), ("2.jpg", 2.0), ("3.jpg", 1.0)] {
        create_entry(&thumbnails, name, 100, hours_ago);
    }

    let record = create_record(4, "a.jpg", MediaKind::Image);
    create_media_file(&library, &record);

    let generator = Arc::new(FakeGenerator::new("shell").with_payload_size(100));
    let service = service_with(vec![Arc::clone(&generator)], &playback(), 250);

    let result = service
        .get_thumbnail(&library, &record, &CancelToken::new())
        .unwrap();

    // 400 字节的缓存超出了 250 字节的上限：最旧的两个条目被删除，而刚刚生成的
    // 缩略图和最近使用过的那个则保留。
    assert!(result.is_some());
    assert!(result.unwrap().exists());
    assert!(!thumbnails.join("1.jpg").exists());
    assert!(!thumbnails.join("2.jpg").exists());
    assert!(thumbnails.join("3.jpg").exists());
}

#[test]
fn existing_cache_is_trimmed_when_the_library_is_opened() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let thumbnails = library.thumbnail_directory();
    fs::create_dir_all(&thumbnails).unwrap();

    for (name, hours_ago) in [("1.jpg", 3.0), ("2.jpg", 2.0)] {
        create_entry(&thumbnails, name, 100, hours_ago);
    }

    let generator = Arc::new(FakeGenerator::new("shell"));
    let service = service_with(vec![Arc::clone(&generator)], &playback(), 150);

    service
        .ensure_cache_within_limit(&library, &CancelToken::new())
        .unwrap();

    assert!(!thumbnails.join("1.jpg").exists());
    assert!(thumbnails.join("2.jpg").exists());
    assert_eq!(0, generator.calls());
}

#[test]
fn cache_limit_of_zero_keeps_every_thumbnail() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let thumbnails = library.thumbnail_directory();
    fs::create_dir_all(&thumbnails).unwrap();

    let cached = create_entry(&thumbnails, "1.jpg", 100, 2.0);

    let record = create_record(2, "a.jpg", MediaKind::Image);
    create_media_file(&library, &record);

    let generator = Arc::new(FakeGenerator::new("shell").with_payload_size(100));
    let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

    let result = service
        .get_thumbnail(&library, &record, &CancelToken::new())
        .unwrap();

    assert!(result.is_some());
    assert!(result.unwrap().exists());
    assert!(cached.exists());
}

#[test]
fn missing_media_file_returns_none() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let record = create_record(15, "missing.jpg", MediaKind::Image);

    let generator = Arc::new(FakeGenerator::new("shell"));
    let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

    let result = service
        .get_thumbnail(&library, &record, &CancelToken::new())
        .unwrap();

    assert_eq!(None, result);
    assert_eq!(0, generator.calls());
}

#[test]
fn a_freshly_returned_thumbnail_survives_an_immediate_trim() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let record = create_record(32, "a.jpg", MediaKind::Image);
    create_media_file(&library, &record);

    let generator = Arc::new(FakeGenerator::new("shell"));
    let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

    // 第一次生成并返回；第二次命中缓存。
    let first = service
        .get_thumbnail(&library, &record, &CancelToken::new())
        .unwrap()
        .unwrap();
    let second = service
        .get_thumbnail(&library, &record, &CancelToken::new())
        .unwrap()
        .unwrap();
    assert_eq!(first, second);

    // 命中后立即把缓存清理到极小的上限：刚返回的缩略图必须保留。
    let deleted = service
        .cache()
        .trim(&library.thumbnail_directory(), 1, &CancelToken::new())
        .unwrap();
    assert_eq!(0, deleted);
    assert!(second.is_file());
}

// 旧缩略图被独占打开时无法被替换：不能把已经过期的旧图交给调用方。
#[cfg(windows)]
#[test]
fn a_stale_thumbnail_that_cannot_be_replaced_is_not_returned() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let record = create_record(31, "a.jpg", MediaKind::Image);
    let media_path = create_media_file(&library, &record);

    let stale = thumbnail_path(&library, &record);
    fs::create_dir_all(stale.parent().unwrap()).unwrap();
    fs::write(&stale, FAKE_JPEG).unwrap();
    // 媒体文件比缩略图新：缓存已过期，必须重新生成。
    set_modified(&stale, now_minus(Duration::from_secs(3600)));
    set_modified(&media_path, SystemTime::now());
    let handle = hold_file_open(&stale);

    let generator = Arc::new(FakeGenerator::new("shell"));
    let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

    let result = service
        .get_thumbnail(&library, &record, &CancelToken::new())
        .unwrap();

    assert_eq!(None, result);
    assert_eq!(1, generator.calls());
    assert_no_temporary_files(&library.thumbnail_directory());

    drop(handle);
}

#[test]
fn cache_hit_updates_access_time_in_the_background() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let record = create_record(40, "a.jpg", MediaKind::Image);
    let media_path = create_media_file(&library, &record);
    set_modified(&media_path, now_minus(Duration::from_secs(5 * 60)));

    let thumbnail = thumbnail_path(&library, &record);
    fs::create_dir_all(thumbnail.parent().unwrap()).unwrap();
    fs::write(&thumbnail, FAKE_JPEG).unwrap();
    set_accessed(&thumbnail, now_minus(Duration::from_secs(5 * 3600)));

    let generator = Arc::new(FakeGenerator::new("shell"));
    let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

    let result = service
        .get_thumbnail(&library, &record, &CancelToken::new())
        .unwrap();

    assert_eq!(Some(thumbnail.clone()), result);
    assert_eq!(0, generator.calls());
    assert!(wait_until(Duration::from_secs(2), || {
        current_access_is_recent(&thumbnail, Duration::from_secs(60))
    }));
}

#[test]
fn cache_hit_checks_the_cache_limit_in_the_background() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let thumbnails = library.thumbnail_directory();
    fs::create_dir_all(&thumbnails).unwrap();

    let oldest = create_entry(&thumbnails, "1.jpg", 100, 3.0);
    let middle = create_entry(&thumbnails, "2.jpg", 100, 2.0);

    let record = create_record(41, "a.jpg", MediaKind::Image);
    let media_path = create_media_file(&library, &record);
    set_modified(&media_path, now_minus(Duration::from_secs(5 * 60)));

    let thumbnail = thumbnail_path(&library, &record);
    fs::write(&thumbnail, vec![0u8; 100]).unwrap();
    set_accessed(&thumbnail, now_minus(Duration::from_secs(5 * 60)));

    let generator = Arc::new(FakeGenerator::new("shell"));
    let service = service_with(vec![Arc::clone(&generator)], &playback(), 150);

    let result = service
        .get_thumbnail(&library, &record, &CancelToken::new())
        .unwrap();

    assert_eq!(Some(thumbnail.clone()), result);
    assert_eq!(0, generator.calls());
    assert!(wait_until(Duration::from_secs(2), || {
        !oldest.exists() && !middle.exists()
    }));
    assert!(thumbnail.exists());
}

#[test]
fn thumbnails_provider_returns_path_or_none() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let record = create_record(42, "a.jpg", MediaKind::Image);
    create_media_file(&library, &record);

    let generator = Arc::new(FakeGenerator::new("shell"));
    let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

    let provided =
        ThumbnailProvider::thumbnail_path(&service, &library, &record, &CancelToken::new());
    assert_eq!(Some(thumbnail_path(&library, &record)), provided);

    let missing = create_record(43, "missing.jpg", MediaKind::Image);
    let provided =
        ThumbnailProvider::thumbnail_path(&service, &library, &missing, &CancelToken::new());
    assert_eq!(None, provided);
}

#[test]
fn custom_cover_is_preferred_and_never_removed_by_thumbnail_cache_limit() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let record = create_record(45, "a.jpg", MediaKind::Image);
    create_media_file(&library, &record);

    let source = workspace.path().join("custom-cover-source.jpg");
    fs::write(&source, b"custom cover bytes").unwrap();
    let cover = covers::save_cover(&library, record.id, &source).unwrap();

    let thumbnails = library.thumbnail_directory();
    fs::create_dir_all(&thumbnails).unwrap();
    let cached = create_entry(&thumbnails, "1.jpg", 200, 5.0);
    set_accessed(&cached, now_minus(Duration::from_secs(5 * 60)));

    let generator = Arc::new(FakeGenerator::new("shell"));
    let service = service_with(vec![Arc::clone(&generator)], &playback(), 50);

    let result = service
        .get_thumbnail(&library, &record, &CancelToken::new())
        .unwrap();
    assert_eq!(Some(cover.clone()), result);
    assert_eq!(0, generator.calls());
    assert_eq!(fs::read(&cover).unwrap(), b"custom cover bytes");

    service
        .ensure_cache_within_limit(&library, &CancelToken::new())
        .unwrap();
    assert!(!cached.exists(), "缩略图缓存仍按上限回收");
    assert!(cover.is_file(), "自定义封面不应被缓存回收删除");
}

#[test]
fn custom_cover_is_returned_even_when_original_media_is_missing() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let record = create_record(46, "missing.mp4", MediaKind::Video);

    let source = workspace.path().join("cover.jpg");
    fs::write(&source, b"cover").unwrap();
    let cover = covers::save_cover(&library, record.id, &source).unwrap();

    let generator = Arc::new(FakeGenerator::new("libmpv"));
    let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);
    let result = service
        .get_thumbnail(&library, &record, &CancelToken::new())
        .unwrap();

    assert_eq!(Some(cover), result);
    assert_eq!(0, generator.calls());
}

#[test]
fn provider_captures_cover_frame_at_requested_position() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let record = create_record(47, "clip.mp4", MediaKind::Video);
    create_media_file(&library, &record);

    let video = Arc::new(FakeGenerator::new("libmpv"));
    let shell = Arc::new(FakeGenerator::new("shell"));
    let image = Arc::new(FakeGenerator::new("skia"));
    let service = typed_service(&shell, &video, &image, &playback(), 0);
    let destination = workspace.path().join("capture.jpg");

    let captured = service
        .capture_cover_frame(&library, &record, 2345, &destination, &CancelToken::new())
        .unwrap();

    assert!(captured);
    assert_eq!(video.capture_positions(), vec![2345]);
    assert_eq!(fs::read(&destination).unwrap(), FAKE_JPEG);
}

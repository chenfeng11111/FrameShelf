use super::*;

#[test]
fn generated_thumbnail_contains_the_generators_jpeg_bytes() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let record = create_record(13, "a.jpg", MediaKind::Image);
    create_media_file(&library, &record);

    let payload = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x11, 0x22, 0xFF, 0xD9];
    let generator = Arc::new(FakeGenerator::new("shell").with_payload(payload.clone()));
    let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

    let result = service
        .get_thumbnail(&library, &record, &CancelToken::new())
        .unwrap();

    let thumbnail = thumbnail_path(&library, &record);
    assert_eq!(Some(thumbnail.clone()), result);

    let bytes = fs::read(&thumbnail).unwrap();
    assert!(bytes.len() > 4);
    assert_eq!(0xFF, bytes[0]);
    assert_eq!(0xD8, bytes[1]);
    assert_eq!(payload, bytes);
}

#[test]
fn failing_generator_returns_none_and_leaves_no_temporary_files() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let record = create_record(14, "a.jpg", MediaKind::Image);
    create_media_file(&library, &record);

    let shell = Arc::new(FakeGenerator::failing("shell"));
    let fallback = Arc::new(FakeGenerator::failing("fallback"));
    let service = service_with(
        vec![Arc::clone(&shell), Arc::clone(&fallback)],
        &playback(),
        0,
    );

    let result = service
        .get_thumbnail(&library, &record, &CancelToken::new())
        .unwrap();

    assert_eq!(None, result);

    // 先询问 Shell，之后才运行备用生成器。
    assert_eq!(1, shell.calls());
    assert_eq!(1, fallback.calls());
    assert_eq!(0, count_entries(&library.thumbnail_directory()));
}

#[test]
fn ordered_generators_are_tried_in_injected_order_and_first_success_wins() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let log = Arc::new(Mutex::new(Vec::new()));

    let first = Arc::new(FakeGenerator::new("shell").with_log(Arc::clone(&log)));
    let second = Arc::new(FakeGenerator::new("libmpv").with_log(Arc::clone(&log)));
    let service = service_with(
        vec![Arc::clone(&first), Arc::clone(&second)],
        &playback(),
        0,
    );

    let record = create_record(30, "a.jpg", MediaKind::Image);
    create_media_file(&library, &record);

    let result = service
        .get_thumbnail(&library, &record, &CancelToken::new())
        .unwrap();

    assert!(result.is_some());
    assert_eq!(1, first.calls());
    assert_eq!(0, second.calls());
    assert_eq!(vec!["shell".to_string()], *log.lock().unwrap());

    // Shell 失败时回退到下一个注入的生成器。
    let shell = Arc::new(FakeGenerator::failing("shell").with_log(Arc::clone(&log)));
    let fallback = Arc::new(FakeGenerator::new("libmpv").with_log(Arc::clone(&log)));
    let service = service_with(
        vec![Arc::clone(&shell), Arc::clone(&fallback)],
        &playback(),
        0,
    );
    let record = create_record(31, "b.jpg", MediaKind::Image);
    create_media_file(&library, &record);

    let result = service
        .get_thumbnail(&library, &record, &CancelToken::new())
        .unwrap();

    assert!(result.is_some());
    assert_eq!(1, shell.calls());
    assert_eq!(1, fallback.calls());
    assert_eq!(
        vec![
            "shell".to_string(),
            "shell".to_string(),
            "libmpv".to_string()
        ],
        *log.lock().unwrap()
    );
}

#[test]
fn kind_generators_match_legacy_pipeline_for_images_and_videos() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let log = Arc::new(Mutex::new(Vec::new()));

    let shell = Arc::new(FakeGenerator::failing("shell").with_log(Arc::clone(&log)));
    let video = Arc::new(FakeGenerator::new("libmpv").with_log(Arc::clone(&log)));
    let image = Arc::new(FakeGenerator::new("skia").with_log(Arc::clone(&log)));
    let coordinator = playback();
    let service = typed_service(&shell, &video, &image, &coordinator, 0);

    let image_record = create_record(32, "a.jpg", MediaKind::Image);
    create_media_file(&library, &image_record);

    let result = service
        .get_thumbnail(&library, &image_record, &CancelToken::new())
        .unwrap();

    assert!(result.is_some());
    assert_eq!(1, shell.calls());
    assert_eq!(0, video.calls());
    assert_eq!(1, image.calls());
    assert_eq!(
        vec!["shell".to_string(), "skia".to_string()],
        *log.lock().unwrap()
    );

    log.lock().unwrap().clear();

    let video_record = create_record(33, "b.mp4", MediaKind::Video);
    create_media_file(&library, &video_record);

    let result = service
        .get_thumbnail(&library, &video_record, &CancelToken::new())
        .unwrap();

    assert!(result.is_some());
    assert_eq!(2, shell.calls());
    assert_eq!(1, video.calls());
    assert_eq!(1, image.calls());
    assert_eq!(
        vec!["shell".to_string(), "libmpv".to_string()],
        *log.lock().unwrap()
    );

    // Shell 成功时不会运行任何备用生成器。
    log.lock().unwrap().clear();
    let shell = Arc::new(FakeGenerator::new("shell").with_log(Arc::clone(&log)));
    let video = Arc::new(FakeGenerator::new("libmpv"));
    let image = Arc::new(FakeGenerator::new("skia"));
    let service = typed_service(&shell, &video, &image, &coordinator, 0);
    let image_record = create_record(34, "c.jpg", MediaKind::Image);
    create_media_file(&library, &image_record);

    let result = service
        .get_thumbnail(&library, &image_record, &CancelToken::new())
        .unwrap();

    assert!(result.is_some());
    assert_eq!(1, shell.calls());
    assert_eq!(0, video.calls());
    assert_eq!(0, image.calls());
    assert_eq!(vec!["shell".to_string()], *log.lock().unwrap());
}

#[test]
fn generator_error_is_treated_as_failure_without_falling_back() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let record = create_record(35, "a.jpg", MediaKind::Image);
    create_media_file(&library, &record);

    let shell = Arc::new(FakeGenerator::new("shell").with_behavior(FakeBehavior::Error));
    let video = Arc::new(FakeGenerator::new("libmpv"));
    let image = Arc::new(FakeGenerator::new("skia"));
    let service = typed_service(&shell, &video, &image, &playback(), 0);

    let result = service
        .get_thumbnail(&library, &record, &CancelToken::new())
        .unwrap();

    assert_eq!(None, result);
    assert_eq!(1, shell.calls());
    assert_eq!(0, video.calls());
    assert_eq!(0, image.calls());
    assert_eq!(0, count_entries(&library.thumbnail_directory()));
}

#[test]
fn temporary_file_replaces_existing_thumbnail_atomically() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let record = create_record(36, "a.jpg", MediaKind::Image);
    let media_path = create_media_file(&library, &record);

    let thumbnail = thumbnail_path(&library, &record);
    fs::create_dir_all(thumbnail.parent().unwrap()).unwrap();
    fs::write(&thumbnail, b"old thumbnail bytes").unwrap();
    set_modified(&thumbnail, now_minus(Duration::from_secs(10 * 60)));
    set_modified(&media_path, now_minus(Duration::from_secs(60)));

    // 生成器被调用时，最终文件仍应是旧的完整内容（服务只把临时路径交给生成器）。
    let final_for_probe = thumbnail.clone();
    let probe = Arc::new(move |_request: &ThumbnailRequest| {
        assert_eq!(
            b"old thumbnail bytes".as_slice(),
            fs::read(&final_for_probe).unwrap().as_slice(),
            "改名完成前最终缩略图不应被改写"
        );
    });
    let generator = Arc::new(FakeGenerator::new("shell").with_probe(probe));
    let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

    let result = service
        .get_thumbnail(&library, &record, &CancelToken::new())
        .unwrap();

    assert_eq!(Some(thumbnail.clone()), result);
    assert_eq!(FAKE_JPEG, fs::read(&thumbnail).unwrap().as_slice());
    assert_no_temporary_files(&library.thumbnail_directory());

    let request = generator.requests().remove(0);
    assert_eq!(media_path, request.source_path);
    assert!(
        request
            .destination_path
            .starts_with(library.thumbnail_directory())
    );

    let temp_name = request
        .destination_path
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let prefix = format!("{}.", record.id);
    assert!(temp_name.starts_with(&prefix), "临时文件名：{temp_name}");
    assert!(temp_name.ends_with(".tmp"), "临时文件名：{temp_name}");
    let token = &temp_name[prefix.len()..temp_name.len() - 4];
    assert_eq!(32, token.len(), "临时文件名：{temp_name}");
    assert!(
        token
            .chars()
            .all(|character| character.is_ascii_digit() || ('a'..='f').contains(&character)),
        "GUID N 格式应为 32 位小写十六进制：{temp_name}"
    );
}

#[test]
fn generator_failure_after_write_cleans_up_temp_and_keeps_existing_thumbnail() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let record = create_record(37, "a.jpg", MediaKind::Image);
    create_media_file(&library, &record);

    let thumbnail = thumbnail_path(&library, &record);
    fs::create_dir_all(thumbnail.parent().unwrap()).unwrap();
    fs::write(&thumbnail, b"existing").unwrap();
    set_modified(&thumbnail, now_minus(Duration::from_secs(10 * 60)));

    let generator =
        Arc::new(FakeGenerator::new("shell").with_behavior(FakeBehavior::ErrorAfterWrite));
    let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

    let result = service
        .get_thumbnail(&library, &record, &CancelToken::new())
        .unwrap();

    assert_eq!(None, result);
    assert_eq!(
        b"existing".as_slice(),
        fs::read(&thumbnail).unwrap().as_slice()
    );
    assert_no_temporary_files(&library.thumbnail_directory());
}

#[test]
fn thumbnail_request_carries_kind_and_source() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let record = create_record(38, "clip.mp4", MediaKind::Video);
    let media_path = create_media_file(&library, &record);

    let generator = Arc::new(FakeGenerator::new("shell"));
    let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

    let result = service
        .get_thumbnail(&library, &record, &CancelToken::new())
        .unwrap();

    assert!(result.is_some());
    let requests = generator.requests();
    assert_eq!(1, requests.len());
    let request = &requests[0];
    assert_eq!(media_path, request.source_path);
    assert_eq!(MediaKind::Video, request.kind);

    let record = create_record(39, "other.mp4", MediaKind::Video);
    let other_media_path = create_media_file(&library, &record);
    service
        .get_thumbnail(&library, &record, &CancelToken::new())
        .unwrap();

    let requests = generator.requests();
    assert_eq!(2, requests.len());
    assert_eq!(other_media_path, requests[1].source_path);
    assert_eq!(MediaKind::Video, requests[1].kind);
}

#[test]
fn null_thumbnail_generator_pipeline_returns_none() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let record = create_record(44, "a.jpg", MediaKind::Image);
    create_media_file(&library, &record);

    let service = ThumbnailService::new(vec![Arc::new(NullThumbnailGenerator)], playback(), 0);

    let result = service
        .get_thumbnail(&library, &record, &CancelToken::new())
        .unwrap();

    assert_eq!(None, result);
    assert_eq!(0, count_entries(&library.thumbnail_directory()));
}

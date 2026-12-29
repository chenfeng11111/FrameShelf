use super::*;

#[test]
fn cancelled_request_propagates_the_cancellation() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let record = create_record(18, "a.jpg", MediaKind::Image);
    create_media_file(&library, &record);

    let generator = Arc::new(FakeGenerator::new("shell").with_delay(Duration::from_secs(30)));
    let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);
    let cancel = CancelToken::new();

    thread::scope(|scope| {
        let pending = scope.spawn(|| service.get_thumbnail(&library, &record, &cancel));

        assert!(wait_until(Duration::from_secs(2), || generator.calls() == 1));
        cancel.cancel();

        let result = pending.join().unwrap();
        assert!(matches!(result, Err(Error::Cancelled)));
    });

    assert_eq!(0, count_entries(&library.thumbnail_directory()));
}

#[test]
fn cancellation_before_request_returns_cancelled_without_generating() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let record = create_record(19, "a.jpg", MediaKind::Image);
    create_media_file(&library, &record);

    let generator = Arc::new(FakeGenerator::new("shell"));
    let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);
    let cancel = CancelToken::new();
    cancel.cancel();

    let result = service.get_thumbnail(&library, &record, &cancel);

    assert!(matches!(result, Err(Error::Cancelled)));
    assert_eq!(0, generator.calls());
    assert!(!library.thumbnail_directory().exists());
}

#[test]
fn cancellation_while_waiting_for_playback_returns_cancelled() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let record = create_record(20, "a.jpg", MediaKind::Image);
    let media_path = create_media_file(&library, &record);

    let coordinator = playback();
    let generator = Arc::new(FakeGenerator::new("shell"));
    let service = service_with(vec![Arc::clone(&generator)], &coordinator, 0);
    let media_path_text = media_path.to_string_lossy().into_owned();
    let lease = coordinator.begin_playback(&media_path_text).unwrap();
    let cancel = CancelToken::new();

    thread::scope(|scope| {
        let pending = scope.spawn(|| service.get_thumbnail(&library, &record, &cancel));

        thread::sleep(Duration::from_millis(100));
        cancel.cancel();

        let result = pending.join().unwrap();
        assert!(matches!(result, Err(Error::Cancelled)));
    });

    assert_eq!(0, generator.calls());
    assert!(!library.thumbnail_directory().exists());
    drop(lease);
}

#[test]
fn cancellation_after_generator_wrote_temp_file_cleans_it_up() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let record = create_record(25, "a.jpg", MediaKind::Image);
    create_media_file(&library, &record);

    let generator =
        Arc::new(FakeGenerator::new("shell").with_behavior(FakeBehavior::CancelAfterWrite));
    let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

    let result = service.get_thumbnail(&library, &record, &CancelToken::new());

    assert!(matches!(result, Err(Error::Cancelled)));
    assert!(!thumbnail_path(&library, &record).exists());
    assert_eq!(0, count_entries(&library.thumbnail_directory()));
}

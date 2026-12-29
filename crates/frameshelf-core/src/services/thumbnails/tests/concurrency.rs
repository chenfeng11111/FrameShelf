use super::*;

#[test]
fn concurrent_requests_for_the_same_record_generate_only_one_thumbnail() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let record = create_record(16, "a.jpg", MediaKind::Image);
    create_media_file(&library, &record);

    let generator = Arc::new(FakeGenerator::new("shell").with_delay(Duration::from_millis(300)));
    let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);
    let cancel = CancelToken::new();

    let results: Vec<_> = thread::scope(|scope| {
        let handles: Vec<_> = (0..3)
            .map(|_| scope.spawn(|| service.get_thumbnail(&library, &record, &cancel)))
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect()
    });

    assert_eq!(1, generator.calls());
    let expected = Some(thumbnail_path(&library, &record));
    for result in results {
        assert_eq!(expected, result.unwrap());
    }
    assert_no_temporary_files(&library.thumbnail_directory());
}

#[test]
fn waiting_request_retries_when_the_shared_leader_is_cancelled() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let record = create_record(25, "a.jpg", MediaKind::Image);
    create_media_file(&library, &record);

    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let release_rx = Mutex::new(release_rx);
    let started_tx = Mutex::new(Some(started_tx));
    let probe_calls = Arc::new(AtomicUsize::new(0));
    let probe_calls_for_probe = Arc::clone(&probe_calls);
    let probe: Probe = Arc::new(move |_request: &ThumbnailRequest| {
        if probe_calls_for_probe.fetch_add(1, Ordering::SeqCst) == 0 {
            started_tx.lock().unwrap().take().unwrap().send(()).unwrap();
            release_rx.lock().unwrap().recv().unwrap();
        }
    });
    let generator = Arc::new(FakeGenerator::new("shell").with_probe(probe));
    let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);

    let leader_cancel = CancelToken::new();
    let waiter_cancel = CancelToken::new();

    thread::scope(|scope| {
        let leader = scope.spawn(|| service.get_thumbnail(&library, &record, &leader_cancel));
        started_rx.recv().unwrap();

        let waiter = scope.spawn(|| service.get_thumbnail(&library, &record, &waiter_cancel));
        // Let the waiter observe the in-flight leader and block on it.
        thread::sleep(Duration::from_millis(100));

        leader_cancel.cancel();
        release_tx.send(()).unwrap();

        assert!(matches!(leader.join().unwrap(), Err(Error::Cancelled)));
        let result = waiter.join().unwrap();
        assert_eq!(Some(thumbnail_path(&library, &record)), result.unwrap());
    });

    assert_eq!(2, generator.calls());
    assert!(thumbnail_path(&library, &record).is_file());
    assert_no_temporary_files(&library.thumbnail_directory());
}

#[test]
fn generation_concurrency_is_bounded() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let first = create_record(21, "a.jpg", MediaKind::Image);
    let second = create_record(22, "b.jpg", MediaKind::Image);
    let third = create_record(25, "c.jpg", MediaKind::Image);
    create_media_file(&library, &first);
    create_media_file(&library, &second);
    create_media_file(&library, &third);

    let generator = Arc::new(FakeGenerator::new("shell").with_delay(Duration::from_millis(150)));
    let service = service_with(vec![Arc::clone(&generator)], &playback(), 0);
    let cancel = CancelToken::new();

    let results: Vec<_> = thread::scope(|scope| {
        let handles = [
            scope.spawn(|| service.get_thumbnail(&library, &first, &cancel)),
            scope.spawn(|| service.get_thumbnail(&library, &second, &cancel)),
            scope.spawn(|| service.get_thumbnail(&library, &third, &cancel)),
        ];
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect()
    });

    for result in results {
        assert!(result.unwrap().is_some());
    }
    assert_eq!(3, generator.calls());
    let max = generator.max_concurrency();
    assert!(
        (1..=GENERATION_CONCURRENCY).contains(&max),
        "unexpected generation concurrency: {max}"
    );
}

#[test]
fn generation_of_the_playing_file_waits_until_playback_ends() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let record = create_record(23, "a.jpg", MediaKind::Image);
    let media_path = create_media_file(&library, &record);

    let coordinator = playback();
    let generator = Arc::new(FakeGenerator::new("shell"));
    let service = service_with(vec![Arc::clone(&generator)], &coordinator, 0);
    let cancel = CancelToken::new();

    let media_path_text = media_path.to_string_lossy().into_owned();
    let lease = coordinator.begin_playback(&media_path_text).unwrap();

    thread::scope(|scope| {
        let pending = scope.spawn(|| service.get_thumbnail(&library, &record, &cancel));

        thread::sleep(Duration::from_millis(150));

        assert_eq!(0, generator.calls());
        assert!(!pending.is_finished());

        drop(lease);

        let result = pending.join().unwrap().unwrap();
        assert!(result.is_some());
        assert_eq!(1, generator.calls());
    });
}

#[test]
fn generation_waits_again_if_playback_starts_while_waiting_for_gate() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let record = create_record(24, "a.jpg", MediaKind::Image);
    let media_path = create_media_file(&library, &record);

    let coordinator = playback();
    let generator = Arc::new(FakeGenerator::new("shell"));
    let service = Arc::new(service_with(vec![Arc::clone(&generator)], &coordinator, 0));
    let cancel = CancelToken::new();

    // 先手动占住全部生成许可，模拟其它缩略图正在生成。
    let gate_guards: Vec<_> = (0..GENERATION_CONCURRENCY)
        .map(|_| service.generation_gate.acquire(&cancel).unwrap())
        .collect();
    let pending = {
        let service = Arc::clone(&service);
        let library = library.clone();
        let record = record.clone();
        let cancel = cancel.clone();
        thread::spawn(move || service.get_thumbnail(&library, &record, &cancel))
    };

    // 给等待方足够时间通过播放检查并阻塞在生成许可上。
    thread::sleep(Duration::from_millis(200));
    assert_eq!(0, generator.calls());

    // 在等待许可期间开始播放：取得许可后应先复查播放状态并重新等待。
    let media_path_text = media_path.to_string_lossy().into_owned();
    let lease = coordinator.begin_playback(&media_path_text).unwrap();
    drop(gate_guards);

    thread::sleep(Duration::from_millis(200));
    assert_eq!(0, generator.calls());
    assert!(!pending.is_finished());

    drop(lease);

    let result = pending.join().unwrap().unwrap();
    assert_eq!(Some(thumbnail_path(&library, &record)), result);
    assert_eq!(1, generator.calls());
}

#[test]
fn leader_panic_does_not_leave_the_record_pending_forever() {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let record = create_record(99, "a.jpg", MediaKind::Image);
    create_media_file(&library, &record);

    let panicking =
        Arc::new(FakeGenerator::new("panicking").with_behavior(FakeBehavior::PanicOnce));
    let working = Arc::new(FakeGenerator::new("working"));
    let service = Arc::new(service_with(
        vec![Arc::clone(&panicking), Arc::clone(&working)],
        &playback(),
        0,
    ));
    let cancel = CancelToken::new();

    // 第一次请求：leader 在生成器中 panic。
    let panicked = catch_unwind(AssertUnwindSafe(|| {
        service.get_thumbnail(&library, &record, &cancel)
    }));
    assert!(panicked.is_err(), "第一次请求应以 panic 结束");
    assert!(
        lock(&service.in_flight).is_empty(),
        "panic 后共享条目必须被移除"
    );

    // 第二次请求：条目没有被卡在 Pending，可以正常生成。
    let result = service.get_thumbnail(&library, &record, &cancel).unwrap();
    assert_eq!(Some(thumbnail_path(&library, &record)), result);
    assert_eq!(1, working.calls());
}

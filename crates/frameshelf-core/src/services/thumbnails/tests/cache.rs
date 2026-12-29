use super::*;

// ---- ThumbnailCache 测试（移植自 ThumbnailCacheTests.cs 并补充） ----

#[test]
fn cache_trim_deletes_the_least_recently_used_thumbnails_first() {
    let workspace = tempdir().unwrap();
    let cache = ThumbnailCache::new();

    let oldest = create_entry(workspace.path(), "1.jpg", 100, 3.0);
    let middle = create_entry(workspace.path(), "2.jpg", 100, 2.0);
    let newest = create_entry(workspace.path(), "3.jpg", 100, 1.0);

    let deleted = cache
        .trim(workspace.path(), 150, &CancelToken::new())
        .unwrap();

    assert_eq!(2, deleted);
    assert!(!oldest.exists());
    assert!(!middle.exists());
    assert!(newest.exists());
}

#[test]
fn cache_trim_keeps_the_cache_when_it_fits_the_limit() {
    let workspace = tempdir().unwrap();
    let cache = ThumbnailCache::new();

    create_entry(workspace.path(), "1.jpg", 100, 2.0);
    create_entry(workspace.path(), "2.jpg", 100, 1.0);

    let deleted = cache
        .trim(workspace.path(), 200, &CancelToken::new())
        .unwrap();

    assert_eq!(0, deleted);
    assert_eq!(2, count_jpg_entries(workspace.path()));
}

#[test]
fn cache_trim_leaves_room_below_the_limit_for_new_thumbnails() {
    let workspace = tempdir().unwrap();
    let cache = ThumbnailCache::new();

    create_entry(workspace.path(), "1.jpg", 100, 4.0);
    create_entry(workspace.path(), "2.jpg", 100, 3.0);
    create_entry(workspace.path(), "3.jpg", 100, 2.0);
    create_entry(workspace.path(), "4.jpg", 100, 1.0);

    // 尽管缓存的容量本来就刚好符合上限，仍会删掉一个条目。
    let deleted = cache
        .trim(workspace.path(), 350, &CancelToken::new())
        .unwrap();

    assert_eq!(1, deleted);
    assert_eq!(300, cache.get_size(workspace.path()));
    assert!(cache.get_size(workspace.path()) <= 350_i64 * 9 / 10);
}

#[test]
fn cache_touched_thumbnail_is_kept_longer_than_an_unused_one() {
    let workspace = tempdir().unwrap();
    let cache = ThumbnailCache::new();

    let used = create_entry(workspace.path(), "1.jpg", 100, 3.0);
    let unused = create_entry(workspace.path(), "2.jpg", 100, 2.0);

    cache.touch(&used);

    let deleted = cache
        .trim(workspace.path(), 150, &CancelToken::new())
        .unwrap();

    assert_eq!(1, deleted);
    assert!(used.exists());
    assert!(!unused.exists());
}

#[test]
fn cache_touch_refreshes_the_access_time() {
    let workspace = tempdir().unwrap();
    let cache = ThumbnailCache::new();
    let thumbnail = create_entry(workspace.path(), "1.jpg", 100, 5.0);

    cache.touch(&thumbnail);

    assert!(current_access_is_recent(
        &thumbnail,
        Duration::from_secs(60)
    ));
}

#[test]
fn cache_touch_is_throttled_to_once_per_minute() {
    let workspace = tempdir().unwrap();
    let cache = ThumbnailCache::new();
    let thumbnail = create_entry(workspace.path(), "1.jpg", 100, 5.0);

    cache.touch(&thumbnail);
    assert!(current_access_is_recent(&thumbnail, Duration::from_secs(5)));

    // 距上次写入 30 秒（未超过 1 分钟）：再次 touch 不应写盘。
    let thirty_seconds_ago = now_minus(Duration::from_secs(30));
    set_accessed(&thumbnail, thirty_seconds_ago);
    cache.touch(&thumbnail);

    let accessed = fs::metadata(&thumbnail).unwrap().accessed().unwrap();
    let elapsed = SystemTime::now().duration_since(accessed).unwrap();
    assert!(
        elapsed >= Duration::from_secs(20),
        "1 分钟内不应重写访问时间，实际距今 {elapsed:?}"
    );

    // 距上次写入 2 分钟：超过 1 分钟，应当刷新。
    set_accessed(&thumbnail, now_minus(Duration::from_secs(120)));
    cache.touch(&thumbnail);
    assert!(current_access_is_recent(&thumbnail, Duration::from_secs(5)));
}

#[test]
fn cache_touch_preserves_the_modified_time() {
    let workspace = tempdir().unwrap();
    let cache = ThumbnailCache::new();
    let thumbnail = create_entry(workspace.path(), "1.jpg", 100, 5.0);
    let old_modified = now_minus(Duration::from_secs(6 * 3600));
    set_modified(&thumbnail, old_modified);

    cache.touch(&thumbnail);

    let modified = fs::metadata(&thumbnail).unwrap().modified().unwrap();
    let difference = modified
        .duration_since(old_modified)
        .or_else(|_| old_modified.duration_since(modified))
        .unwrap();
    assert!(difference < Duration::from_secs(2));
    assert!(current_access_is_recent(&thumbnail, Duration::from_secs(5)));
}

#[test]
fn cache_ignores_files_that_are_not_thumbnails() {
    let workspace = tempdir().unwrap();
    let cache = ThumbnailCache::new();

    let thumbnail = create_entry(workspace.path(), "1.jpg", 100, 2.0);
    let leftover = create_entry(workspace.path(), "1.abcd.tmp", 1024, 3.0);

    let deleted = cache
        .trim(workspace.path(), 50, &CancelToken::new())
        .unwrap();

    assert_eq!(1, deleted);
    assert!(!thumbnail.exists());
    assert!(leftover.exists());
}

#[test]
fn cache_counts_upper_case_jpg_extensions() {
    let workspace = tempdir().unwrap();
    let cache = ThumbnailCache::new();

    let upper = create_entry(workspace.path(), "1.JPG", 100, 2.0);
    let other = create_entry(workspace.path(), "2.png", 100, 3.0);

    assert_eq!(100, cache.get_size(workspace.path()));

    let deleted = cache
        .trim(workspace.path(), 50, &CancelToken::new())
        .unwrap();

    assert_eq!(1, deleted);
    assert!(!upper.exists());
    assert!(other.exists());
}

#[test]
fn cache_missing_directory_is_treated_as_empty() {
    let workspace = tempdir().unwrap();
    let cache = ThumbnailCache::new();
    let missing = workspace.path().join("thumbnails").join("missing");
    let cancel = CancelToken::new();

    assert_eq!(0, cache.get_size(&missing));
    assert_eq!(0, cache.trim(&missing, 100, &cancel).unwrap());
    assert_eq!(0, cache.enforce_limit(&missing, 100, &cancel).unwrap());
}

#[test]
fn cache_tracked_writes_are_counted_without_listing_again() {
    let workspace = tempdir().unwrap();
    let cache = ThumbnailCache::new();

    // 先记下空缓存的尺寸，因此下面的检查依赖这个被记录的尺寸。
    assert_eq!(0, cache.get_size(workspace.path()));

    let thumbnail = create_entry(workspace.path(), "1.jpg", 100, 1.0);
    cache.track(workspace.path(), 100);

    assert_eq!(
        1,
        cache
            .enforce_limit(workspace.path(), 50, &CancelToken::new())
            .unwrap()
    );
    assert!(!thumbnail.exists());
}

#[test]
fn cache_track_only_applies_to_known_directories_and_clamps_at_zero() {
    let workspace = tempdir().unwrap();
    let cache = ThumbnailCache::new();

    // 尚未记录过大小的目录：Track 不生效，EnforceLimit 仍会列出目录检查。
    cache.track(workspace.path(), 100);
    create_entry(workspace.path(), "1.jpg", 100, 1.0);
    assert_eq!(
        1,
        cache
            .enforce_limit(workspace.path(), 50, &CancelToken::new())
            .unwrap()
    );

    assert_eq!(0, cache.get_size(workspace.path()));
    cache.track(workspace.path(), -500);
    assert_eq!(0, cache.get_size(workspace.path()));
}

#[test]
fn cache_no_limit_means_nothing_is_deleted() {
    let workspace = tempdir().unwrap();
    let cache = ThumbnailCache::new();
    let cancel = CancelToken::new();

    create_entry(workspace.path(), "1.jpg", 100, 2.0);

    assert_eq!(
        0,
        cache.enforce_limit(workspace.path(), 0, &cancel).unwrap()
    );
    assert_eq!(
        0,
        cache.enforce_limit(workspace.path(), -10, &cancel).unwrap()
    );
    assert_eq!(0, cache.trim(workspace.path(), 0, &cancel).unwrap());
    assert_eq!(1, count_jpg_entries(workspace.path()));
}

#[test]
fn cache_ties_break_by_path_ordinal() {
    let workspace = tempdir().unwrap();
    let cache = ThumbnailCache::new();

    let first = create_entry(workspace.path(), "1.jpg", 100, 2.0);
    let second = create_entry(workspace.path(), "2.jpg", 100, 2.0);
    let same_time = now_minus(Duration::from_secs(7200));
    set_accessed(&first, same_time);
    set_accessed(&second, same_time);

    let deleted = cache
        .trim(workspace.path(), 150, &CancelToken::new())
        .unwrap();

    assert_eq!(1, deleted);
    assert!(!first.exists());
    assert!(second.exists());
}

#[test]
fn cache_trim_cancellation_propagates() {
    let workspace = tempdir().unwrap();
    let cache = ThumbnailCache::new();
    create_entry(workspace.path(), "1.jpg", 100, 2.0);

    let cancel = CancelToken::new();
    cancel.cancel();

    assert!(matches!(
        cache.trim(workspace.path(), 50, &cancel),
        Err(Error::Cancelled)
    ));
    assert!(matches!(
        cache.enforce_limit(workspace.path(), 50, &cancel),
        Err(Error::Cancelled)
    ));
    assert!(workspace.path().join("1.jpg").exists());
}

#[test]
fn cache_trim_keeps_recently_returned_thumbnails() {
    let workspace = tempdir().unwrap();
    let cache = ThumbnailCache::new();

    let oldest = create_entry(workspace.path(), "1.jpg", 100, 3.0);
    let middle = create_entry(workspace.path(), "2.jpg", 100, 2.0);
    let newest = create_entry(workspace.path(), "3.jpg", 100, 1.0);
    // 最旧的一张刚交给调用方：即使它排在删除顺序的最前面也必须保留。
    cache.pin(&oldest);

    let deleted = cache
        .trim(workspace.path(), 250, &CancelToken::new())
        .unwrap();

    assert_eq!(1, deleted);
    assert!(oldest.exists());
    assert!(!middle.exists());
    assert!(newest.exists());
}

// Windows 上被其它进程独占打开的文件无法删除，用来模拟占用导致的删除失败。
#[cfg(windows)]
#[test]
fn cache_trim_keeps_files_that_cannot_be_deleted() {
    let workspace = tempdir().unwrap();
    let cache = ThumbnailCache::new();

    let locked = create_entry(workspace.path(), "1.jpg", 100, 4.0);
    let second = create_entry(workspace.path(), "2.jpg", 100, 3.0);
    let third = create_entry(workspace.path(), "3.jpg", 100, 2.0);
    let newest = create_entry(workspace.path(), "4.jpg", 100, 1.0);
    let handle = hold_file_open(&locked);

    let deleted = cache
        .trim(workspace.path(), 250, &CancelToken::new())
        .unwrap();

    assert_eq!(2, deleted);
    assert!(locked.exists(), "删除失败的缩略图应保留");
    assert!(!second.exists());
    assert!(!third.exists());
    assert!(newest.exists());
    assert_eq!(200, cache.get_size(workspace.path()));

    drop(handle);
}

#[test]
fn cache_only_counts_top_level_jpg_files_in_the_thumbnails_directory() {
    let workspace = tempdir().unwrap();
    let library = library_in(&workspace);
    let thumbnails = library.thumbnail_directory();
    let cache = ThumbnailCache::new();

    let outside_media = workspace
        .path()
        .join("library")
        .join("photos")
        .join("a.jpg");
    fs::create_dir_all(outside_media.parent().unwrap()).unwrap();
    fs::write(&outside_media, vec![0u8; 4096]).unwrap();

    fs::create_dir_all(library.data_directory()).unwrap();
    let data_dir_other = library.data_directory().join("other.jpg");
    fs::write(&data_dir_other, vec![0u8; 4096]).unwrap();

    let nested = thumbnails.join("nested").join("2.jpg");
    fs::create_dir_all(nested.parent().unwrap()).unwrap();
    fs::write(&nested, vec![0u8; 4096]).unwrap();

    let thumbnail = create_entry(&thumbnails, "1.jpg", 100, 2.0);
    assert_eq!(100, cache.get_size(&thumbnails));

    let deleted = cache.trim(&thumbnails, 50, &CancelToken::new()).unwrap();

    assert_eq!(1, deleted);
    assert!(!thumbnail.exists());
    assert!(outside_media.exists());
    assert!(data_dir_other.exists());
    assert!(nested.exists());
}

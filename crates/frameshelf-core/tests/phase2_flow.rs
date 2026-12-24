//! Phase 2 退出门禁：核心服务层端到端流程测试（无 UI）。
//!
//! 在临时目录中创建真实资源库并完整跑通：
//! 导入 → 浏览查询 → 重命名 → 缩略图 → 查重 → 移动 → 移出 → 丢失文件检查 → 取消。
//! 平台能力（缩略图生成、元数据读取、画面指纹、回收站）全部使用测试内假实现；
//! 媒体文件内容为任意字节，核心层不解码。
//!
//! 每个阶段都有清晰的注释与断言块，失败时可直接定位卡在哪一步。

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use frameshelf_core::models::{
    DuplicateGroup, DuplicateGroupVisualKind, DuplicateScanOptions, DuplicateScanProgress,
    DuplicateScanStage, ImportMode, ImportRequest, MediaKind, MediaLocationKind, MediaMetadata,
    MediaQuery, MediaRecord, MediaSortField, SortDirection, TagMatchMode,
};
use frameshelf_core::services::duplicate_scan::{ManualGroups, scan};
use frameshelf_core::services::import::{enumerate_candidates, import};
use frameshelf_core::services::library::{self, open_store};
use frameshelf_core::services::organizer;
use frameshelf_core::services::playback::MediaPlaybackCoordinator;
use frameshelf_core::services::thumbnails::{ThumbnailService, thumbnail_path};
use frameshelf_core::traits::{
    LibraryBackend, MetadataReader, RecycleBin, ThumbnailFingerprinter, ThumbnailGenerator,
    ThumbnailRequest,
};
use frameshelf_core::{CancelToken, Error, Result};

/// 假生成器写出的最小字节序列，以 JPEG 魔数开头，核心层不解码其内容。
const FAKE_JPEG: &[u8] = &[
    0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01, 0xFF, 0xD9,
];

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn write_file(path: &Path, bytes: &[u8]) -> PathBuf {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
    path.to_path_buf()
}

fn file_names(records: &[MediaRecord]) -> Vec<&str> {
    records
        .iter()
        .map(|record| record.file_name.as_str())
        .collect()
}

fn all_records(store: &dyn LibraryBackend) -> Vec<MediaRecord> {
    store.query_media(&MediaQuery::default()).unwrap()
}

fn record_by_name<'a>(records: &'a [MediaRecord], name: &str) -> &'a MediaRecord {
    records
        .iter()
        .find(|record| record.file_name == name)
        .unwrap_or_else(|| panic!("未找到文件名为 {name:?} 的媒体记录"))
}

fn record_by_id(store: &dyn LibraryBackend, id: i64) -> Option<MediaRecord> {
    all_records(store)
        .into_iter()
        .find(|record| record.id == id)
}

fn folder_query(folder: &str, include_subfolders: bool) -> MediaQuery {
    MediaQuery {
        location_kind: Some(MediaLocationKind::Library),
        folder: Some(folder.to_string()),
        include_subfolders,
        ..MediaQuery::default()
    }
}

fn group_names(group: &DuplicateGroup) -> Vec<&str> {
    group
        .items
        .iter()
        .map(|item| item.record.file_name.as_str())
        .collect()
}

fn suggested_keep_names(group: &DuplicateGroup) -> Vec<&str> {
    group
        .items
        .iter()
        .filter(|item| item.is_suggested_keep)
        .map(|item| item.record.file_name.as_str())
        .collect()
}

/// 记录调用顺序并按请求写出固定小文件的假缩略图生成器。
struct FakeThumbnailGenerator {
    calls: Arc<Mutex<Vec<String>>>,
}

impl FakeThumbnailGenerator {
    fn new(calls: Arc<Mutex<Vec<String>>>) -> Self {
        Self { calls }
    }
}

impl ThumbnailGenerator for FakeThumbnailGenerator {
    fn name(&self) -> &'static str {
        "fake-thumbnail"
    }

    fn try_generate(&self, request: &ThumbnailRequest, cancel: &CancelToken) -> Result<bool> {
        cancel.check()?;
        let source_name = request
            .source_path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.calls
            .lock()
            .unwrap()
            .push(format!("{source_name}|{}", request.kind.as_str()));
        fs::write(&request.destination_path, FAKE_JPEG)?;
        Ok(true)
    }
}

/// 按时长表返回视频时长的假元数据读取器。
struct DurationTableReader {
    durations: HashMap<String, i64>,
    calls: Mutex<Vec<String>>,
}

impl DurationTableReader {
    fn new(durations: &[(&str, i64)]) -> Self {
        Self {
            durations: durations
                .iter()
                .map(|(name, duration)| ((*name).to_string(), *duration))
                .collect(),
            calls: Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl MetadataReader for DurationTableReader {
    fn extract(
        &self,
        file_path: &Path,
        kind: MediaKind,
        cancel: &CancelToken,
    ) -> Result<Option<MediaMetadata>> {
        cancel.check()?;
        assert_eq!(kind, MediaKind::Video);
        let file_name = file_path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.calls.lock().unwrap().push(file_name.clone());
        Ok(self
            .durations
            .get(&file_name)
            .map(|&duration_ms| MediaMetadata {
                duration_ms: Some(duration_ms),
                ..MediaMetadata::default()
            }))
    }
}

/// 按缩略图文件名（`<id>.jpg`）返回预设画面指纹的假指纹计算器。
struct ThumbnailNameFingerprinter {
    hashes: HashMap<String, u64>,
    calls: Mutex<Vec<String>>,
}

impl ThumbnailNameFingerprinter {
    fn new(hashes: &[(String, u64)]) -> Self {
        Self {
            hashes: hashes.iter().cloned().collect(),
            calls: Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl ThumbnailFingerprinter for ThumbnailNameFingerprinter {
    fn fingerprint(&self, thumbnail_path: &Path) -> Option<u64> {
        let file_name = thumbnail_path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.calls.lock().unwrap().push(file_name.clone());
        self.hashes.get(&file_name).copied()
    }
}

/// 记录调用并真正删除临时文件的假回收站。
#[derive(Default)]
struct RecordingRecycleBin {
    calls: Mutex<Vec<PathBuf>>,
}

impl RecordingRecycleBin {
    fn calls(&self) -> Vec<PathBuf> {
        self.calls.lock().unwrap().clone()
    }
}

impl RecycleBin for RecordingRecycleBin {
    fn send_to_recycle_bin(
        &self,
        path: &Path,
        cancel: &CancelToken,
    ) -> Result<frameshelf_core::traits::DeleteOutcome> {
        cancel.check()?;
        self.calls.lock().unwrap().push(path.to_path_buf());
        if path.is_dir() {
            fs::remove_dir_all(path)?;
        } else {
            fs::remove_file(path)?;
        }
        Ok(frameshelf_core::traits::DeleteOutcome::Recycled)
    }
}

#[test]
fn core_services_complete_the_phase2_flow_without_ui() {
    // ===== 阶段 1：建库 =====
    let workspace = tempfile::tempdir().unwrap();
    let library_root = workspace.path().join("Library");
    let library = library::create(&path_text(&library_root), "Phase2 流程测试库").unwrap();
    assert_eq!(library.name(), "Phase2 流程测试库");
    assert!(library.manifest_path().is_file(), "应写入 library.json");
    assert!(library.database_path().is_file(), "应初始化数据库");
    assert_eq!(library::open(library.root_path()).unwrap(), library);
    let store = open_store(&library).unwrap();
    assert!(
        store
            .query_media(&MediaQuery::default())
            .unwrap()
            .is_empty()
    );

    // ===== 阶段 2：准备源文件并导入（复制文件夹、复制根目录单文件、仅引用库外文件） =====
    let source_root = workspace.path().join("sources");
    let folder_source = source_root.join("来源");
    write_file(&folder_source.join("旅行").join("a.jpg"), b"aaaaa");
    write_file(&folder_source.join("旅行").join("b.png"), b"bbbbbbbb");
    write_file(&folder_source.join("旅行").join("clip1.mp4"), b"c");
    write_file(&folder_source.join("旅行").join("clip2.mp4"), b"cc");
    write_file(&folder_source.join("旅行").join("clip3.mp4"), b"ccc");
    write_file(
        &folder_source.join("旅行").join("子目录").join("nested.png"),
        b"nnnnnnnnnn",
    );
    // 不受支持的扩展名应被枚举与导入忽略。
    write_file(&folder_source.join("旅行").join("notes.txt"), b"ignored");
    let root_source = write_file(&source_root.join("root-cover.jpg"), b"rrrrrrrrrrrr");
    let referenced_source = write_file(&workspace.path().join("外部素材").join("ref.mp4"), b"eeee");

    let candidates =
        enumerate_candidates(&[path_text(&folder_source)], true, &CancelToken::new()).unwrap();
    assert_eq!(
        candidates
            .iter()
            .map(|item| item.file_name.as_str())
            .collect::<Vec<_>>(),
        vec![
            "a.jpg",
            "b.png",
            "clip1.mp4",
            "clip2.mp4",
            "clip3.mp4",
            "nested.png"
        ],
        "受支持媒体应按文件名排序枚举，且排除 notes.txt"
    );

    let folder_request = ImportRequest {
        source_paths: vec![path_text(&folder_source)],
        mode: ImportMode::Copy,
        target_folder: Some("导入".to_string()),
        recursive: true,
    };
    let copy_result = import(
        &library,
        store.as_ref(),
        &folder_request,
        None,
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(copy_result.imported_count, 6);
    assert_eq!(copy_result.skipped_count, 0);
    assert_eq!(copy_result.failed_count, 0);
    assert!(copy_result.errors.is_empty());

    let root_request = ImportRequest {
        source_paths: vec![path_text(&root_source)],
        mode: ImportMode::Copy,
        target_folder: None,
        recursive: true,
    };
    let root_result = import(
        &library,
        store.as_ref(),
        &root_request,
        None,
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(root_result.imported_count, 1);
    assert_eq!(root_result.skipped_count, 0);
    assert_eq!(root_result.failed_count, 0);

    let reference_request = ImportRequest {
        source_paths: vec![path_text(&referenced_source)],
        mode: ImportMode::Reference,
        target_folder: None,
        recursive: true,
    };
    let reference_result = import(
        &library,
        store.as_ref(),
        &reference_request,
        None,
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(reference_result.imported_count, 1);
    assert_eq!(reference_result.skipped_count, 0);
    assert_eq!(reference_result.failed_count, 0);

    let copied_files: [(&str, &[u8]); 6] = [
        (r"导入\来源\旅行\a.jpg", b"aaaaa"),
        (r"导入\来源\旅行\b.png", b"bbbbbbbb"),
        (r"导入\来源\旅行\clip1.mp4", b"c"),
        (r"导入\来源\旅行\clip2.mp4", b"cc"),
        (r"导入\来源\旅行\clip3.mp4", b"ccc"),
        (r"导入\来源\旅行\子目录\nested.png", b"nnnnnnnnnn"),
    ];
    for (relative, content) in copied_files {
        let copied_path = library_root.join(relative);
        assert!(copied_path.is_file(), "复制导入后磁盘上应存在 {relative}");
        assert_eq!(fs::read(&copied_path).unwrap(), content);
    }
    for source in [
        folder_source.join("旅行").join("a.jpg"),
        folder_source.join("旅行").join("clip1.mp4"),
    ] {
        assert!(source.is_file(), "复制导入不应移除源文件");
    }
    assert!(library_root.join("root-cover.jpg").is_file());
    assert!(
        !library_root.join("ref.mp4").exists(),
        "仅引用导入不应复制外部文件"
    );
    assert!(referenced_source.is_file());

    let records = all_records(store.as_ref());
    assert_eq!(records.len(), 8);
    for (relative, content) in copied_files {
        let record = records
            .iter()
            .find(|record| record.stored_path == relative)
            .unwrap_or_else(|| panic!("缺少记录 {relative}"));
        assert_eq!(record.location_kind, MediaLocationKind::Library);
        assert_eq!(record.size_bytes, content.len() as i64);
        assert_eq!(
            record.resolve_path(library.root_path()).unwrap(),
            library_root.join(relative)
        );
    }
    let root_record = record_by_name(&records, "root-cover.jpg");
    assert_eq!(root_record.location_kind, MediaLocationKind::Library);
    assert_eq!(root_record.folder, "");
    let referenced_record = record_by_name(&records, "ref.mp4");
    assert_eq!(
        referenced_record.location_kind,
        MediaLocationKind::Referenced
    );
    assert_eq!(referenced_record.stored_path, path_text(&referenced_source));
    assert_eq!(
        referenced_record.folder,
        path_text(referenced_source.parent().unwrap())
    );
    assert_eq!(
        referenced_record.resolve_path(library.root_path()).unwrap(),
        referenced_source
    );

    // 再次导入已登记的项应全部跳过。
    let repeated_copy = import(
        &library,
        store.as_ref(),
        &folder_request,
        None,
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(repeated_copy.imported_count, 0);
    assert_eq!(repeated_copy.skipped_count, 6);
    assert_eq!(repeated_copy.failed_count, 0);
    let repeated_reference = import(
        &library,
        store.as_ref(),
        &reference_request,
        None,
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(repeated_reference.imported_count, 0);
    assert_eq!(repeated_reference.skipped_count, 1);
    assert_eq!(repeated_reference.failed_count, 0);
    assert_eq!(all_records(store.as_ref()).len(), 8);

    // ===== 阶段 3：浏览查询（全部、文件夹、外部引用、搜索、评分、标签、排序、聚合） =====
    let all = all_records(store.as_ref());
    assert_eq!(
        file_names(&all),
        vec![
            "a.jpg",
            "b.png",
            "clip1.mp4",
            "clip2.mp4",
            "clip3.mp4",
            "nested.png",
            "ref.mp4",
            "root-cover.jpg"
        ],
        "默认查询应按文件名升序返回全部媒体"
    );
    assert_eq!(store.count_media(&MediaQuery::default()).unwrap(), 8);

    // 根目录（精确与包含子文件夹）。
    let root_exact = store.query_media(&folder_query("", false)).unwrap();
    assert_eq!(file_names(&root_exact), vec!["root-cover.jpg"]);
    assert_eq!(store.count_media(&folder_query("", false)).unwrap(), 1);
    let root_recursive = store.query_media(&folder_query("", true)).unwrap();
    assert_eq!(
        file_names(&root_recursive),
        vec![
            "a.jpg",
            "b.png",
            "clip1.mp4",
            "clip2.mp4",
            "clip3.mp4",
            "nested.png",
            "root-cover.jpg"
        ],
        "根目录包含子文件夹应返回全部库内媒体并排除外部引用"
    );
    assert_eq!(store.count_media(&folder_query("", true)).unwrap(), 7);

    // 子文件夹（精确、递归与更深一层）。
    let travel_exact = store
        .query_media(&folder_query(r"导入\来源\旅行", false))
        .unwrap();
    assert_eq!(
        file_names(&travel_exact),
        vec!["a.jpg", "b.png", "clip1.mp4", "clip2.mp4", "clip3.mp4"]
    );
    let travel_recursive = store
        .query_media(&folder_query(r"导入\来源\旅行", true))
        .unwrap();
    assert_eq!(
        file_names(&travel_recursive),
        vec![
            "a.jpg",
            "b.png",
            "clip1.mp4",
            "clip2.mp4",
            "clip3.mp4",
            "nested.png"
        ]
    );
    let nested_exact = store
        .query_media(&folder_query(r"导入\来源\旅行\子目录", false))
        .unwrap();
    assert_eq!(file_names(&nested_exact), vec!["nested.png"]);

    // 外部引用查询。
    let referenced = store
        .query_media(&MediaQuery {
            location_kind: Some(MediaLocationKind::Referenced),
            ..MediaQuery::default()
        })
        .unwrap();
    assert_eq!(file_names(&referenced), vec!["ref.mp4"]);
    assert_eq!(referenced[0].id, referenced_record.id);
    let referenced_in_folder = store
        .query_media(&MediaQuery {
            location_kind: Some(MediaLocationKind::Referenced),
            folder: Some(referenced_record.folder.clone()),
            ..MediaQuery::default()
        })
        .unwrap();
    assert_eq!(referenced_in_folder, referenced);

    // 文件名搜索（不区分大小写）。
    let clip_search = store
        .query_media(&MediaQuery {
            search_text: Some("CLIP".to_string()),
            ..MediaQuery::default()
        })
        .unwrap();
    assert_eq!(
        file_names(&clip_search),
        vec!["clip1.mp4", "clip2.mp4", "clip3.mp4"]
    );
    let cover_search = store
        .query_media(&MediaQuery {
            search_text: Some("cover".to_string()),
            ..MediaQuery::default()
        })
        .unwrap();
    assert_eq!(file_names(&cover_search), vec!["root-cover.jpg"]);
    let missing_search = store
        .query_media(&MediaQuery {
            search_text: Some("no-such-media".to_string()),
            ..MediaQuery::default()
        })
        .unwrap();
    assert!(missing_search.is_empty());

    // 评分筛选。
    let a_record = record_by_name(&all, "a.jpg").clone();
    let b_record = record_by_name(&all, "b.png").clone();
    let clip2_record = record_by_name(&all, "clip2.mp4").clone();
    let nested_record = record_by_name(&all, "nested.png").clone();
    store
        .set_rating(&[a_record.id, clip2_record.id], 5)
        .unwrap();
    store.set_rating(&[clip2_record.id], 3).unwrap();
    let unrated = store
        .query_media(&MediaQuery {
            unrated_only: true,
            ..MediaQuery::default()
        })
        .unwrap();
    assert_eq!(
        file_names(&unrated),
        vec![
            "b.png",
            "clip1.mp4",
            "clip3.mp4",
            "nested.png",
            "ref.mp4",
            "root-cover.jpg"
        ]
    );
    let rated_at_least_three = store
        .query_media(&MediaQuery {
            min_rating: Some(3),
            ..MediaQuery::default()
        })
        .unwrap();
    assert_eq!(
        file_names(&rated_at_least_three),
        vec!["a.jpg", "clip2.mp4"]
    );
    let rated_five = store
        .query_media(&MediaQuery {
            min_rating: Some(5),
            ..MediaQuery::default()
        })
        .unwrap();
    assert_eq!(file_names(&rated_five), vec!["a.jpg"]);
    assert_eq!(rated_five[0].rating, 5);

    // 标签分组、标签与打标签。
    let group = store.create_tag_group("分类").unwrap();
    assert_eq!(group.name, "分类");
    let scenic = store.create_tag("风景", Some(group.id)).unwrap();
    let important = store.create_tag("重要", None).unwrap();
    assert_eq!(scenic.group_id, Some(group.id));
    assert_eq!(important.group_id, None);
    store
        .add_tag_to_media(&[a_record.id, clip2_record.id], scenic.id)
        .unwrap();
    store
        .add_tag_to_media(&[a_record.id, nested_record.id], important.id)
        .unwrap();
    let tags = store.get_tags().unwrap();
    let scenic_tag = tags.iter().find(|tag| tag.id == scenic.id).unwrap();
    assert_eq!(scenic_tag.media_count, 2);
    assert_eq!(scenic_tag.group_id, Some(group.id));
    let important_tag = tags.iter().find(|tag| tag.id == important.id).unwrap();
    assert_eq!(important_tag.media_count, 2);
    assert_eq!(important_tag.group_id, None);

    let all_tags = store
        .query_media(&MediaQuery {
            tag_ids: vec![scenic.id, important.id],
            tag_match: TagMatchMode::All,
            ..MediaQuery::default()
        })
        .unwrap();
    assert_eq!(file_names(&all_tags), vec!["a.jpg"]);
    let any_tag = store
        .query_media(&MediaQuery {
            tag_ids: vec![scenic.id, important.id],
            tag_match: TagMatchMode::Any,
            ..MediaQuery::default()
        })
        .unwrap();
    assert_eq!(
        file_names(&any_tag),
        vec!["a.jpg", "clip2.mp4", "nested.png"]
    );

    // 排序：文件名升序 / 降序。
    let by_name_desc = store
        .query_media(&MediaQuery {
            sort_field: MediaSortField::FileName,
            sort_direction: SortDirection::Descending,
            ..MediaQuery::default()
        })
        .unwrap();
    assert_eq!(
        file_names(&by_name_desc),
        vec![
            "root-cover.jpg",
            "ref.mp4",
            "nested.png",
            "clip3.mp4",
            "clip2.mp4",
            "clip1.mp4",
            "b.png",
            "a.jpg"
        ]
    );
    // 排序：大小升序 / 降序。
    let by_size_asc = store
        .query_media(&MediaQuery {
            sort_field: MediaSortField::Size,
            sort_direction: SortDirection::Ascending,
            ..MediaQuery::default()
        })
        .unwrap();
    assert_eq!(
        file_names(&by_size_asc),
        vec![
            "clip1.mp4",
            "clip2.mp4",
            "clip3.mp4",
            "ref.mp4",
            "a.jpg",
            "b.png",
            "nested.png",
            "root-cover.jpg"
        ]
    );
    let by_size_desc = store
        .query_media(&MediaQuery {
            sort_field: MediaSortField::Size,
            sort_direction: SortDirection::Descending,
            ..MediaQuery::default()
        })
        .unwrap();
    assert_eq!(
        file_names(&by_size_desc),
        vec![
            "root-cover.jpg",
            "nested.png",
            "b.png",
            "a.jpg",
            "ref.mp4",
            "clip3.mp4",
            "clip2.mp4",
            "clip1.mp4"
        ]
    );
    // 排序：导入时间升序 / 降序（同时间按文件名、id 升序，与存储层契约一致）。
    let current = all_records(store.as_ref());
    let mut expected_imported_asc = current.clone();
    expected_imported_asc.sort_by(|left, right| {
        left.imported_at
            .cmp(&right.imported_at)
            .then_with(|| left.file_name.cmp(&right.file_name))
            .then_with(|| left.id.cmp(&right.id))
    });
    let by_imported_asc = store
        .query_media(&MediaQuery {
            sort_field: MediaSortField::ImportedAt,
            sort_direction: SortDirection::Ascending,
            ..MediaQuery::default()
        })
        .unwrap();
    assert_eq!(by_imported_asc, expected_imported_asc);
    let mut expected_imported_desc = current.clone();
    expected_imported_desc.sort_by(|left, right| {
        right
            .imported_at
            .cmp(&left.imported_at)
            .then_with(|| left.file_name.cmp(&right.file_name))
            .then_with(|| left.id.cmp(&right.id))
    });
    let by_imported_desc = store
        .query_media(&MediaQuery {
            sort_field: MediaSortField::ImportedAt,
            sort_direction: SortDirection::Descending,
            ..MediaQuery::default()
        })
        .unwrap();
    assert_eq!(by_imported_desc, expected_imported_desc);

    // 文件夹条目聚合（数据库根据媒体记录聚合，物理文件夹树单独列出）。
    let entries = store.get_folders().unwrap();
    assert_eq!(entries.len(), 4, "聚合条目应只有 4 个：{entries:?}");
    let count_for = |kind: MediaLocationKind, folder: &str| -> i32 {
        entries
            .iter()
            .find(|entry| entry.location_kind == kind && entry.folder == folder)
            .map(|entry| entry.count)
            .unwrap_or(-1)
    };
    assert_eq!(count_for(MediaLocationKind::Library, ""), 1);
    assert_eq!(count_for(MediaLocationKind::Library, r"导入\来源\旅行"), 5);
    assert_eq!(
        count_for(MediaLocationKind::Library, r"导入\来源\旅行\子目录"),
        1
    );
    assert_eq!(
        count_for(
            MediaLocationKind::Referenced,
            referenced_record.folder.as_str()
        ),
        1
    );
    let physical_folders = organizer::get_folders(&library).unwrap();
    for expected_folder in [
        "导入",
        r"导入\来源",
        r"导入\来源\旅行",
        r"导入\来源\旅行\子目录",
    ] {
        assert!(
            physical_folders
                .iter()
                .any(|folder| folder == expected_folder),
            "物理文件夹列表应包含 {expected_folder}，实际：{physical_folders:?}"
        );
    }
    assert!(
        physical_folders
            .iter()
            .all(|folder| !folder.to_ascii_lowercase().contains(".frameshelf")),
        "物理文件夹列表不应包含数据目录：{physical_folders:?}"
    );

    // ===== 阶段 4：重命名（单个重命名、批量重命名并跳过外部引用） =====
    let single_cancel = CancelToken::new();
    let root_record = record_by_name(&current, "root-cover.jpg").clone();
    let renamed_path = organizer::rename_media(
        &library,
        store.as_ref(),
        &root_record,
        "单张重命名",
        &single_cancel,
    )
    .unwrap();
    assert_eq!(renamed_path, "单张重命名.jpg");
    assert!(!library_root.join("root-cover.jpg").exists());
    assert_eq!(
        fs::read(library_root.join("单张重命名.jpg")).unwrap(),
        b"rrrrrrrrrrrr"
    );
    let renamed_root = record_by_id(store.as_ref(), root_record.id).unwrap();
    assert_eq!(renamed_root.file_name, "单张重命名.jpg");
    assert_eq!(renamed_root.stored_path, "单张重命名.jpg");
    assert_eq!(renamed_root.folder, "");

    let batch_cancel = CancelToken::new();
    let batch_records = [
        record_by_name(&current, "a.jpg").clone(),
        record_by_name(&current, "b.png").clone(),
        referenced_record.clone(),
    ];
    let batch_result = organizer::rename_media_batch(
        &library,
        store.as_ref(),
        &batch_records,
        "批量",
        None,
        &batch_cancel,
    )
    .unwrap();
    assert_eq!(batch_result.renamed_count, 2);
    assert_eq!(batch_result.skipped_count, 1);
    assert_eq!(batch_result.failed_count, 0);
    assert!(batch_result.errors.is_empty());

    let old_a_path = library_root.join(r"导入\来源\旅行\a.jpg");
    let old_b_path = library_root.join(r"导入\来源\旅行\b.png");
    let new_a_path = library_root.join(r"导入\来源\旅行\批量 (1).jpg");
    let new_b_path = library_root.join(r"导入\来源\旅行\批量 (2).png");
    assert!(!old_a_path.exists());
    assert!(!old_b_path.exists());
    assert_eq!(fs::read(&new_a_path).unwrap(), b"aaaaa");
    assert_eq!(fs::read(&new_b_path).unwrap(), b"bbbbbbbb");

    let renamed_a = record_by_id(store.as_ref(), a_record.id).unwrap();
    assert_eq!(renamed_a.file_name, "批量 (1).jpg");
    assert_eq!(
        renamed_a.stored_path,
        Path::new("导入")
            .join("来源")
            .join("旅行")
            .join("批量 (1).jpg")
            .to_string_lossy()
    );
    assert_eq!(renamed_a.rating, 5, "重命名不应丢失评分");
    let renamed_b = record_by_id(store.as_ref(), b_record.id).unwrap();
    assert_eq!(renamed_b.file_name, "批量 (2).png");
    assert_eq!(
        renamed_b.stored_path,
        Path::new("导入")
            .join("来源")
            .join("旅行")
            .join("批量 (2).png")
            .to_string_lossy()
    );
    let untouched_ref = record_by_id(store.as_ref(), referenced_record.id).unwrap();
    assert_eq!(&untouched_ref, referenced_record);
    assert!(referenced_source.is_file(), "批量重命名不应触碰外部引用");

    // ===== 阶段 5：缩略图（假生成器、调用顺序、缓存命中、路径 <id>.jpg） =====
    let after_rename = all_records(store.as_ref());
    let renamed_a = record_by_name(&after_rename, "批量 (1).jpg").clone();
    let clip1_for_thumb = record_by_name(&after_rename, "clip1.mp4").clone();
    let thumbnail_calls = Arc::new(Mutex::new(Vec::new()));
    let generator: Arc<dyn ThumbnailGenerator> =
        Arc::new(FakeThumbnailGenerator::new(Arc::clone(&thumbnail_calls)));
    let thumbnails = ThumbnailService::new(
        vec![generator],
        Arc::new(MediaPlaybackCoordinator::new()),
        0,
    );
    let thumbnail_cancel = CancelToken::new();

    let clip1_thumb = thumbnails
        .get_thumbnail(&library, &clip1_for_thumb, &thumbnail_cancel)
        .unwrap()
        .expect("视频缩略图应生成成功");
    let image_thumb = thumbnails
        .get_thumbnail(&library, &renamed_a, &thumbnail_cancel)
        .unwrap()
        .expect("图片缩略图应生成成功");
    assert_eq!(clip1_thumb, thumbnail_path(&library, &clip1_for_thumb));
    assert_eq!(image_thumb, thumbnail_path(&library, &renamed_a));
    assert_eq!(
        clip1_thumb.file_name().unwrap().to_string_lossy(),
        format!("{}.jpg", clip1_for_thumb.id)
    );
    assert_eq!(
        image_thumb.file_name().unwrap().to_string_lossy(),
        format!("{}.jpg", renamed_a.id)
    );
    assert_eq!(fs::read(&clip1_thumb).unwrap(), FAKE_JPEG);
    assert_eq!(fs::read(&image_thumb).unwrap(), FAKE_JPEG);
    assert_eq!(
        thumbnail_calls.lock().unwrap().clone(),
        vec![
            "clip1.mp4|video".to_string(),
            "批量 (1).jpg|image".to_string()
        ]
    );

    // 再次请求应命中缓存，不调用生成器。
    let clip1_cached = thumbnails
        .get_thumbnail(&library, &clip1_for_thumb, &thumbnail_cancel)
        .unwrap();
    let image_cached = thumbnails
        .get_thumbnail(&library, &renamed_a, &thumbnail_cancel)
        .unwrap();
    assert_eq!(clip1_cached, Some(clip1_thumb.clone()));
    assert_eq!(image_cached, Some(image_thumb.clone()));
    assert_eq!(
        thumbnail_calls.lock().unwrap().len(),
        2,
        "缓存命中不应重复生成缩略图"
    );
    assert_eq!(
        thumbnails.cache().get_size(&library.thumbnail_directory()),
        (FAKE_JPEG.len() * 2) as i64
    );

    // ===== 阶段 6：查重（先补齐时长再比对、画面相同成组、画面不同单独成组、关闭画面比对、手动分组） =====
    let video_records = all_records(store.as_ref());
    let clip1 = record_by_name(&video_records, "clip1.mp4").clone();
    let clip2 = record_by_name(&video_records, "clip2.mp4").clone();
    let clip3 = record_by_name(&video_records, "clip3.mp4").clone();

    let reader = DurationTableReader::new(&[
        ("clip1.mp4", 10_000),
        ("clip2.mp4", 10_000),
        ("clip3.mp4", 10_000),
    ]);
    let fingerprint_hashes = vec![
        (format!("{}.jpg", clip1.id), 0u64),
        (format!("{}.jpg", clip2.id), 0u64),
        (format!("{}.jpg", clip3.id), u64::MAX),
    ];
    let fingerprinter = ThumbnailNameFingerprinter::new(&fingerprint_hashes);
    let scan_scope = folder_query("", true);
    let scan_progress_values = Arc::new(Mutex::new(Vec::new()));
    let progress_sink = Arc::clone(&scan_progress_values);
    let progress = move |value: DuplicateScanProgress| {
        progress_sink.lock().unwrap().push(value);
    };
    let scan_cancel = CancelToken::new();
    let scan_options = DuplicateScanOptions {
        tolerance_ms: 1_000,
        picture_tolerance_percent: 90,
        include_subfolders: true,
        compare_thumbnails: true,
    };
    let result = scan(
        &library,
        store.as_ref(),
        &scan_scope,
        &scan_options,
        &thumbnails,
        &fingerprinter,
        &reader,
        None,
        Some(&progress),
        &scan_cancel,
    )
    .unwrap();

    // 进度阶段顺序：MeasuringDurations → ComparingThumbnails → Grouping。
    let events = scan_progress_values.lock().unwrap().clone();
    assert!(!events.is_empty(), "查重应上报进度");
    assert_eq!(events[0].stage, DuplicateScanStage::MeasuringDurations);
    let last_measure = events
        .iter()
        .rposition(|value| value.stage == DuplicateScanStage::MeasuringDurations)
        .unwrap();
    let first_compare = events
        .iter()
        .position(|value| value.stage == DuplicateScanStage::ComparingThumbnails)
        .unwrap();
    let last_compare = events
        .iter()
        .rposition(|value| value.stage == DuplicateScanStage::ComparingThumbnails)
        .unwrap();
    let first_group = events
        .iter()
        .position(|value| value.stage == DuplicateScanStage::Grouping)
        .unwrap();
    assert!(
        last_measure < first_compare,
        "所有时长应先补齐再开始画面比对：{events:?}"
    );
    assert!(
        last_compare < first_group,
        "画面比对应在分组之前完成：{events:?}"
    );
    assert_eq!(events.last().unwrap().stage, DuplicateScanStage::Grouping);
    assert!(events.contains(&DuplicateScanProgress::new(
        DuplicateScanStage::MeasuringDurations,
        3,
        3
    )));
    assert!(events.contains(&DuplicateScanProgress::new(
        DuplicateScanStage::ComparingThumbnails,
        3,
        3
    )));

    let mut requested_durations = reader.calls();
    requested_durations.sort();
    assert_eq!(
        requested_durations
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        vec!["clip1.mp4", "clip2.mp4", "clip3.mp4"],
        "每个未分析的视频应只读取一次时长"
    );
    for id in [clip1.id, clip2.id, clip3.id] {
        assert_eq!(
            store.get_metadata(id).unwrap().unwrap().duration_ms,
            Some(10_000)
        );
    }
    assert_eq!(store.count_videos_without_metadata(&scan_scope).unwrap(), 0);

    assert_eq!(result.video_count, 3);
    assert_eq!(result.compared_count, 3);
    assert_eq!(result.unreadable_count, 0);
    assert_eq!(result.missing_count, 0);
    assert_eq!(result.fingerprinted_count, 3);
    assert_eq!(result.fingerprint_missing_count, 0);
    assert!(result.compared_thumbnails);
    assert_eq!(result.tolerance_ms, 1_000);
    assert!(result.include_subfolders);
    assert_eq!(result.groups.len(), 2, "应拆成一个相同画面组与一个单独画面");

    let same_picture = result
        .groups
        .iter()
        .find(|group| group.visual_kind == DuplicateGroupVisualKind::SamePicture)
        .expect("应存在画面相同的重复组");
    assert_eq!(group_names(same_picture), vec!["clip1.mp4", "clip2.mp4"]);
    assert_eq!(suggested_keep_names(same_picture), vec!["clip2.mp4"]);
    let single_picture = result
        .groups
        .iter()
        .find(|group| group.visual_kind == DuplicateGroupVisualKind::SinglePicture)
        .expect("画面不同的视频应单独成组");
    assert_eq!(group_names(single_picture), vec!["clip3.mp4"]);
    assert_eq!(single_picture.items[0].visual_hash, Some(u64::MAX));
    assert_eq!(same_picture.items[0].visual_hash, Some(0));

    let expected_fingerprint_calls = vec![
        format!("{}.jpg", clip1.id),
        format!("{}.jpg", clip2.id),
        format!("{}.jpg", clip3.id),
    ];
    assert_eq!(fingerprinter.calls(), expected_fingerprint_calls);
    // clip1 已缓存，查重只为 clip2 / clip3 调用生成器，且不会再为 clip1 生成。
    let expected_thumbnail_calls = vec![
        "clip1.mp4|video".to_string(),
        "批量 (1).jpg|image".to_string(),
        "clip2.mp4|video".to_string(),
        "clip3.mp4|video".to_string(),
    ];
    assert_eq!(
        thumbnail_calls.lock().unwrap().clone(),
        expected_thumbnail_calls
    );

    // 关闭画面比对：只按时长分组，不读取缩略图、不调用指纹计算。
    let disabled_progress_values = Arc::new(Mutex::new(Vec::new()));
    let disabled_sink = Arc::clone(&disabled_progress_values);
    let disabled_progress = move |value: DuplicateScanProgress| {
        disabled_sink.lock().unwrap().push(value);
    };
    let duration_only_options = DuplicateScanOptions {
        tolerance_ms: 1_000,
        picture_tolerance_percent: 90,
        include_subfolders: true,
        compare_thumbnails: false,
    };
    let duration_only = scan(
        &library,
        store.as_ref(),
        &scan_scope,
        &duration_only_options,
        &thumbnails,
        &fingerprinter,
        &reader,
        None,
        Some(&disabled_progress),
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(reader.calls().len(), 3, "已有元数据时不应重新读取时长");
    assert_eq!(
        thumbnail_calls.lock().unwrap().clone(),
        expected_thumbnail_calls,
        "关闭画面比对不应生成缩略图"
    );
    assert_eq!(
        fingerprinter.calls(),
        expected_fingerprint_calls,
        "关闭画面比对不应计算指纹"
    );
    assert!(!duration_only.compared_thumbnails);
    assert_eq!(duration_only.fingerprinted_count, 0);
    assert_eq!(duration_only.fingerprint_missing_count, 0);
    assert_eq!(duration_only.groups.len(), 1);
    assert_eq!(
        duration_only.groups[0].visual_kind,
        DuplicateGroupVisualKind::NotCompared
    );
    assert_eq!(
        group_names(&duration_only.groups[0]),
        vec!["clip1.mp4", "clip2.mp4", "clip3.mp4"]
    );
    assert!(
        duration_only.groups[0]
            .items
            .iter()
            .all(|item| item.visual_hash.is_none())
    );
    let disabled_events = disabled_progress_values.lock().unwrap().clone();
    assert!(!disabled_events.is_empty());
    assert!(
        disabled_events
            .iter()
            .all(|value| value.stage == DuplicateScanStage::Grouping),
        "时长已补齐且关闭画面比对时应直接进入分组：{disabled_events:?}"
    );

    // 手动分组：合并跨组视频、设为保留、取消合并。
    let mut manual = ManualGroups::new();
    assert!(!manual.merge_selected(&[clip2.id]));
    assert!(manual.is_empty());
    assert!(manual.merge_selected(&[clip2.id, clip3.id]));
    assert_eq!(manual.len(), 1);

    let applied = manual.apply_to(&result.groups, &result.candidates);
    assert_eq!(applied.len(), 2);
    let manual_group = applied
        .iter()
        .find(|group| group.visual_kind == DuplicateGroupVisualKind::Manual)
        .expect("应存在手动分组");
    assert_eq!(group_names(manual_group), vec!["clip2.mp4", "clip3.mp4"]);
    // 组内文件最大的 clip3（3 字节）默认建议保留。
    assert_eq!(suggested_keep_names(manual_group), vec!["clip3.mp4"]);
    let leftover = applied
        .iter()
        .find(|group| group.visual_kind == DuplicateGroupVisualKind::SinglePicture)
        .expect("原自动分组剩余成员应单独列出");
    assert_eq!(group_names(leftover), vec!["clip1.mp4"]);
    assert!(leftover.items.iter().all(|item| !item.is_suggested_keep));

    assert!(manual.set_keep(clip2.id));
    assert_eq!(manual.groups()[0].keep_id, clip2.id);
    assert!(!manual.set_keep(clip1.id), "组外媒体不能设为手动保留项");
    let applied_keep = manual.apply_to(&result.groups, &result.candidates);
    let manual_group = applied_keep
        .iter()
        .find(|group| group.visual_kind == DuplicateGroupVisualKind::Manual)
        .expect("应存在手动分组");
    assert_eq!(suggested_keep_names(manual_group), vec!["clip2.mp4"]);

    assert!(manual.unmerge(&[clip2.id]));
    assert!(manual.is_empty());
    assert!(!manual.unmerge(&[clip2.id]));
    assert_eq!(
        manual.apply_to(&result.groups, &result.candidates),
        result.groups
    );

    // ===== 阶段 7：移动（创建目标文件夹并把部分文件移入） =====
    let move_cancel = CancelToken::new();
    let organize_folder = organizer::create_folder(&library, None, "整理", &move_cancel).unwrap();
    assert_eq!(organize_folder, "整理");
    assert!(library_root.join("整理").is_dir());

    let before_move = all_records(store.as_ref());
    let move_image = record_by_name(&before_move, "批量 (1).jpg").clone();
    let move_video = record_by_name(&before_move, "clip3.mp4").clone();
    let move_result = organizer::move_media(
        &library,
        store.as_ref(),
        &[move_image.clone(), move_video.clone()],
        Some("整理"),
        None,
        &move_cancel,
    )
    .unwrap();
    assert_eq!(move_result.moved_count, 2);
    assert_eq!(move_result.skipped_count, 0);
    assert_eq!(move_result.failed_count, 0);
    assert!(move_result.errors.is_empty());

    let moved_image_path = library_root.join("整理").join("批量 (1).jpg");
    let moved_video_path = library_root.join("整理").join("clip3.mp4");
    assert!(!new_a_path.exists());
    assert_eq!(
        fs::read(&moved_image_path).unwrap(),
        b"aaaaa",
        "移动后目标文件内容应保持不变"
    );
    assert_eq!(fs::read(&moved_video_path).unwrap(), b"ccc");
    let moved_image_record = record_by_id(store.as_ref(), move_image.id).unwrap();
    assert_eq!(
        moved_image_record.stored_path,
        Path::new("整理").join("批量 (1).jpg").to_string_lossy()
    );
    assert_eq!(moved_image_record.folder, "整理");
    let moved_video_record = record_by_id(store.as_ref(), move_video.id).unwrap();
    assert_eq!(moved_video_record.stored_path, "整理\\clip3.mp4");
    assert_eq!(moved_video_record.folder, "整理");

    // ===== 阶段 8：移出（假回收站删除库内文件、外部引用不被触碰、缺失文件可移除） =====
    let after_move = all_records(store.as_ref());
    let recycle_image = record_by_name(&after_move, "批量 (2).png").clone();
    let recycle_ref = record_by_name(&after_move, "ref.mp4").clone();
    let recycle_bin = RecordingRecycleBin::default();
    let removal_cancel = CancelToken::new();
    let removal = organizer::delete_media_files(
        &library,
        store.as_ref(),
        &recycle_bin,
        &[recycle_image.clone(), recycle_ref.clone()],
        None,
        &removal_cancel,
    )
    .unwrap();
    assert_eq!(
        removal.removable_ids,
        vec![recycle_image.id, recycle_ref.id]
    );
    assert!(removal.failures.is_empty());

    let recycled_image_path = recycle_image.resolve_path(library.root_path()).unwrap();
    assert_eq!(recycle_bin.calls(), vec![recycled_image_path.clone()]);
    assert!(
        !recycled_image_path.exists(),
        "库内文件应已被回收站假实现删除"
    );
    assert!(referenced_source.is_file(), "外部引用文件不应被触碰");
    assert!(!recycle_bin.calls().contains(&referenced_source));
    assert!(record_by_id(store.as_ref(), recycle_image.id).is_none());
    assert!(record_by_id(store.as_ref(), recycle_ref.id).is_none());
    assert_eq!(all_records(store.as_ref()).len(), 6);

    // 磁盘上已消失的库内文件仍可移出记录，且不会再调用回收站。
    let missing_on_disk = record_by_name(&all_records(store.as_ref()), "nested.png").clone();
    let missing_on_disk_path = missing_on_disk.resolve_path(library.root_path()).unwrap();
    fs::remove_file(&missing_on_disk_path).unwrap();
    assert!(!missing_on_disk_path.exists());
    let removal_missing = organizer::delete_media_files(
        &library,
        store.as_ref(),
        &recycle_bin,
        std::slice::from_ref(&missing_on_disk),
        None,
        &removal_cancel,
    )
    .unwrap();
    assert_eq!(removal_missing.removable_ids, vec![missing_on_disk.id]);
    assert!(removal_missing.failures.is_empty());
    assert_eq!(
        recycle_bin.calls(),
        vec![recycled_image_path],
        "磁盘上不存在的文件不应调用回收站"
    );
    assert!(record_by_id(store.as_ref(), missing_on_disk.id).is_none());
    assert_eq!(all_records(store.as_ref()).len(), 5);

    // ===== 阶段 9：丢失文件检查 =====
    let after_removal = all_records(store.as_ref());
    let will_be_missing = record_by_name(&after_removal, "单张重命名.jpg").clone();
    let will_be_missing_path = will_be_missing.resolve_path(library.root_path()).unwrap();
    assert!(will_be_missing_path.is_file());
    fs::remove_file(&will_be_missing_path).unwrap();
    let missing_records =
        organizer::find_missing_media(&library, store.as_ref(), None, &CancelToken::new()).unwrap();
    assert_eq!(missing_records.len(), 1, "应只报告被删除的那一个文件");
    assert_eq!(missing_records[0].id, will_be_missing.id);
    assert_eq!(missing_records[0].file_name, "单张重命名.jpg");

    // ===== 阶段 10：取消（查重采集时长过程中取消，已测量结果保留且状态一致） =====
    let cancel_folder = library_root.join("取消");
    for name in ["v1.mp4", "v2.mp4", "v3.mp4"] {
        write_file(&cancel_folder.join(name), name.as_bytes());
    }
    let cancel_import = import(
        &library,
        store.as_ref(),
        &ImportRequest {
            source_paths: vec![path_text(&cancel_folder)],
            mode: ImportMode::Copy,
            target_folder: None,
            recursive: true,
        },
        None,
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(cancel_import.imported_count, 3);
    assert_eq!(cancel_import.failed_count, 0);

    let cancel_scope = folder_query("取消", false);
    let cancel_reader =
        DurationTableReader::new(&[("v1.mp4", 5_000), ("v2.mp4", 5_000), ("v3.mp4", 5_000)]);
    let cancel_fingerprinter = ThumbnailNameFingerprinter::new(&[]);
    let cancel = CancelToken::new();
    let trigger_cancel = cancel.clone();
    let cancel_progress = move |value: DuplicateScanProgress| {
        if value.stage == DuplicateScanStage::MeasuringDurations && value.completed >= 1 {
            trigger_cancel.cancel();
        }
    };
    let cancelled_result = scan(
        &library,
        store.as_ref(),
        &cancel_scope,
        &DuplicateScanOptions {
            include_subfolders: false,
            compare_thumbnails: false,
            ..DuplicateScanOptions::default()
        },
        &thumbnails,
        &cancel_fingerprinter,
        &cancel_reader,
        None,
        Some(&cancel_progress),
        &cancel,
    );
    let was_cancelled = matches!(cancelled_result, Err(Error::Cancelled));
    assert!(
        was_cancelled,
        "取消令牌触发后查重应返回 Error::Cancelled，实际：{cancelled_result:?}"
    );
    assert!(cancel.is_cancelled());
    assert_eq!(
        cancel_reader.calls().len(),
        1,
        "取消后不应继续读取剩余视频的时长"
    );
    let cancel_records = store.query_media(&cancel_scope).unwrap();
    assert_eq!(cancel_records.len(), 3);
    let stored_metadata: Vec<Option<MediaMetadata>> = cancel_records
        .iter()
        .map(|record| store.get_metadata(record.id).unwrap())
        .collect();
    assert_eq!(
        stored_metadata.iter().filter(|row| row.is_some()).count(),
        1,
        "取消前已完成的时长应写入数据库"
    );
    let saved_metadata = stored_metadata.iter().flatten().next().unwrap();
    assert_eq!(saved_metadata.duration_ms, Some(5_000));
    assert_eq!(
        store.count_videos_without_metadata(&cancel_scope).unwrap(),
        2,
        "剩余两个视频应保持未分析状态"
    );
    for record in &cancel_records {
        assert!(
            record.resolve_path(library.root_path()).unwrap().is_file(),
            "取消不应改动媒体文件"
        );
    }
}

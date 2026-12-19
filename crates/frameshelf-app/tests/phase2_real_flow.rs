//! Phase 2 真实实现冒烟流程测试：使用 `frameshelf-media` 与 `frameshelf-platform-win`
//! 的真实实现跑通「导入 → 查询 → 重命名 → 缩略图 → 查重 → 移出」主流程。
//!
//! - 源媒体用 PATH 中的 `ffmpeg` 生成：两个内容完全相同的短视频（生成一个再复制一份）、
//!   一个画面不同的视频、一张 JPEG；`ffmpeg` 不存在时打印中文说明并直接返回（视为跳过）。
//! - `MediaInfoReader` 的动态库路径取环境变量 `FRAMESHELF_MEDIAINFO_DLL`，没有时尝试本机
//!   NuGet 缓存（`%USERPROFILE%\.nuget\packages\mediainfo.core.native\**\runtimes\win-x64\native\libmediainfo.dll`）；
//!   找不到时打印中文说明并跳过。
//! - 缩略图生成器按旧版顺序接线：Shell → 视频 ffmpeg / 图片 Skia。
//! - `delete_media_files` 使用真实 `WindowsRecycleBin`：只把临时目录中的文件送入本机回收站，
//!   绝不触碰仓库文件或用户数据。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use frameshelf_core::CancelToken;
use frameshelf_core::models::{
    DuplicateGroup, DuplicateGroupVisualKind, DuplicateScanOptions, ImportMode, ImportRequest,
    MediaLocationKind, MediaQuery,
};
use frameshelf_core::services::duplicate_scan::scan;
use frameshelf_core::services::import::import;
use frameshelf_core::services::library::{self, open_store};
use frameshelf_core::services::organizer;
use frameshelf_core::services::playback::MediaPlaybackCoordinator;
use frameshelf_core::services::thumbnails::ThumbnailService;
use frameshelf_core::traits::LibraryBackend;
use frameshelf_media::{
    FfmpegThumbnailGenerator, MEDIAINFO_DLL_ENV, MediaInfoReader, SkiaImageThumbnailGenerator,
    SkiaThumbnailFingerprinter,
};
use frameshelf_platform_win::{ShellThumbnailGenerator, WindowsRecycleBin};

fn ffmpeg_available() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// 用 PATH 中的 ffmpeg 生成一个文件；失败时带上 stderr 直接 panic（ffmpeg 缺失已提前跳过）。
fn run_ffmpeg(output: &Path, args: &[&str]) {
    let result = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .arg(output)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .expect("应能启动 PATH 中的 ffmpeg");
    assert!(
        result.status.success(),
        "ffmpeg 生成 {} 失败（{}）：{}",
        output.display(),
        result.status,
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(
        output.is_file(),
        "ffmpeg 未写出预期的文件：{}",
        output.display()
    );
}

/// 判断路径是否为 NuGet 包里的 `runtimes\win-x64\native\libmediainfo.dll`。
fn is_win_x64_native_mediainfo(path: &Path) -> bool {
    let Some(native) = path.parent() else {
        return false;
    };
    let Some(win_x64) = native.parent() else {
        return false;
    };
    let Some(runtimes) = win_x64.parent() else {
        return false;
    };
    path.file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("libmediainfo.dll"))
        && native
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("native"))
        && win_x64
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("win-x64"))
        && runtimes
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("runtimes"))
}

fn collect_mediainfo_dlls(directory: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            collect_mediainfo_dlls(&path, found);
        } else if is_win_x64_native_mediainfo(&path) {
            found.push(path);
        }
    }
}

fn find_mediainfo_dll() -> Option<PathBuf> {
    if let Some(value) = std::env::var_os(MEDIAINFO_DLL_ENV) {
        let path = PathBuf::from(value);
        if path.is_file() {
            return Some(path);
        }
    }

    let profile = std::env::var_os("USERPROFILE")?;
    let package_root = PathBuf::from(profile)
        .join(".nuget")
        .join("packages")
        .join("mediainfo.core.native");
    let mut candidates = Vec::new();
    collect_mediainfo_dlls(&package_root, &mut candidates);
    candidates.sort();
    candidates.pop()
}

/// 从 JPEG 字节流解析图像宽高（查找 SOF 标记段）。
fn jpeg_dimensions(bytes: &[u8]) -> Option<(u16, u16)> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut index = 2;
    while index + 1 < bytes.len() {
        if bytes[index] != 0xFF {
            index += 1;
            continue;
        }
        let marker = bytes[index + 1];
        index += 2;
        match marker {
            0xD8 | 0xD9 | 0x01 | 0xD0..=0xD7 => continue,
            _ => {}
        }
        if index + 1 >= bytes.len() {
            break;
        }
        let length = u16::from_be_bytes([bytes[index], bytes[index + 1]]) as usize;
        if length < 2 {
            break;
        }
        let is_sof = matches!(
            marker,
            0xC0 | 0xC1
                | 0xC2
                | 0xC3
                | 0xC5
                | 0xC6
                | 0xC7
                | 0xC9
                | 0xCA
                | 0xCB
                | 0xCD
                | 0xCE
                | 0xCF
        );
        if is_sof {
            if index + 7 > bytes.len() {
                return None;
            }
            let height = u16::from_be_bytes([bytes[index + 3], bytes[index + 4]]);
            let width = u16::from_be_bytes([bytes[index + 5], bytes[index + 6]]);
            return Some((width, height));
        }
        index += length;
    }
    None
}

fn group_names(group: &DuplicateGroup) -> Vec<String> {
    group
        .items
        .iter()
        .map(|item| item.record.file_name.clone())
        .collect()
}

#[test]
fn real_implementations_smoke_the_phase2_flow() {
    if !ffmpeg_available() {
        eprintln!("跳过 phase2_real_flow：PATH 中未找到可用的 ffmpeg，无法生成测试媒体");
        return;
    }

    let Some(mediainfo_dll) = find_mediainfo_dll() else {
        eprintln!(
            "跳过 phase2_real_flow：未在环境变量 {MEDIAINFO_DLL_ENV} 或本机 NuGet 缓存中找到 libmediainfo.dll"
        );
        return;
    };
    eprintln!("使用 MediaInfo 动态库：{}", mediainfo_dll.display());
    let media_info = MediaInfoReader::new(&mediainfo_dll).expect("应能加载找到的 libmediainfo.dll");

    // ===== 准备临时资源库与真实媒体源文件 =====
    let workspace = tempfile::tempdir().unwrap();
    let library_root = workspace.path().join("Library");
    let library = library::create(&library_root.to_string_lossy(), "Phase2 真实流程库").unwrap();
    let store = open_store(&library).unwrap();

    let source_folder = workspace.path().join("sources").join("源");
    fs::create_dir_all(&source_folder).unwrap();

    let identical_source = source_folder.join("identical.mp4");
    run_ffmpeg(
        &identical_source,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x240:rate=25:duration=2",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
        ],
    );
    let identical_copy_source = source_folder.join("identical-copy.mp4");
    fs::copy(&identical_source, &identical_copy_source).unwrap();

    let different_source = source_folder.join("different.mp4");
    run_ffmpeg(
        &different_source,
        &[
            "-f",
            "lavfi",
            "-i",
            "smptebars=size=320x240:rate=25:duration=2",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
        ],
    );

    let photo_source = source_folder.join("photo.jpg");
    run_ffmpeg(
        &photo_source,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=800x600:rate=1:duration=1",
            "-frames:v",
            "1",
            "-q:v",
            "2",
        ],
    );

    // ===== 导入 =====
    let import_request = ImportRequest {
        source_paths: vec![source_folder.to_string_lossy().into_owned()],
        mode: ImportMode::Copy,
        target_folder: Some("导入".to_string()),
        recursive: true,
    };
    let import_result = import(
        &library,
        store.as_ref(),
        &import_request,
        None,
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(import_result.imported_count, 4);
    assert_eq!(import_result.skipped_count, 0);
    assert_eq!(import_result.failed_count, 0);
    assert!(import_result.errors.is_empty());

    let imported = store.query_media(&MediaQuery::default()).unwrap();
    assert_eq!(imported.len(), 4);
    assert_eq!(
        imported
            .iter()
            .map(|record| record.file_name.as_str())
            .collect::<Vec<_>>(),
        vec![
            "different.mp4",
            "identical-copy.mp4",
            "identical.mp4",
            "photo.jpg"
        ]
    );
    for record in &imported {
        assert_eq!(record.location_kind, MediaLocationKind::Library);
        assert!(
            record.resolve_path(library.root_path()).is_file(),
            "导入后磁盘上应存在 {}",
            record.stored_path
        );
    }

    // ===== 查询 =====
    let folder_query = MediaQuery {
        location_kind: Some(MediaLocationKind::Library),
        folder: Some("导入\\源".to_string()),
        include_subfolders: false,
        ..MediaQuery::default()
    };
    assert_eq!(store.query_media(&folder_query).unwrap().len(), 4);
    assert_eq!(store.count_media(&folder_query).unwrap(), 4);
    let search_query = MediaQuery {
        search_text: Some("identical".to_string()),
        ..MediaQuery::default()
    };
    assert_eq!(
        store
            .query_media(&search_query)
            .unwrap()
            .iter()
            .map(|record| record.file_name.as_str())
            .collect::<Vec<_>>(),
        vec!["identical-copy.mp4", "identical.mp4"]
    );

    // ===== 重命名 =====
    let photo_record = imported
        .iter()
        .find(|record| record.file_name == "photo.jpg")
        .expect("应导入 photo.jpg")
        .clone();
    let rename_cancel = CancelToken::new();
    let renamed_relative = organizer::rename_media(
        &library,
        store.as_ref(),
        &photo_record,
        "封面",
        &rename_cancel,
    )
    .unwrap();
    let expected_relative = Path::new("导入")
        .join("源")
        .join("封面.jpg")
        .to_string_lossy()
        .into_owned();
    assert_eq!(renamed_relative, expected_relative);
    assert!(
        !library_root
            .join("导入")
            .join("源")
            .join("photo.jpg")
            .exists()
    );
    assert!(
        library_root
            .join("导入")
            .join("源")
            .join("封面.jpg")
            .is_file()
    );
    let records_after_rename = store.query_media(&MediaQuery::default()).unwrap();
    let renamed_photo = records_after_rename
        .iter()
        .find(|record| record.id == photo_record.id)
        .expect("重命名后记录应保留");
    assert_eq!(renamed_photo.file_name, "封面.jpg");
    assert_eq!(renamed_photo.stored_path, expected_relative);

    // ===== 缩略图（旧版接线顺序：Shell → 视频 ffmpeg / 图片 Skia） =====
    let thumbnails = ThumbnailService::new_with_kind_generators(
        Arc::new(ShellThumbnailGenerator::new()),
        Arc::new(FfmpegThumbnailGenerator::new()),
        Arc::new(SkiaImageThumbnailGenerator::new()),
        Arc::new(MediaPlaybackCoordinator::new()),
        0,
    );
    let thumbnail_cancel = CancelToken::new();
    for record in &records_after_rename {
        let thumbnail = thumbnails
            .get_thumbnail(&library, record, &thumbnail_cancel)
            .unwrap()
            .unwrap_or_else(|| panic!("应为 {} 生成缩略图", record.file_name));
        assert_eq!(
            thumbnail,
            library
                .thumbnail_directory()
                .join(format!("{}.jpg", record.id)),
            "缩略图路径应为 <id>.jpg"
        );
        let bytes = fs::read(&thumbnail).unwrap();
        assert!(
            bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF,
            "缩略图 {} 应为 JPEG（FF D8 FF），实际前几字节：{:02X?}",
            record.file_name,
            &bytes[..bytes.len().min(4)]
        );
        let (width, height) = jpeg_dimensions(&bytes)
            .unwrap_or_else(|| panic!("无法解析 {} 的 JPEG 尺寸", record.file_name));
        assert!(width > 0 && height > 0, "缩略图尺寸应有效");
        assert!(
            width <= 480 && height <= 480,
            "缩略图 {} 尺寸 {width}x{height} 超过 480",
            record.file_name
        );
    }

    // ===== 查重 =====
    let scan_scope = MediaQuery {
        location_kind: Some(MediaLocationKind::Library),
        folder: Some(String::new()),
        include_subfolders: true,
        ..MediaQuery::default()
    };
    let scan_options = DuplicateScanOptions {
        tolerance_ms: 1_000,
        include_subfolders: true,
        compare_thumbnails: true,
    };
    let fingerprinter = SkiaThumbnailFingerprinter::new();
    let scan_result = scan(
        &library,
        store.as_ref(),
        &scan_scope,
        &scan_options,
        &thumbnails,
        &fingerprinter,
        &media_info,
        None,
        None,
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(scan_result.video_count, 3);
    assert_eq!(scan_result.compared_count, 3);
    assert_eq!(scan_result.unreadable_count, 0);
    assert_eq!(scan_result.missing_count, 0);
    assert_eq!(scan_result.fingerprinted_count, 3);
    assert_eq!(scan_result.fingerprint_missing_count, 0);
    assert!(scan_result.compared_thumbnails);
    assert_eq!(
        scan_result.groups.len(),
        2,
        "应分为相同画面的副本组与画面不同的单独组：{:#?}",
        scan_result.groups
    );

    let same_picture = scan_result
        .groups
        .iter()
        .find(|group| group.visual_kind == DuplicateGroupVisualKind::SamePicture)
        .expect("应存在相同画面的副本组");
    let mut same_names = group_names(same_picture);
    same_names.sort();
    assert_eq!(
        same_names,
        vec![
            "identical-copy.mp4".to_string(),
            "identical.mp4".to_string()
        ]
    );
    let single_picture = scan_result
        .groups
        .iter()
        .find(|group| group.visual_kind == DuplicateGroupVisualKind::SinglePicture)
        .expect("画面不同的视频应单独成组");
    assert_eq!(
        group_names(single_picture),
        vec!["different.mp4".to_string()]
    );

    // ===== 移出（真实 WindowsRecycleBin，只操作临时目录） =====
    let records_before_removal = store.query_media(&MediaQuery::default()).unwrap();
    let remove_record = records_before_removal
        .iter()
        .find(|record| record.file_name == "identical-copy.mp4")
        .expect("应存在 identical-copy.mp4")
        .clone();
    let original_path = remove_record.resolve_path(library.root_path());
    assert!(original_path.is_file());
    let recycle_bin = WindowsRecycleBin::new();
    let removal = organizer::delete_media_files(
        &library,
        store.as_ref(),
        &recycle_bin,
        std::slice::from_ref(&remove_record),
        None,
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(removal.removable_ids, vec![remove_record.id]);
    assert!(
        removal.failures.is_empty(),
        "送入回收站不应失败：{:?}",
        removal.failures
    );
    assert!(
        !original_path.exists(),
        "移出后原路径文件应消失（已送入回收站）"
    );
    let remaining = store.query_media(&MediaQuery::default()).unwrap();
    assert_eq!(remaining.len(), 3);
    assert!(remaining.iter().all(|record| record.id != remove_record.id));
    assert!(
        remaining
            .iter()
            .any(|record| record.file_name == "identical.mp4")
    );
}

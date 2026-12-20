//! Phase 6 架构边界检查（P5-20）：核心层不依赖 Windows/Rune 平台 API，
//! 提供媒体源抽象并保持核心模型可序列化。

use std::fs;
use std::path::Path;

use frameshelf_core::models::{Library, MediaKind, MediaLocationKind, MediaRecord};
use frameshelf_core::traits::{LocalMediaSource, MediaLocation, MediaSource};

const TS: &str = "2026-01-01T00:00:00.0000000+00:00";

fn record(location_kind: MediaLocationKind, stored_path: &str) -> MediaRecord {
    MediaRecord {
        id: 1,
        location_kind,
        stored_path: stored_path.to_string(),
        folder: String::new(),
        file_name: "a.jpg".to_string(),
        kind: MediaKind::Image,
        size_bytes: 1,
        last_write_time: TS.to_string(),
        imported_at: TS.to_string(),
        rating: 0,
    }
}

#[test]
fn core_manifest_has_no_platform_or_ui_dependencies() {
    let manifest = include_str!("../Cargo.toml");
    for forbidden in [
        "windows =",
        "windows-core",
        "rune =",
        "frameshelf-ui",
        "frameshelf-media",
        "frameshelf-platform-win",
        "axum",
        "reqwest",
        "tokio",
    ] {
        assert!(
            !manifest.contains(forbidden),
            "frameshelf-core Cargo.toml must not depend on {forbidden:?}"
        );
    }
}

#[test]
fn core_sources_do_not_import_windows_or_rune_apis() {
    let source_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut offenders = Vec::new();
    collect_source_files(&source_root, &mut offenders);
    let mut checked = 0usize;
    for path in offenders {
        let text = fs::read_to_string(&path).unwrap_or_default();
        checked += 1;
        for (line_no, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
                continue;
            }
            if trimmed.contains("use windows::")
                || trimmed.contains("windows::Win32")
                || trimmed.contains("use rune::")
                || trimmed.contains("rune::")
            {
                panic!(
                    "core source {}:{} references platform/UI API: {}",
                    path.display(),
                    line_no + 1,
                    trimmed
                );
            }
        }
    }
    assert!(checked > 0, "expected to scan core source files");
}

fn collect_source_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_source_files(&path, out);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

#[test]
fn local_media_source_resolves_library_and_referenced_records() {
    let root = std::env::temp_dir().join("FrameShelfArchitectureTest");
    let library = Library::new(root.to_string_lossy().into_owned(), "测试库");
    let source = LocalMediaSource;

    let library_record = record(MediaLocationKind::Library, "旅行\\a.jpg");
    let resolved = source.resolve(&library, &library_record);
    let expected = std::path::PathBuf::from(library.root_path())
        .join("旅行")
        .join("a.jpg");
    assert_eq!(resolved, MediaLocation::Local(expected));

    let referenced_path = r"C:\Media\ref.jpg";
    let referenced = record(MediaLocationKind::Referenced, referenced_path);
    let resolved = source.resolve(&library, &referenced);
    assert_eq!(
        resolved,
        MediaLocation::Local(std::path::PathBuf::from(referenced_path))
    );
}

#[test]
fn media_location_round_trips_through_serde() {
    for location in [
        MediaLocation::Local(std::path::PathBuf::from(r"C:\Library\a.jpg")),
        MediaLocation::Remote("http://192.168.1.2:8080/media/1".to_string()),
    ] {
        let json = serde_json::to_string(&location).unwrap();
        let back: MediaLocation = serde_json::from_str(&json).unwrap();
        assert_eq!(back, location);
    }
}

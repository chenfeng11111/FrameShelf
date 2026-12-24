//! 架构边界检查：核心层不依赖 Windows/Rune 平台 API。

use std::fs;
use std::path::Path;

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

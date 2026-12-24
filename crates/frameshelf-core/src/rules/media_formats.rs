//! 受支持的图片与视频扩展名，由扫描器、导入器和文件对话框共用。

// 媒体类型直接使用 `models` 中的定义，这里只做 re-export。
pub use crate::models::MediaKind;

/// 受支持的图片扩展名（均为小写、带前导点）。匹配时忽略大小写。
pub const IMAGE_EXTENSIONS: &[&str] = &[
    ".jpg", ".jpeg", ".jfif", ".png", ".gif", ".bmp", ".webp", ".tif", ".tiff", ".avif", ".heic",
    ".heif",
];

/// 受支持的视频扩展名（均为小写、带前导点）。匹配时忽略大小写。
pub const VIDEO_EXTENSIONS: &[&str] = &[
    ".mp4", ".m4v", ".mkv", ".avi", ".mov", ".wmv", ".flv", ".webm", ".mpg", ".mpeg", ".ts",
    ".m2ts", ".3gp", ".ogv",
];

/// 可以包含多帧的图片格式。预览会逐帧播放，而不是只显示第一帧。
pub const ANIMATED_IMAGE_EXTENSIONS: &[&str] = &[".gif", ".webp", ".png", ".avif"];

/// 内置预览解码器（Skia：PNG / GIF / JPEG / BMP / WBMP / ICO）能够直接解码的图片扩展名。
///
/// 其余受支持的图片格式（WebP / AVIF / HEIC / TIFF）可以导入，也能通过 Shell 生成缩略图，
/// 但预览无法直接解码，只能回退到缩略图。
pub const PREVIEW_DECODABLE_IMAGE_EXTENSIONS: &[&str] =
    &[".jpg", ".jpeg", ".jfif", ".png", ".gif", ".bmp"];

/// 返回路径对应的媒体类型；扩展名不受支持时返回 `None`。
///
/// 旧版在参数为 `null` 时会抛出空引用异常；这里参数为 `&str`，没有 `null`。扩展名的判定与
/// Windows 上的 `Path.GetExtension` 一致：扩展名取自路径最后一个段中最后一个 `.` 起的部分，
/// 以 `.` 结尾的名称没有扩展名，`.` 前有目录分隔符（`\` 或 `/`）时也不算扩展名。
pub fn get_kind(file_path: &str) -> Option<MediaKind> {
    let extension = extension(file_path);

    if contains_ignore_case(IMAGE_EXTENSIONS, extension) {
        Some(MediaKind::Image)
    } else if contains_ignore_case(VIDEO_EXTENSIONS, extension) {
        Some(MediaKind::Video)
    } else {
        None
    }
}

/// 当文件为可能包含动画的图片格式时返回 `true`。
pub fn supports_animation(file_path: &str) -> bool {
    contains_ignore_case(ANIMATED_IMAGE_EXTENSIONS, extension(file_path))
}

/// 当内置预览解码器能直接解码该图片时返回 `true`；否则预览回退到缩略图。
pub fn supports_preview_decode(file_path: &str) -> bool {
    contains_ignore_case(PREVIEW_DECODABLE_IMAGE_EXTENSIONS, extension(file_path))
}

/// 为文件选择对话框构建筛选字符串（旧版用于 `Microsoft.Win32.OpenFileDialog`）。
///
/// 扩展名按声明顺序排列；旧版遍历 `HashSet` 的顺序没有契约保证，此处固定为声明顺序，使输出
/// 确定、便于测试。
pub fn build_open_file_filter() -> String {
    let media = IMAGE_EXTENSIONS
        .iter()
        .chain(VIDEO_EXTENSIONS.iter())
        .copied()
        .collect::<Vec<_>>();

    format!(
        "媒体文件|{}|图片|{}|视频|{}|所有文件|*.*",
        join_patterns(&media),
        join_patterns(IMAGE_EXTENSIONS),
        join_patterns(VIDEO_EXTENSIONS)
    )
}

fn join_patterns(extensions: &[&str]) -> String {
    extensions
        .iter()
        .map(|extension| format!("*{extension}"))
        .collect::<Vec<_>>()
        .join(";")
}

fn contains_ignore_case(extensions: &[&str], extension: &str) -> bool {
    extensions
        .iter()
        .any(|candidate| candidate.eq_ignore_ascii_case(extension))
}

/// 与 Windows 上 .NET 的 `Path.GetExtension` 行为一致的扩展名提取。
fn extension(file_path: &str) -> &str {
    let bytes = file_path.as_bytes();
    let Some(last) = bytes.len().checked_sub(1) else {
        return "";
    };

    let mut index = bytes.len();

    while index > 0 {
        index -= 1;

        match bytes[index] {
            b'.' => {
                return if index != last {
                    &file_path[index..]
                } else {
                    ""
                };
            }
            b'\\' | b'/' => return "",
            _ => {}
        }
    }

    ""
}

#[cfg(test)]
mod tests {
    use super::{
        ANIMATED_IMAGE_EXTENSIONS, IMAGE_EXTENSIONS, MediaKind, PREVIEW_DECODABLE_IMAGE_EXTENSIONS,
        VIDEO_EXTENSIONS, build_open_file_filter, get_kind, supports_animation,
        supports_preview_decode,
    };

    #[test]
    fn preview_decodable_extensions_cover_the_builtin_decoders() {
        for file_name in ["a.jpg", "A.JPEG", "a.jfif", "a.png", "a.gif", "a.bmp"] {
            assert!(supports_preview_decode(file_name), "{file_name}");
        }
        // 受支持但只能回退到缩略图的格式。
        for file_name in ["a.webp", "a.avif", "a.heic", "a.heif", "a.tif", "a.tiff"] {
            assert!(get_kind(file_name) == Some(MediaKind::Image), "{file_name}");
            assert!(!supports_preview_decode(file_name), "{file_name}");
        }
        assert!(!supports_preview_decode("clip.mp4"));
        assert!(!supports_preview_decode(""));
        assert!(PREVIEW_DECODABLE_IMAGE_EXTENSIONS.len() <= IMAGE_EXTENSIONS.len());
        // 预览只有在“内置解码器可解码”时才尝试逐帧播放。
        for extension in ANIMATED_IMAGE_EXTENSIONS {
            let file_name = format!("file{extension}");
            assert!(
                !supports_preview_decode(&file_name) || supports_animation(&file_name),
                "{extension}"
            );
        }
    }

    #[test]
    fn animation_support_follows_the_extension() {
        let cases = [
            ("animation.gif", true),
            ("ANIMATION.GIF", true),
            ("animation.webp", true),
            ("animation.png", true),
            ("animation.avif", true),
            ("photo.jpg", false),
            ("photo.heic", false),
            ("clip.mp4", false),
            ("without-extension", false),
        ];

        for (file_name, expected) in cases {
            assert_eq!(supports_animation(file_name), expected, "{file_name}");
        }
    }

    #[test]
    fn kind_is_detected_from_supported_extensions_without_case() {
        assert_eq!(get_kind("photo.jpg"), Some(MediaKind::Image));
        assert_eq!(get_kind("PHOTO.JPEG"), Some(MediaKind::Image));
        assert_eq!(get_kind("photo.HeIf"), Some(MediaKind::Image));
        assert_eq!(get_kind("clip.mp4"), Some(MediaKind::Video));
        assert_eq!(get_kind("CLIP.MKV"), Some(MediaKind::Video));
        assert_eq!(get_kind("archive.3GP"), Some(MediaKind::Video));
        assert_eq!(get_kind("cover.webp"), Some(MediaKind::Image));
    }

    #[test]
    fn unsupported_or_missing_extensions_have_no_kind() {
        assert_eq!(get_kind("notes.txt"), None);
        assert_eq!(get_kind("without-extension"), None);
        assert_eq!(get_kind(""), None);
        assert_eq!(get_kind("photo."), None);
        assert_eq!(get_kind("photo.jpg."), None);
        assert_eq!(get_kind("folder.jpg/notes"), None);
        assert_eq!(get_kind("folder.jpg\\notes"), None);
    }

    #[test]
    fn extension_lookup_matches_windows_path_rules() {
        assert_eq!(get_kind("folder/photo.jpg"), Some(MediaKind::Image));
        assert_eq!(get_kind("C:\\photos\\clip.mp4"), Some(MediaKind::Video));
        assert_eq!(get_kind(".gif"), Some(MediaKind::Image));
        assert_eq!(get_kind("photo.jpg:stream"), None);
        assert_eq!(get_kind("photo.jpg;extra"), None);
    }

    #[test]
    fn animation_support_handles_paths_and_blank_input() {
        assert!(supports_animation("C:\\photos\\anim.GIF"));
        assert!(supports_animation("folder/anim.avif"));
        assert!(!supports_animation(""));
        assert!(!supports_animation("anim.png.bak"));
        assert!(!supports_animation("anim.apng"));
    }

    #[test]
    fn extension_lists_match_the_legacy_sets() {
        assert_eq!(IMAGE_EXTENSIONS.len(), 12);
        assert_eq!(VIDEO_EXTENSIONS.len(), 14);
        assert_eq!(
            ANIMATED_IMAGE_EXTENSIONS,
            &[".gif", ".webp", ".png", ".avif"]
        );

        for extension in IMAGE_EXTENSIONS {
            assert_eq!(
                get_kind(&format!("file{extension}")),
                Some(MediaKind::Image)
            );
        }

        for extension in VIDEO_EXTENSIONS {
            assert_eq!(
                get_kind(&format!("file{extension}")),
                Some(MediaKind::Video)
            );
        }

        for extension in ANIMATED_IMAGE_EXTENSIONS {
            assert!(supports_animation(&format!("file{extension}")));
        }
    }

    #[test]
    fn open_file_filter_joins_all_patterns() {
        assert_eq!(
            build_open_file_filter(),
            concat!(
                "媒体文件|*.jpg;*.jpeg;*.jfif;*.png;*.gif;*.bmp;*.webp;*.tif;*.tiff;*.avif;",
                "*.heic;*.heif;*.mp4;*.m4v;*.mkv;*.avi;*.mov;*.wmv;*.flv;*.webm;*.mpg;",
                "*.mpeg;*.ts;*.m2ts;*.3gp;*.ogv",
                "|图片|*.jpg;*.jpeg;*.jfif;*.png;*.gif;*.bmp;*.webp;*.tif;*.tiff;*.avif;",
                "*.heic;*.heif",
                "|视频|*.mp4;*.m4v;*.mkv;*.avi;*.mov;*.wmv;*.flv;*.webm;*.mpg;*.mpeg;*.ts;",
                "*.m2ts;*.3gp;*.ogv",
                "|所有文件|*.*"
            )
        );
    }
}

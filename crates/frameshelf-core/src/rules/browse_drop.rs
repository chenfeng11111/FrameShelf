//! 决定来自应用外部的拖放操作中哪些路径可以由浏览区导入。
//!
//! 路径是文件夹时可用，导入扫描器会在其中查找媒体；路径是文件时，其扩展名必须是受支持的图片
//! 或视频格式（见 [`super::media_formats`]）。

use super::media_formats::get_kind;
use std::collections::HashSet;
use std::path::Path;

/// 返回可以导入的路径，按拖放顺序排列且不含重复项。
///
/// 规则与旧版一致：
/// - 空项（`None`）和去掉首尾空白后为空的路径被忽略；
/// - 路径会先去掉首尾空白，返回的也是去掉空白后的形式；
/// - 重复项按忽略大小写判断，只保留第一次出现的路径；
/// - 文件夹总是被接受（导入器会遍历它，并在其中没有任何受支持文件时给出提示，这比静默拒绝
///   该拖放要好）；
/// - 文件仅在扩展名属于受支持的图片或视频格式时被接受；不存在或无法访问的路径被拒绝。
///
/// 旧版参数可以为 `null` 并返回空列表；这里传入空迭代器即可。也不能在列表中表示 `null`
/// 集合本身，但每个元素仍可传 `None`。
pub fn accepted_paths<I, S>(dropped_paths: I) -> Vec<String>
where
    I: IntoIterator<Item = Option<S>>,
    S: AsRef<str>,
{
    let mut accepted = Vec::new();

    // Explorer 常把同一个文件两次放进拖放负载中，而把一个文件夹连同它里面的某个文件一起
    // 拖入时，那个文件也会被重复导入。导入器同样会去掉重复项，但拖放提示会把它们算进去。
    let mut seen = HashSet::new();

    for dropped_path in dropped_paths {
        let Some(dropped_path) = dropped_path else {
            continue;
        };

        let path = dropped_path.as_ref().trim();

        if path.is_empty() || !seen.insert(path.to_lowercase()) {
            continue;
        }

        if is_importable(path) {
            accepted.push(path.to_owned());
        }
    }

    accepted
}

fn is_importable(path: &str) -> bool {
    // 任何文件夹都按原样接受：导入器会遍历它，并在其中没有任何受支持文件时给出提示，
    // 这比静默拒绝该拖放要好。旧版捕获畸形路径引发的异常并返回 false；Rust 的
    // `is_dir` / `is_file` 在元数据读取失败时本身返回 false。
    let candidate = Path::new(path);

    candidate.is_dir() || (candidate.is_file() && get_kind(path).is_some())
}

#[cfg(test)]
mod tests {
    use super::accepted_paths;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempWorkspace {
        root: PathBuf,
    }

    impl TempWorkspace {
        fn new() -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);

            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |duration| duration.as_nanos());
            let root = std::env::temp_dir().join(format!(
                "frameshelf_browse_drop_{}_{}_{}",
                std::process::id(),
                nanos,
                id
            ));

            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).expect("temp workspace should be created");

            Self { root }
        }

        fn create_file(&self, relative: &str, content: &str) -> String {
            let path = self.root.join(relative);

            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("parent folder should be created");
            }

            fs::write(&path, content).expect("file should be written");
            path.to_string_lossy().into_owned()
        }

        fn create_dir(&self, relative: &str) -> String {
            let path = self.root.join(relative);
            fs::create_dir_all(&path).expect("folder should be created");
            path.to_string_lossy().into_owned()
        }

        fn combine(&self, relative: &str) -> String {
            self.root.join(relative).to_string_lossy().into_owned()
        }
    }

    impl Drop for TempWorkspace {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn only_supported_files_and_folders_are_accepted() {
        let workspace = TempWorkspace::new();
        let image = workspace.create_file("a.jpg", "image");
        let video = workspace.create_file("clips/b.mp4", "video");
        let _text = workspace.create_file("notes.txt", "text");
        let folder = workspace.create_dir("相册");
        let missing = workspace.combine("missing.jpg");

        let accepted = accepted_paths([
            Some(image.as_str()),
            Some(video.as_str()),
            Some(_text.as_str()),
            Some(folder.as_str()),
            Some(missing.as_str()),
        ]);

        // 文件夹总是被接受：导入器会遍历它，因此即使文件夹本身不是媒体文件，
        // 其中的媒体也能被找到。
        assert_eq!(accepted, vec![image, video, folder]);
    }

    #[test]
    fn duplicates_and_blank_entries_are_ignored() {
        let workspace = TempWorkspace::new();
        let image = workspace.create_file("a.jpg", "image");

        let accepted = accepted_paths([
            Some(image.clone()),
            Some(image.to_uppercase()),
            Some(format!(" {image} ")),
            Some(String::new()),
            Some("   ".to_owned()),
            None,
        ]);

        assert_eq!(accepted, vec![image]);
    }

    #[test]
    fn empty_or_blank_payloads_are_rejected() {
        assert!(accepted_paths(Vec::<Option<String>>::new()).is_empty());
        assert!(
            accepted_paths([
                None,
                Some(String::new()),
                Some("   ".to_owned()),
                Some("\t\n".to_owned()),
            ])
            .is_empty()
        );
    }

    #[test]
    fn unsupported_missing_and_malformed_paths_are_rejected() {
        let workspace = TempWorkspace::new();
        let image = workspace.create_file("a.jpg", "image");
        let text = workspace.create_file("notes.txt", "text");
        let no_extension = workspace.create_file("README", "text");
        let missing = workspace.combine("missing.png");
        let missing_folder = workspace.combine("missing-folder");
        let malformed = format!("{}{}", image, '\0');

        let accepted = accepted_paths([
            Some(text.as_str()),
            Some(no_extension.as_str()),
            Some(missing.as_str()),
            Some(missing_folder.as_str()),
            Some(malformed.as_str()),
        ]);

        assert!(accepted.is_empty());
    }

    #[test]
    fn files_are_matched_without_case_and_directories_always_win() {
        let workspace = TempWorkspace::new();
        let upper_image = workspace.create_file("PHOTO.JPG", "image");
        let upper_video = workspace.create_file("CLIP.MKV", "video");
        let folder_like_file_name = workspace.create_dir("album.jpg");

        let accepted = accepted_paths([
            Some(upper_image.as_str()),
            Some(upper_video.as_str()),
            Some(folder_like_file_name.as_str()),
        ]);

        assert_eq!(
            accepted,
            vec![upper_image, upper_video, folder_like_file_name]
        );
    }

    #[test]
    fn paths_are_trimmed_before_checking_and_returning() {
        let workspace = TempWorkspace::new();
        let image = workspace.create_file("a.jpg", "image");
        let padded = format!("  {image}\t");

        let accepted = accepted_paths([Some(padded.as_str())]);

        assert_eq!(accepted, vec![image]);
    }

    #[test]
    fn duplicates_keep_the_first_spelling() {
        let workspace = TempWorkspace::new();
        let image = workspace.create_file("a.jpg", "image");
        let upper = image.to_uppercase();

        let accepted = accepted_paths([
            Some(format!(" {upper} ")),
            Some(image.clone()),
            Some(upper.clone()),
        ]);

        assert_eq!(accepted, vec![upper]);
    }
}

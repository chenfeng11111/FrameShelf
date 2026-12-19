//! 「无能力」实现：对应旧版的 `NullThumbnailService` / `NullMetadataService`。
//!
//! 用于在没有真实生成器或读取器的环境（纯逻辑测试、未安装 MediaInfo 等）下让服务照常运行。

use std::path::Path;

use crate::cancel::CancelToken;
use crate::error::Result;
use crate::models::{MediaKind, MediaMetadata};
use crate::traits::{ThumbnailGenerator, ThumbnailRequest};

/// 永远不生成缩略图的生成器。
#[derive(Debug, Clone, Copy, Default)]
pub struct NullThumbnailGenerator;

impl ThumbnailGenerator for NullThumbnailGenerator {
    fn name(&self) -> &'static str {
        "null"
    }

    fn try_generate(&self, _request: &ThumbnailRequest, cancel: &CancelToken) -> Result<bool> {
        cancel.check()?;
        Ok(false)
    }
}

/// 永远读不到元数据的读取器。
#[derive(Debug, Clone, Copy, Default)]
pub struct NullMetadataReader;

impl crate::traits::MetadataReader for NullMetadataReader {
    fn extract(
        &self,
        _file_path: &Path,
        _kind: MediaKind,
        cancel: &CancelToken,
    ) -> Result<Option<MediaMetadata>> {
        cancel.check()?;
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::traits::MetadataReader;
    use std::path::PathBuf;

    #[test]
    fn null_generator_reports_failure() {
        let request = ThumbnailRequest {
            source_path: PathBuf::from("clip.mp4"),
            destination_path: PathBuf::from("1.jpg"),
            kind: MediaKind::Video,
            ffmpeg_path: None,
        };
        let cancel = CancelToken::new();
        assert!(
            !NullThumbnailGenerator
                .try_generate(&request, &cancel)
                .unwrap()
        );
        cancel.cancel();
        assert!(
            NullThumbnailGenerator
                .try_generate(&request, &cancel)
                .is_err()
        );
    }

    #[test]
    fn null_reader_returns_none() {
        let cancel = CancelToken::new();
        let result = NullMetadataReader
            .extract(Path::new("clip.mp4"), MediaKind::Video, &cancel)
            .unwrap();
        assert!(result.is_none());
    }
}

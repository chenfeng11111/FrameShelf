use crate::cancel::CancelToken;
use crate::error::Result;
use crate::models::{Library, MediaOperationProgress, MediaQuery, MediaRecord};
use crate::services::path_guard;
use crate::traits::LibraryBackend;

use super::shared::report_progress;

/// 丢失文件检查每批检查的记录数，与旧版 `BrowseViewModel.MissingCheckChunkSize` 一致。
const MISSING_CHECK_CHUNK_SIZE: usize = 48;

/// 检查资源库中所有媒体记录对应的文件是否仍在磁盘上，返回丢失的媒体记录。
///
/// 对应旧版浏览区的丢失文件检查（每批 48 个、在每批前后检查取消）：先查询全部媒体记录，
/// 若没有记录则不上报进度；否则先报告 `(total, 0)`，每检查完一批报告一次已检查数量。
/// 旧版按 `(location_kind, stored_path)` 在每个会话中只检查一次，这部分缓存由调用方保存
/// （本函数本身无状态，每次调用都会检查传入资源库的全部记录）。取消时返回
/// [`crate::error::Error::Cancelled`]。
pub fn find_missing_media(
    library: &Library,
    store: &dyn LibraryBackend,
    progress: Option<&dyn Fn(MediaOperationProgress)>,
    cancel: &CancelToken,
) -> Result<Vec<MediaRecord>> {
    let records = store.query_media(&MediaQuery::default())?;

    if records.is_empty() {
        return Ok(Vec::new());
    }

    let total = records.len();
    let mut missing = Vec::new();

    report_progress(progress, total, 0);

    let mut offset = 0_usize;

    while offset < records.len() {
        cancel.check()?;

        let end = (offset + MISSING_CHECK_CHUNK_SIZE).min(records.len());

        for record in &records[offset..end] {
            let Some(path) = path_guard::resolve_record_path(library, record) else {
                missing.push(record.clone());
                continue;
            };

            if !path.is_file() {
                missing.push(record.clone());
            }
        }

        cancel.check()?;
        report_progress(progress, total, end);
        offset = end;
    }

    Ok(missing)
}

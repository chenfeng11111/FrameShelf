//! 媒体技术元数据行的读写。

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params, params_from_iter};

use crate::error::Result;
use crate::models::MediaMetadata;
use crate::store::util::{MAX_PARAMETERS_PER_STATEMENT, format_utc_now, is_default_timestamp};

pub(crate) fn get_metadata(
    connection: &mut Connection,
    media_id: i64,
) -> Result<Option<MediaMetadata>> {
    let metadata = connection
        .query_row(
            "SELECT width, height, duration_ms, video_codec, audio_codec, bitrate, frame_rate, extracted_at
FROM media_metadata
WHERE media_id = ?;",
            params![media_id],
            |row| {
                Ok(MediaMetadata {
                    width: row.get(0)?,
                    height: row.get(1)?,
                    duration_ms: row.get(2)?,
                    video_codec: row.get(3)?,
                    audio_codec: row.get(4)?,
                    bitrate: row.get(5)?,
                    frame_rate: row.get(6)?,
                    extracted_at: row.get(7)?,
                })
            },
        )
        .optional()?;

    Ok(metadata)
}

pub(crate) fn get_metadata_map(
    connection: &mut Connection,
    media_ids: &[i64],
) -> Result<HashMap<i64, MediaMetadata>> {
    let mut metadata = HashMap::new();
    for chunk in media_ids.chunks(MAX_PARAMETERS_PER_STATEMENT) {
        if chunk.is_empty() {
            continue;
        }
        let placeholders = vec!["?"; chunk.len()].join(", ");
        let sql = format!(
            "SELECT media_id, width, height, duration_ms, video_codec, audio_codec, bitrate, frame_rate, extracted_at
FROM media_metadata
WHERE media_id IN ({placeholders});"
        );
        let mut statement = connection.prepare(&sql)?;
        let rows = statement.query_map(params_from_iter(chunk.iter()), |row| {
            Ok((
                row.get::<_, i64>(0)?,
                MediaMetadata {
                    width: row.get(1)?,
                    height: row.get(2)?,
                    duration_ms: row.get(3)?,
                    video_codec: row.get(4)?,
                    audio_codec: row.get(5)?,
                    bitrate: row.get(6)?,
                    frame_rate: row.get(7)?,
                    extracted_at: row.get(8)?,
                },
            ))
        })?;
        for row in rows {
            let (media_id, row) = row?;
            metadata.insert(media_id, row);
        }
    }
    Ok(metadata)
}

pub(crate) fn save_metadata(
    connection: &mut Connection,
    media_id: i64,
    metadata: &MediaMetadata,
) -> Result<()> {
    let extracted_at = if is_default_timestamp(&metadata.extracted_at) {
        format_utc_now()
    } else {
        metadata.extracted_at.clone()
    };

    connection.execute(
        "INSERT INTO media_metadata
    (media_id, width, height, duration_ms, video_codec, audio_codec, bitrate, frame_rate, extracted_at)
VALUES
    (?, ?, ?, ?, ?, ?, ?, ?, ?)
ON CONFLICT(media_id) DO UPDATE SET
    width = excluded.width,
    height = excluded.height,
    duration_ms = excluded.duration_ms,
    video_codec = excluded.video_codec,
    audio_codec = excluded.audio_codec,
    bitrate = excluded.bitrate,
    frame_rate = excluded.frame_rate,
    extracted_at = excluded.extracted_at;",
        params![
            media_id,
            metadata.width,
            metadata.height,
            metadata.duration_ms,
            metadata.video_codec.as_deref(),
            metadata.audio_codec.as_deref(),
            metadata.bitrate,
            metadata.frame_rate,
            &extracted_at,
        ],
    )?;
    Ok(())
}

//! 媒体技术元数据行的读写。

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::Result;
use crate::models::MediaMetadata;
use crate::store::util::{format_utc_now, is_default_timestamp};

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

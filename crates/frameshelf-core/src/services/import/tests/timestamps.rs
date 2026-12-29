use super::*;

#[test]
fn timestamp_parsing_handles_legacy_offsets_and_fractions() {
    let legacy = "2024-04-05T06:07:08.1234567+00:00";
    let parsed = parse_timestamp(legacy).unwrap();
    assert_eq!(
        epoch_second_floor(parsed),
        epoch_second_floor(utc_time(2024, 4, 5, 6, 7, 8))
    );
    assert_eq!(format_utc_time(parsed), legacy);

    let zulu = parse_timestamp("2024-04-05T06:07:08Z").unwrap();
    assert_eq!(format_utc_time(zulu), "2024-04-05T06:07:08.0000000+00:00");

    let offset = parse_timestamp("2024-04-05T14:07:08+08:00").unwrap();
    assert_eq!(format_utc_time(offset), "2024-04-05T06:07:08.0000000+00:00");

    assert!(parse_timestamp("not-a-timestamp").is_none());
    assert!(parse_timestamp("2024-02-30T00:00:00Z").is_none());
}

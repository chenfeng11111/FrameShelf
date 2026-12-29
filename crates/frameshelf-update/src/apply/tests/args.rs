use super::*;

#[test]
fn parses_apply_arguments() {
    let parsed = parse_apply_args(&strings(&[
        "--apply-update",
        "--wait-pid",
        "1234",
        "--token",
        "abc",
        "--restart-arg",
        "--library",
        "--restart-arg",
        r"C:\Lib",
    ]))
    .unwrap()
    .unwrap();
    assert_eq!(parsed.wait_pid, 1234);
    assert_eq!(
        parsed.mode,
        ApplyMode::Signed {
            token: "abc".to_string()
        }
    );
    assert_eq!(parsed.restart_args, vec!["--library", r"C:\Lib"]);
    assert!(parse_apply_args(&["--version".to_string()]).is_none());
}

#[test]
fn parses_legacy_apply_arguments() {
    let parsed = parse_apply_args(&strings(&[
        "--apply-update",
        "--wait-pid",
        "1234",
        "--source",
        r"C:\updates\1.0.1\stage\FrameShelf",
        "--target",
        r"C:\Apps\FrameShelf",
        "--restart",
        r"C:\Apps\FrameShelf\frameshelf.exe",
    ]))
    .unwrap()
    .unwrap();
    assert_eq!(
        parsed.mode,
        ApplyMode::Legacy {
            source: PathBuf::from(r"C:\updates\1.0.1\stage\FrameShelf"),
            target: PathBuf::from(r"C:\Apps\FrameShelf"),
            restart: PathBuf::from(r"C:\Apps\FrameShelf\frameshelf.exe"),
        }
    );
}

#[test]
fn malformed_apply_arguments_are_rejected() {
    for args in [
        vec!["--apply-update"],
        vec![
            "--apply-update",
            "--wait-pid",
            "not-a-pid",
            "--token",
            "abc",
        ],
        vec!["--apply-update", "--token"],
        vec!["--apply-update", "--token", "abc", "--restart-arg"],
        vec!["--apply-update", "--token", "abc", "--target", r"C:\Apps"],
    ] {
        assert!(
            parse_apply_args(&strings(&args)).unwrap().is_err(),
            "{args:?}"
        );
    }
}

use super::*;

#[test]
fn helper_rejects_request_outside_control_directory() {
    let dir = tempfile::tempdir().unwrap();
    let control = dir.path().join("updates");
    let source = dir.path().join("elsewhere").join("FrameShelf");
    write_staged_payload(&source);
    fs::create_dir_all(&control).unwrap();
    let request = ApplyRequest {
        token: "t".to_string(),
        target: dir.path().join("install").to_string_lossy().into_owned(),
        source: source.to_string_lossy().into_owned(),
        version: "9.9.9".to_string(),
        manifest: String::new(),
        signature: String::new(),
    };
    let expected = dir.path().join("install");
    let error = validate_request_with_key(&control, &request, &expected, "00").unwrap_err();
    assert!(error.contains("受控更新目录"), "{error}");
}

#[test]
fn helper_rejects_target_outside_running_install_directory() {
    let dir = tempfile::tempdir().unwrap();
    let control = dir.path().join("updates");
    let install = dir.path().join("FrameShelf");
    let other = dir.path().join("Other");
    let source = dir.path().join("updates").join("stage").join("FrameShelf");
    fs::create_dir_all(&install).unwrap();
    fs::create_dir_all(&other).unwrap();
    write_staged_payload(&source);
    let request = signed_request(&source, &other, "9.9.9").0;
    let error = validate_request_with_key(&control, &request, &install, "00").unwrap_err();
    assert!(error.contains("拒绝更新"), "{error}");

    let (request, public_key) = signed_request(&source, &install, "9.9.9");
    let validated = validate_request_with_key(&control, &request, &install, &public_key).unwrap();
    assert_eq!(validated.target, fs::canonicalize(&install).unwrap());

    // 篡改暂存文件后签名清单校验必须失败。
    fs::write(source.join("frameshelf.exe"), b"evil").unwrap();
    let error = validate_request_with_key(&control, &request, &install, &public_key).unwrap_err();
    assert!(error.contains("校验失败"), "{error}");
}

#[test]
fn helper_rejects_wrong_token() {
    let dir = tempfile::tempdir().unwrap();
    let control = dir.path().join("updates");
    write_apply_request(
        &control,
        "right",
        &dir.path().join("install"),
        &dir.path().join("updates").join("stage").join("FrameShelf"),
        "9.9.9",
        "{}",
        "sig",
    )
    .unwrap();
    let error = read_apply_request(&control, "wrong").unwrap_err();
    assert!(error.contains("令牌"), "{error}");
    assert!(read_apply_request(&control, "right").is_ok());
}

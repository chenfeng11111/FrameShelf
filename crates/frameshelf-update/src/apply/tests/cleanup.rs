use super::*;

#[test]
fn cleanup_removes_backup_inside_install_after_restart_success() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("FrameShelf");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("frameshelf.exe"), b"new").unwrap();
    let manifest = build_files_manifest(&target).unwrap();
    fs::write(target.join("files.sha256"), manifest).unwrap();

    let backup = target.join("FrameShelf.old-1");
    fs::create_dir_all(&backup).unwrap();
    fs::write(backup.join("frameshelf.exe"), b"old").unwrap();
    fs::write(backup.join(BACKUP_MARKER_NAME), "created=1\n").unwrap();

    cleanup_stale_artifacts(&target);
    assert!(!backup.exists(), "重启成功后不再保留备份");
}

#[test]
fn cleanup_keeps_preserved_backup() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("FrameShelf");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("frameshelf.exe"), b"new").unwrap();
    let manifest = build_files_manifest(&target).unwrap();
    fs::write(target.join("files.sha256"), manifest).unwrap();

    let preserved = target.join("FrameShelf.old-preserve");
    fs::create_dir_all(&preserved).unwrap();
    fs::write(preserved.join("frameshelf.exe"), b"old").unwrap();
    fs::write(
        preserved.join(BACKUP_MARKER_NAME),
        "created=1\npreserve=1\n",
    )
    .unwrap();

    cleanup_stale_artifacts(&target);
    assert!(preserved.is_dir(), "preserve=1 的备份永不自动清理");
}

#[test]
fn cleanup_keeps_backup_when_install_unhealthy() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("FrameShelf");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("frameshelf.exe"), b"new").unwrap();

    let backup = target.join("FrameShelf.old-1");
    fs::create_dir_all(&backup).unwrap();
    fs::write(backup.join("frameshelf.exe"), b"old").unwrap();
    fs::write(backup.join(BACKUP_MARKER_NAME), "created=1\n").unwrap();

    cleanup_stale_artifacts(&target);
    assert!(backup.is_dir(), "安装目录不完整或不健康时保留备份");
}

#[test]
fn discard_backup_after_restart_respects_preserve_marker() {
    let dir = tempfile::tempdir().unwrap();
    let backup = dir.path().join("FrameShelf.old-1");
    fs::create_dir_all(&backup).unwrap();
    fs::write(backup.join(BACKUP_MARKER_NAME), "created=1\n").unwrap();
    assert!(discard_backup_after_restart(&backup).unwrap());
    assert!(!backup.exists());

    let preserved = dir.path().join("FrameShelf.old-2");
    fs::create_dir_all(&preserved).unwrap();
    fs::write(
        preserved.join(BACKUP_MARKER_NAME),
        "created=1\npreserve=1\n",
    )
    .unwrap();
    assert!(!discard_backup_after_restart(&preserved).unwrap());
    assert!(preserved.is_dir());
}

#[test]
fn cleanup_removes_backup_and_failed_and_new_leftovers() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("FrameShelf");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("frameshelf.exe"), b"new").unwrap();
    let manifest = build_files_manifest(&target).unwrap();
    fs::write(target.join("files.sha256"), manifest).unwrap();

    let backup = target.join("FrameShelf.old-1");
    fs::create_dir_all(&backup).unwrap();
    fs::write(backup.join("frameshelf.exe"), b"old").unwrap();
    fs::write(backup.join(BACKUP_MARKER_NAME), "created=1\n").unwrap();

    let failed = dir.path().join("FrameShelf.failed-1");
    fs::create_dir_all(&failed).unwrap();
    write_update_marker(&failed, "failed").unwrap();
    let staging = dir.path().join("FrameShelf.new-1");
    fs::create_dir_all(&staging).unwrap();
    write_update_marker(&staging, "staging").unwrap();

    let unowned_new = dir.path().join("FrameShelf.new-user");
    fs::create_dir_all(&unowned_new).unwrap();
    fs::write(unowned_new.join("keep.txt"), b"keep").unwrap();
    let unowned_failed = dir.path().join("FrameShelf.failed-user");
    fs::create_dir_all(&unowned_failed).unwrap();
    fs::write(unowned_failed.join("keep.txt"), b"keep").unwrap();

    cleanup_stale_artifacts(&target);

    assert!(!backup.exists());
    assert!(!failed.exists());
    assert!(!staging.exists());
    assert!(unowned_new.join("keep.txt").is_file());
    assert!(unowned_failed.join("keep.txt").is_file());
}

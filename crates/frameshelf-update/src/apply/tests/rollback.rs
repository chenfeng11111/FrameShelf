use super::*;

#[test]
fn rollback_restores_backup_and_keeps_other_backups() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("FrameShelf");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("frameshelf.exe"), b"broken").unwrap();
    let older = target.join("FrameShelf.old-older");
    fs::create_dir_all(&older).unwrap();
    fs::write(older.join("frameshelf.exe"), b"older").unwrap();
    fs::write(older.join(BACKUP_MARKER_NAME), "created=1\n").unwrap();
    let backup = target.join("FrameShelf.old-current");
    fs::create_dir_all(&backup).unwrap();
    fs::write(backup.join("frameshelf.exe"), b"old").unwrap();
    fs::write(backup.join(BACKUP_MARKER_NAME), "created=1\n").unwrap();

    let message = rollback_to_backup(&backup, &target, "启动失败", &[]);

    assert!(message.contains("已恢复旧版本"), "{message}");
    assert_eq!(fs::read(target.join("frameshelf.exe")).unwrap(), b"old");
    assert_eq!(fs::read(older.join("frameshelf.exe")).unwrap(), b"older");
    assert!(!backup.exists());
    let leftovers: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        !leftovers
            .iter()
            .any(|name| name.contains(".failed-") || name.contains(".old-")),
        "{leftovers:?}"
    );
}

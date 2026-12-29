use super::*;

#[test]
fn recovers_interrupted_install_from_backup() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("FrameShelf");
    let backup = dir.path().join("FrameShelf.old-1");
    fs::create_dir_all(&backup).unwrap();
    fs::write(backup.join("frameshelf.exe"), b"old").unwrap();
    fs::write(backup.join(BACKUP_MARKER_NAME), "created=1\n").unwrap();

    assert!(recover_interrupted_install(&target));
    assert_eq!(fs::read(target.join("frameshelf.exe")).unwrap(), b"old");
    assert!(!backup.exists());
    // 安装目录存在时不做任何事。
    assert!(!recover_interrupted_install(&target));
}

#[test]
fn recovery_ignores_unowned_sibling_directories() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("FrameShelf");
    let sibling = dir.path().join("FrameShelf.old-user-backup");
    fs::create_dir_all(&sibling).unwrap();
    fs::write(sibling.join("frameshelf.exe"), b"user").unwrap();

    assert!(!recover_interrupted_install(&target));
    assert!(sibling.is_dir());
}

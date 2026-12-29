use super::*;

#[test]
fn swaps_directories_preserving_extras_and_keeps_backup() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("FrameShelf");
    let source = dir.path().join("stage").join("FrameShelf");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("frameshelf.exe"), b"old").unwrap();
    fs::write(target.join("old-only.txt"), b"old").unwrap();
    fs::write(target.join("unins000.exe"), b"uninstaller").unwrap();
    fs::create_dir_all(target.join("sources")).unwrap();
    fs::write(target.join("sources").join("README.md"), b"src").unwrap();
    fs::create_dir_all(target.join("licenses")).unwrap();
    fs::write(target.join("licenses").join("OLD.txt"), b"old-license").unwrap();
    write_staged_payload(&source);
    fs::create_dir_all(source.join("licenses")).unwrap();
    fs::write(source.join("licenses").join("NEW.txt"), b"new-license").unwrap();
    let manifest = build_files_manifest(&source).unwrap();
    fs::write(source.join("files.sha256"), manifest).unwrap();

    let backup = swap_directory(&source, &target).unwrap();

    // 载荷覆盖同名文件。
    assert_eq!(fs::read(target.join("frameshelf.exe")).unwrap(), b"new");
    // 载荷之外的内容全部保留。
    assert_eq!(fs::read(target.join("old-only.txt")).unwrap(), b"old");
    assert_eq!(
        fs::read(target.join("unins000.exe")).unwrap(),
        b"uninstaller"
    );
    assert_eq!(
        fs::read(target.join("sources").join("README.md")).unwrap(),
        b"src"
    );
    // 同名目录逐项合并。
    assert_eq!(
        fs::read(target.join("licenses").join("OLD.txt")).unwrap(),
        b"old-license"
    );
    assert_eq!(
        fs::read(target.join("licenses").join("NEW.txt")).unwrap(),
        b"new-license"
    );
    // 旧版本目录原样保留在安装目录内。
    assert_eq!(fs::read(backup.join("frameshelf.exe")).unwrap(), b"old");
    assert!(backup.is_dir());
    assert_eq!(backup.parent(), Some(target.as_path()));
    let siblings: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        !siblings.iter().any(|name| name.contains(".old-")),
        "{siblings:?}"
    );
    assert!(!dir.path().join("FrameShelf.new-0").exists());
    fs::remove_dir_all(&backup).unwrap();
}

#[test]
fn consecutive_updates_keep_previous_backups_flat_inside_install() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("FrameShelf");
    let source1 = dir.path().join("stage1").join("FrameShelf");
    let source2 = dir.path().join("stage2").join("FrameShelf");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("frameshelf.exe"), b"old").unwrap();
    write_staged_payload(&source1);
    fs::write(source1.join("frameshelf.exe"), b"second").unwrap();
    let manifest = build_files_manifest(&source1).unwrap();
    fs::write(source1.join("files.sha256"), manifest).unwrap();
    fs::create_dir_all(&source2).unwrap();
    fs::write(source2.join("frameshelf.exe"), b"third").unwrap();
    let manifest = build_files_manifest(&source2).unwrap();
    fs::write(source2.join("files.sha256"), manifest).unwrap();

    let first_backup = swap_directory(&source1, &target).unwrap();
    assert_eq!(first_backup.parent(), Some(target.as_path()));
    assert_eq!(fs::read(target.join("frameshelf.exe")).unwrap(), b"second");

    let second_backup = swap_directory(&source2, &target).unwrap();
    assert_eq!(second_backup.parent(), Some(target.as_path()));
    assert_ne!(first_backup, second_backup);
    assert_eq!(fs::read(target.join("frameshelf.exe")).unwrap(), b"third");
    assert_eq!(
        fs::read(second_backup.join("frameshelf.exe")).unwrap(),
        b"second"
    );
    // 上一次备份仍是安装目录内的顶层目录，不能被嵌套或复制进新备份。
    assert_eq!(
        fs::read(first_backup.join("frameshelf.exe")).unwrap(),
        b"old"
    );
    assert!(
        !second_backup
            .join(first_backup.file_name().unwrap())
            .exists()
    );
}

#[test]
fn swap_rolls_back_when_source_missing() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("FrameShelf");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("frameshelf.exe"), b"old").unwrap();
    let error = swap_directory(&dir.path().join("missing"), &target).unwrap_err();
    assert!(error.contains("不存在"));
    assert_eq!(fs::read(target.join("frameshelf.exe")).unwrap(), b"old");
}

#[test]
fn prepare_rejects_tampered_staged_payload() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("FrameShelf");
    let source = dir.path().join("stage").join("FrameShelf");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("frameshelf.exe"), b"old").unwrap();
    write_staged_payload(&source);
    fs::write(source.join("frameshelf.exe"), b"tampered").unwrap();

    let error = prepare_replacement(&source, &target).unwrap_err();
    assert!(error.contains("校验失败"), "{error}");
    assert_eq!(fs::read(target.join("frameshelf.exe")).unwrap(), b"old");
    let leftovers: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        !leftovers.iter().any(|name| name.contains(".new-")),
        "{leftovers:?}"
    );
}

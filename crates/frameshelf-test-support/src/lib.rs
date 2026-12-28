//! 测试支撑：定位仓库根目录下的兼容性夹具（`tests/fixtures`）。
//!
//! 各 crate 的单元测试与集成测试都从这里取夹具路径，不再各自拼
//! `CARGO_MANIFEST_DIR/../..`（那会隐含“调用方必须位于 `crates/<name>` 两层”的假设）。
//!
//! 夹具目录默认是 `<仓库根>/tests/fixtures`，以本 crate 自身位置锚定，
//! 因此调用方 crate 位于哪一层都成立；可用环境变量 [`FIXTURES_DIR_ENV`] 覆盖
//! （例如把夹具放在仓库之外时）。夹具随仓库一起纳入版本管理，缺失只应说明
//! 检出或环境变量有问题，而不是默认情况。

use std::path::PathBuf;

/// 覆盖夹具根目录的环境变量名。
pub const FIXTURES_DIR_ENV: &str = "FRAMESHELF_FIXTURES_DIR";

/// 夹具根目录：优先取 [`FIXTURES_DIR_ENV`]（空值视为未设置），
/// 否则 `<仓库根>/tests/fixtures`。
pub fn fixtures_dir() -> PathBuf {
    match std::env::var(FIXTURES_DIR_ENV) {
        Ok(value) if !value.trim().is_empty() => PathBuf::from(value),
        _ => PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("tests")
            .join("fixtures"),
    }
}

/// 夹具根目录下的某个路径，按段依次拼接。
pub fn fixture_path(segments: &[&str]) -> PathBuf {
    let mut path = fixtures_dir();
    for segment in segments {
        path.push(segment);
    }
    path
}

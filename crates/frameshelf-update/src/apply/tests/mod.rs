use std::fs;
use std::path::{Path, PathBuf};

use super::args::{ApplyMode, parse_apply_args};
use super::backup::{discard_backup_after_restart, rollback_to_backup};
use super::cleanup::{cleanup_stale_artifacts, recover_interrupted_install};
use super::control::{ApplyRequest, read_apply_request, write_apply_request};
use super::fs_ops::{BACKUP_MARKER_NAME, write_update_marker};
use super::staging::prepare_replacement;
use super::swap::swap_directory;
use super::validate::validate_request_with_key;
use crate::manifest::WINDOWS_TARGET;
use crate::package::build_files_manifest;

mod args;
mod cleanup;
mod recovery;
mod request;
mod rollback;
mod swap;

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_string()).collect()
}

fn write_staged_payload(source: &Path) {
    fs::create_dir_all(source).unwrap();
    fs::write(source.join("frameshelf.exe"), b"new").unwrap();
    let manifest = build_files_manifest(source).unwrap();
    fs::write(source.join("files.sha256"), manifest).unwrap();
}

fn signed_request(source: &Path, target: &Path, version: &str) -> (ApplyRequest, String) {
    use ed25519_dalek::{Signer, SigningKey};

    let manifest_text = build_files_manifest(source).unwrap();
    let files: Vec<serde_json::Value> = manifest_text
        .lines()
        .filter_map(|line| line.split_once("  "))
        .map(|(hash, path)| {
            serde_json::json!({
                "path": path,
                "size": 0,
                "sha256": hash,
            })
        })
        .collect();
    let manifest = serde_json::json!({
        "schema": 1,
        "version": version,
        "assets": [{
            "target": WINDOWS_TARGET,
            "size": 1,
            "sha256": "0".repeat(64),
            "files": files,
        }],
    });
    let manifest = serde_json::to_string(&manifest).unwrap();
    let signing = SigningKey::from_bytes(&[9u8; 32]);
    let public_key = crate::verify::hex_encode(signing.verifying_key().as_bytes());
    let signature = crate::verify::hex_encode(&signing.sign(manifest.as_bytes()).to_bytes());
    let request = ApplyRequest {
        token: "t".to_string(),
        target: target.to_string_lossy().into_owned(),
        source: source.to_string_lossy().into_owned(),
        version: version.to_string(),
        manifest,
        signature,
    };
    (request, public_key)
}

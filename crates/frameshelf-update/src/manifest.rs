//! `latest.json` 更新清单模型。

use frameshelf_core::version::Version;
use serde::{Deserialize, Serialize};

pub const MANIFEST_SCHEMA: u32 = 1;
pub const WINDOWS_TARGET: &str = "windows-x86_64";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateManifest {
    pub schema: u32,
    pub version: String,
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default)]
    pub pub_date: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub assets: Vec<UpdateAsset>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAsset {
    pub target: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub urls: Vec<String>,
    #[serde(default)]
    pub size: u64,
    pub sha256: String,
    /// Complete target file list (relative to `FrameShelf/`) with per-file
    /// hashes. Optional for backwards compatibility with older manifests;
    /// when present, the client can reuse unchanged local files and only
    /// download changed entries from the update zip.
    #[serde(default)]
    pub files: Vec<UpdateFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateFile {
    pub path: String,
    #[serde(default)]
    pub size: u64,
    pub sha256: String,
}

impl UpdateAsset {
    /// All download URLs in priority order (primary `url`, then `urls`).
    pub fn candidate_urls(&self) -> Vec<String> {
        let mut urls = Vec::new();
        if !self.url.trim().is_empty() {
            urls.push(self.url.trim().to_string());
        }
        for url in &self.urls {
            let url = url.trim();
            if !url.is_empty() && !urls.iter().any(|existing| existing == url) {
                urls.push(url.to_string());
            }
        }
        urls
    }
}

impl UpdateManifest {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let manifest: Self =
            serde_json::from_slice(bytes).map_err(|error| format!("更新清单格式无效：{error}"))?;
        if manifest.schema != MANIFEST_SCHEMA {
            return Err(format!(
                "不支持的更新清单版本：{}（需要 {MANIFEST_SCHEMA}）",
                manifest.schema
            ));
        }
        // Validate version eagerly so callers can rely on it later.
        manifest.version()?;
        Ok(manifest)
    }

    pub fn version(&self) -> Result<Version, String> {
        self.version
            .parse::<Version>()
            .map_err(|error| format!("更新清单版本号无效：{error}"))
    }

    pub fn asset_for(&self, target: &str) -> Option<&UpdateAsset> {
        self.assets.iter().find(|asset| asset.target == target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_manifest_and_selects_asset() {
        let json = r#"{
            "schema": 1,
            "version": "1.1.0",
            "pubDate": "2026-12-20T08:00:00Z",
            "notes": "修复若干问题",
            "assets": [{
                "target": "windows-x86_64",
                "url": "https://github.com/chenfeng11111/FrameShelf/releases/download/v1.1/FrameShelf-1.1-win64-update.zip",
                "urls": ["https://mirror.example/FrameShelf-1.1-win64-update.zip"],
                "size": 123,
                "sha256": "aa"
            }]
        }"#;
        let manifest = UpdateManifest::parse(json.as_bytes()).unwrap();
        assert_eq!(manifest.version().unwrap(), Version::new(1, 1, 0));
        assert_eq!(manifest.notes, "修复若干问题");
        let asset = manifest.asset_for(WINDOWS_TARGET).unwrap();
        assert_eq!(asset.size, 123);
        assert_eq!(asset.candidate_urls().len(), 2);
        assert!(asset.files.is_empty());
    }

    #[test]
    fn parses_optional_file_list() {
        let json = r#"{
            "schema": 1,
            "version": "1.2.0",
            "assets": [{
                "target": "windows-x86_64",
                "url": "https://example.com/update.zip",
                "sha256": "aa",
                "files": [
                    {"path": "frameshelf.exe", "size": 3, "sha256": "bb"},
                    {"path": "licenses/LICENSE", "size": 4, "sha256": "cc"}
                ]
            }]
        }"#;
        let manifest = UpdateManifest::parse(json.as_bytes()).unwrap();
        let asset = manifest.asset_for(WINDOWS_TARGET).unwrap();
        assert_eq!(asset.files.len(), 2);
        assert_eq!(asset.files[0].path, "frameshelf.exe");
        assert_eq!(asset.files[0].size, 3);
        assert_eq!(asset.files[1].sha256, "cc");
    }

    #[test]
    fn rejects_unknown_schema_and_bad_version() {
        let wrong_schema = br#"{"schema": 2, "version": "1.1.0"}"#;
        assert!(UpdateManifest::parse(wrong_schema).is_err());
        let bad_version = br#"{"schema": 1, "version": "1.2.3.4.5"}"#;
        assert!(UpdateManifest::parse(bad_version).is_err());
    }
}

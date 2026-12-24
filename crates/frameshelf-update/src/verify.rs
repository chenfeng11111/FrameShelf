//! 更新清单签名与文件哈希校验（Ed25519 + SHA-256）。

use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use sha2::{Digest, Sha256};

pub fn hex_encode(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    out
}

pub fn hex_decode(text: &str) -> Result<Vec<u8>, String> {
    let text = text.trim();
    if !text.len().is_multiple_of(2) {
        return Err("十六进制长度必须为偶数".to_string());
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        let high = hex_value(pair[0])?;
        let low = hex_value(pair[1])?;
        out.push((high << 4) | low);
    }
    Ok(out)
}

fn hex_value(byte: u8) -> Result<u8, String> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err("十六进制字符无效".to_string()),
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex_encode(&hasher.finalize())
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file =
        File::open(path).map_err(|error| format!("无法读取文件 {}：{error}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| format!("读取文件失败 {}：{error}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex_encode(&hasher.finalize()))
}

/// Verify an Ed25519 signature (hex) over `message` using a hex-encoded public key.
pub fn verify_ed25519_hex(
    message: &[u8],
    signature_hex: &str,
    public_key_hex: &str,
) -> Result<(), String> {
    let key_bytes = hex_decode(public_key_hex)?;
    let key_array: [u8; 32] = key_bytes
        .try_into()
        .map_err(|_| "更新公钥长度无效".to_string())?;
    let verifying_key =
        VerifyingKey::from_bytes(&key_array).map_err(|_| "更新公钥格式无效".to_string())?;
    let signature_bytes = hex_decode(signature_hex)?;
    let signature_array: [u8; 64] = signature_bytes
        .try_into()
        .map_err(|_| "更新清单签名长度无效".to_string())?;
    let signature = Signature::from_bytes(&signature_array);
    verifying_key
        .verify(message, &signature)
        .map_err(|_| "更新清单签名校验失败".to_string())
}

/// Atomically replace `path` with `bytes`.
///
/// The temporary file name is unique per process and call (two concurrent
/// writers must not truncate each other's temp file), the content is flushed
/// to disk before the rename, and the temp file is removed on failure.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let tmp = path.with_file_name(format!(
        ".{file_name}.{}.{}.tmp",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));

    let result = (|| -> Result<(), String> {
        let mut file =
            File::create(&tmp).map_err(|error| format!("无法写入 {}：{error}", tmp.display()))?;
        file.write_all(bytes)
            .map_err(|error| format!("写入失败 {}：{error}", tmp.display()))?;
        file.sync_all()
            .map_err(|error| format!("保存失败 {}：{error}", tmp.display()))?;
        drop(file);
        std::fs::rename(&tmp, path).map_err(|error| format!("替换失败 {}：{error}", path.display()))
    })();

    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    #[test]
    fn sha256_matches_known_vector() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let decoded = hex_decode("00ff10Ab").unwrap();
        assert_eq!(decoded, vec![0x00, 0xff, 0x10, 0xab]);
        assert_eq!(hex_encode(&decoded), "00ff10ab");
    }

    #[test]
    fn ed25519_verifies_valid_signature_and_rejects_tampering() {
        let signing = SigningKey::from_bytes(&[7u8; 32]);
        let public = hex_encode(signing.verifying_key().as_bytes());
        let message = b"{\"schema\":1}";
        let signature = hex_encode(&signing.sign(message).to_bytes());
        verify_ed25519_hex(message, &signature, &public).unwrap();
        assert!(verify_ed25519_hex(b"{\"schema\":2}", &signature, &public).is_err());
        assert!(verify_ed25519_hex(message, "not-hex", &public).is_err());
    }
}

//! FrameShelf 发布签名工具：生成 Ed25519 密钥、签名/校验更新清单。
//!
//! 用法：
//!   frameshelf-release-signer keygen
//!   frameshelf-release-signer sign <file> [signature-file] [--key <hex>]
//!   frameshelf-release-signer verify <file> <signature-file> <public-key-hex>

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};

fn hex_encode(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    out
}

fn hex_decode(text: &str) -> Result<Vec<u8>, String> {
    let text = text.trim();
    if !text.len().is_multiple_of(2) {
        return Err("hex length must be even".to_string());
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
        _ => Err("invalid hex character".to_string()),
    }
}

fn random_seed() -> Result<[u8; 32], String> {
    use windows_sys::Win32::Security::Cryptography::{
        BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
    };
    let mut seed = [0u8; 32];
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            seed.as_mut_ptr(),
            seed.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status != 0 {
        return Err(format!("BCryptGenRandom failed: NTSTATUS {status:#x}"));
    }
    Ok(seed)
}

fn keygen() -> Result<(), String> {
    let seed = random_seed()?;
    let signing = SigningKey::from_bytes(&seed);
    println!(
        "UPDATE_PUBLIC_KEY_HEX={}",
        hex_encode(signing.verifying_key().as_bytes())
    );
    println!("UPDATE_SIGNING_KEY={}", hex_encode(&seed));
    Ok(())
}

fn sign(args: &[String]) -> Result<(), String> {
    let file = args
        .first()
        .ok_or_else(|| "missing file argument".to_string())?;
    let rest = &args[1..];
    let mut output: Option<PathBuf> = None;
    let mut key_hex = env::var("UPDATE_SIGNING_KEY").ok();
    let mut index = 0;
    while index < rest.len() {
        let arg = &rest[index];
        if arg == "--key" {
            index += 1;
            key_hex = rest.get(index).cloned();
        } else if let Some(value) = arg.strip_prefix("--key=") {
            key_hex = Some(value.to_string());
        } else if output.is_none() {
            output = Some(PathBuf::from(arg));
        }
        index += 1;
    }
    let key_hex = key_hex
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| "UPDATE_SIGNING_KEY is not set (or pass --key <hex>)".to_string())?;
    let seed_bytes = hex_decode(&key_hex)?;
    let seed: [u8; 32] = seed_bytes
        .try_into()
        .map_err(|_| "signing key must be 32 bytes".to_string())?;
    let signing = SigningKey::from_bytes(&seed);
    let data = fs::read(file).map_err(|error| format!("read {file} failed: {error}"))?;
    let signature = signing.sign(&data);
    let output = output.unwrap_or_else(|| PathBuf::from(format!("{file}.sig")));
    fs::write(&output, format!("{}\n", hex_encode(&signature.to_bytes())))
        .map_err(|error| format!("write {} failed: {error}", output.display()))?;
    println!(
        "signature written: {} (public key {})",
        output.display(),
        hex_encode(signing.verifying_key().as_bytes())
    );
    Ok(())
}

fn verify(args: &[String]) -> Result<(), String> {
    if args.len() < 3 {
        return Err("usage: verify <file> <signature-file> <public-key-hex>".to_string());
    }
    let data = fs::read(&args[0]).map_err(|error| format!("read failed: {error}"))?;
    let sig_text =
        fs::read_to_string(&args[1]).map_err(|error| format!("read signature failed: {error}"))?;
    let sig_bytes = hex_decode(&sig_text)?;
    let sig_array: [u8; 64] = sig_bytes
        .try_into()
        .map_err(|_| "signature must be 64 bytes".to_string())?;
    let key_bytes = hex_decode(&args[2])?;
    let key_array: [u8; 32] = key_bytes
        .try_into()
        .map_err(|_| "public key must be 32 bytes".to_string())?;
    let verifying =
        VerifyingKey::from_bytes(&key_array).map_err(|_| "invalid public key".to_string())?;
    let signature = Signature::from_bytes(&sig_array);
    verifying
        .verify(&data, &signature)
        .map_err(|_| "signature verification failed".to_string())?;
    println!("signature OK");
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("keygen") => keygen(),
        Some("sign") => sign(&args[1..]),
        Some("verify") => verify(&args[1..]),
        _ => Err("usage: frameshelf-release-signer <keygen|sign|verify> ...".to_string()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

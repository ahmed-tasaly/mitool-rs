use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use md5::{Digest as _, Md5};
use num_bigint::BigUint;
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::error::{MiError, Result};
use crate::unlock::crypto::{aes_cbc_decrypt, aes_cbc_encrypt};

pub const OTA_AES_KEY: &[u8] = b"miuiotavalided11";
pub const OTA_AES_IV: &[u8; 16] = b"0102030405060708";
pub const OTA_UPDATE_URL: &str = "http://update.miui.com/updates/miotaV3.php";
pub const OTA_USER_AGENT: &str = "MiTunes_UserAgent_v3.0";

/// Xiaomi's exact RSA-2048 public key modulus (extracted from MiAssistantTool `validate_decrypt`).
const XIAOMI_OTA_RSA_MODULUS_HEX: &str = concat!(
    "b375ff78c539e8e11ce5bbaf7e75de0fef57e312ac22663b43763e158ff171d4",
    "4822fca4a3e3ab182a579e3e7f95ffc7d951de517b0c82269e02a6e6340c0f05",
    "4d077b4a74625504399f41927a9d2a78ae11ef46ecf78bdedb7aa8e77fe63969",
    "b2d7fb2302414c625e7daef0b7e399e2934205f80f1e44d6fb754696283f3ac7",
    "6e72f2777f05dd771bebe0b889c24db970a268551eb8b32aa3f7f7953aa8404a",
    "7874fe2244d71590331151a16b41722a00707044fff39d735bddc58a20b51d8a",
    "6e6cb4a22b572b6ed0d52b6868e33356cc708f7c07ca4109f556a5eb862c314d",
    "9db98b81586eec92c19ef17d7868a7070b2aec4df6e4421c11bc295f55e53ef"
);
const XIAOMI_OTA_RSA_EXPONENT: u32 = 65537;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileHashes {
    pub md5: String,
    pub sha1: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidateEntry {
    pub key: String,
    pub md5: String,
    pub validate: String,
    pub erase: Option<String>,
}

/// Compute MD5 and SHA-1 checksums of a local recovery ROM `.zip` file.
pub fn compute_file_hashes<F>(path: &Path, mut on_progress: F) -> Result<FileHashes>
where
    F: FnMut(u64, u64),
{
    let total = std::fs::metadata(path)?.len();
    let mut file = File::open(path)?;
    let mut md5 = Md5::new();
    let mut sha1 = Sha1::new();
    let mut buf = vec![0u8; 1024 * 1024];
    let mut read_total = 0u64;

    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        md5.update(&buf[..n]);
        sha1.update(&buf[..n]);
        read_total += n as u64;
        on_progress(read_total, total);
    }

    Ok(FileHashes {
        md5: hex::encode(md5.finalize()),
        sha1: hex::encode(sha1.finalize()),
        size: total,
    })
}

/// Compute MD5 and SHA-1 checksums asynchronously without blocking Tokio worker threads.
pub async fn compute_file_hashes_async<F>(path: &Path, mut on_progress: F) -> Result<FileHashes>
where
    F: FnMut(u64, u64),
{
    use tokio::io::AsyncReadExt;

    let total = tokio::fs::metadata(path).await?.len();
    let mut file = tokio::fs::File::open(path).await?;
    let mut md5 = Md5::new();
    let mut sha1 = Sha1::new();
    let mut buf = vec![0u8; 1024 * 1024];
    let mut read_total = 0u64;

    loop {
        let n = file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        md5.update(&buf[..n]);
        sha1.update(&buf[..n]);
        read_total += n as u64;
        on_progress(read_total, total);
    }

    Ok(FileHashes {
        md5: hex::encode(md5.finalize()),
        sha1: hex::encode(sha1.finalize()),
        size: total,
    })
}

/// Encrypt a JSON payload for `miotaV3.php`.
pub fn ota_encrypt(payload: &serde_json::Value) -> Result<String> {
    let raw = serde_json::to_vec(payload)?;
    let enc = aes_cbc_encrypt(&raw, OTA_AES_KEY, OTA_AES_IV)?;
    Ok(B64.encode(enc))
}

/// Decrypt a base64 response body from `miotaV3.php`.
pub fn ota_decrypt(body_b64: &str) -> Result<serde_json::Value> {
    let enc = B64.decode(body_b64.trim())?;
    let dec = aes_cbc_decrypt(&enc, OTA_AES_KEY, OTA_AES_IV)?;
    let text = String::from_utf8_lossy(&dec);
    Ok(serde_json::from_str(&text)?)
}

/// Verify and decrypt Xiaomi's RSA PKCS#1 Type 1 signed `Validate` blob.
pub fn validate_decrypt(validate_b64: &str) -> Result<serde_json::Value> {
    static RSA_MODULUS: std::sync::OnceLock<BigUint> = std::sync::OnceLock::new();
    let n = if let Some(cached) = RSA_MODULUS.get() {
        cached
    } else {
        let parsed = BigUint::parse_bytes(XIAOMI_OTA_RSA_MODULUS_HEX.as_bytes(), 16)
            .ok_or_else(|| MiError::Crypto("Invalid embedded RSA modulus".into()))?;
        let _ = RSA_MODULUS.set(parsed);
        RSA_MODULUS.get().expect("modulus initialized")
    };
    let e = BigUint::from(XIAOMI_OTA_RSA_EXPONENT);

    let enc_bytes = B64.decode(validate_b64.trim())?;
    let c = BigUint::from_bytes_be(&enc_bytes);
    let m = c.modpow(&e, n);

    let key_size_bytes = n.bits().div_ceil(8) as usize;
    let m_bytes = m.to_bytes_be();
    if m_bytes.len() > key_size_bytes {
        return Err(MiError::Crypto("RSA output larger than modulus".into()));
    }
    let mut padded = vec![0u8; key_size_bytes - m_bytes.len()];
    padded.extend_from_slice(&m_bytes);

    if padded.len() < 11 || padded[0] != 0x00 || padded[1] != 0x01 {
        return Err(MiError::Crypto("Invalid PKCS#1 Type 1 padding".into()));
    }
    let sep = padded[2..]
        .iter()
        .position(|&b| b == 0x00)
        .map(|i| i + 2)
        .ok_or_else(|| MiError::Crypto("Missing PKCS#1 padding separator".into()))?;
    // RFC 8017: padding string PS must be at least 8 bytes and consist solely of 0xFF
    if sep < 10 || !padded[2..sep].iter().all(|&b| b == 0xFF) {
        return Err(MiError::Crypto(
            "Invalid PKCS#1 Type 1 padding bytes".into(),
        ));
    }

    let payload = std::str::from_utf8(&padded[sep + 1..])
        .map_err(|e| MiError::Crypto(format!("Validate payload not UTF-8: {e}")))?
        .replace("}{", ",");
    Ok(serde_json::from_str(&payload)?)
}

/// Recursively extract all objects containing a `Validate` field from a `miotaV3` response.
pub fn extract_validate(data: &serde_json::Value) -> Vec<ValidateEntry> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    walk_validate(data, None, &mut seen, &mut out);
    out
}

fn walk_validate(
    obj: &serde_json::Value,
    parent: Option<&str>,
    seen: &mut HashSet<String>,
    out: &mut Vec<ValidateEntry>,
) {
    match obj {
        serde_json::Value::Object(map) => {
            if let (Some(validate_val), Some(parent_key)) = (map.get("Validate"), parent) {
                if let Some(validate_str) = validate_val.as_str() {
                    let md5 = map
                        .get("md5")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    if seen.insert(md5.clone()) {
                        let erase = map.get("Erase").map(|v| {
                            if let Some(s) = v.as_str() {
                                s.to_string()
                            } else {
                                v.to_string()
                            }
                        });
                        out.push(ValidateEntry {
                            key: parent_key.to_string(),
                            md5,
                            validate: validate_str.to_string(),
                            erase,
                        });
                    }
                }
            }
            for (k, v) in map {
                walk_validate(v, Some(k.as_str()), seen, out);
            }
        }
        serde_json::Value::Array(arr) => {
            for item in arr {
                walk_validate(item, parent, seen, out);
            }
        }
        _ => {}
    }
}

/// Query Xiaomi's `miotaV3.php` server to validate a ROM MD5 or discover flashable packages.
pub async fn validate_request(info: &HashMap<String, String>, md5: &str) -> Result<serde_json::Value> {
    let romzone: i64 = info
        .get("romzone")
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(2);

    let payload = serde_json::json!({
        "d": info.get("device").cloned().unwrap_or_default(),
        "v": info.get("version").cloned().unwrap_or_default(),
        "c": info.get("codebase").cloned().unwrap_or_default(),
        "b": info.get("branch").cloned().unwrap_or_default(),
        "sn": info.get("sn").cloned().unwrap_or_default(),
        "l": "en-US",
        "f": "1",
        "options": { "zone": romzone },
        "pkg": md5,
    });

    let q = urlencoding::encode(&ota_encrypt(&payload)?).into_owned();
    let body = format!("q={q}&t=&s=1");

    static OTA_HTTP_CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    let client = if let Some(c) = OTA_HTTP_CLIENT.get() {
        c
    } else {
        let built = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(10))
            .timeout(std::time::Duration::from_secs(30))
            .build()?;
        let _ = OTA_HTTP_CLIENT.set(built);
        OTA_HTTP_CLIENT.get().expect("client initialized")
    };

    let resp = client
        .post(OTA_UPDATE_URL)
        .header("User-Agent", OTA_USER_AGENT)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await?;

    let status = resp.status();
    let text = resp.text().await?;
    if !status.is_success() {
        return Err(MiError::Http {
            status: status.as_u16(),
            message: "update.miui.com validation request failed".into(),
        });
    }

    ota_decrypt(&text)
}

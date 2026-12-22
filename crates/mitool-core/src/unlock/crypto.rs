use aes::cipher::{block_padding::NoPadding, BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use hmac::{Hmac, Mac};
use sha1::{Digest, Sha1};
use std::collections::BTreeMap;

use crate::auth::ServiceAuth;
use crate::error::{MiError, Result};

type Aes128CbcEnc = cbc::Encryptor<aes::Aes128>;
type Aes128CbcDec = cbc::Decryptor<aes::Aes128>;
type HmacSha1 = Hmac<Sha1>;

pub const UNLOCK_IV: &[u8; 16] = b"0102030405060708";
pub const HMAC_KEY: &[u8] = b"2tBeoEyJTunmWUGq7bQH2Abn0k2NhhurOaqBfyxCuLVgn4AVj7swcawe53uDUno";
pub const UNLOCK_USER_AGENT: &str = "XiaomiPCSuite";

/// PKCS#7 pad a byte slice to a multiple of 16 bytes.
pub fn pkcs7_pad(data: &[u8]) -> Vec<u8> {
    let pad_len = 16 - (data.len() % 16);
    let mut out = Vec::with_capacity(data.len() + pad_len);
    out.extend_from_slice(data);
    out.resize(data.len() + pad_len, pad_len as u8);
    out
}

/// Validate and strip PKCS#7 padding.
pub fn pkcs7_unpad(data: &[u8]) -> Result<&[u8]> {
    if data.is_empty() || !data.len().is_multiple_of(16) {
        return Err(MiError::Crypto("Decrypted data is empty or not block-aligned".into()));
    }
    let pad_len = *data.last().unwrap() as usize;
    if pad_len == 0 || pad_len > 16 || pad_len > data.len() {
        return Err(MiError::Crypto("Invalid PKCS#7 padding length".into()));
    }
    if !data[data.len() - pad_len..].iter().all(|&b| b as usize == pad_len) {
        return Err(MiError::Crypto("Invalid PKCS#7 padding bytes".into()));
    }
    Ok(&data[..data.len() - pad_len])
}

/// Encrypt bytes with AES-128-CBC (matching MiUnlockTool's `pyaes` implementation).
pub fn aes_cbc_encrypt(plaintext: &[u8], key: &[u8], iv: &[u8; 16]) -> Result<Vec<u8>> {
    let padded = pkcs7_pad(plaintext);
    let mut buf = padded;
    let len = buf.len();
    Aes128CbcEnc::new_from_slices(key, iv)
        .map_err(|e| MiError::Crypto(format!("Invalid AES key/IV: {e}")))?
        .encrypt_padded_mut::<NoPadding>(&mut buf, len)
        .map_err(|e| MiError::Crypto(format!("AES encrypt failed: {e}")))?;
    Ok(buf)
}

/// Decrypt bytes with AES-128-CBC and validate PKCS#7 padding.
pub fn aes_cbc_decrypt(ciphertext: &[u8], key: &[u8], iv: &[u8; 16]) -> Result<Vec<u8>> {
    if ciphertext.is_empty() || !ciphertext.len().is_multiple_of(16) {
        return Err(MiError::Crypto("Ciphertext length is invalid".into()));
    }
    let mut buf = ciphertext.to_vec();
    let len = buf.len();
    let dec = Aes128CbcDec::new_from_slices(key, iv)
        .map_err(|e| MiError::Crypto(format!("Invalid AES key/IV: {e}")))?
        .decrypt_padded_mut::<NoPadding>(&mut buf[..len])
        .map_err(|e| MiError::Crypto(format!("AES decrypt failed: {e}")))?;
    Ok(pkcs7_unpad(dec)?.to_vec())
}

/// Sign and encrypt request parameters exactly as MiUnlockTool `utils.py` `_send` does.
pub fn sign_params(
    path: &str,
    mut params: BTreeMap<String, String>,
    ssecurity_b64: &str,
) -> Result<Vec<(String, String)>> {
    let ssecurity_key = B64.decode(ssecurity_b64)?;
    params.insert("sid".into(), "miui_unlocktool_client".into());

    // 1. Build sign string over sorted plaintext params
    let sign_params_str = params
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");
    let sign_str = format!("POST\n{path}\n{sign_params_str}");

    let mut mac = HmacSha1::new_from_slice(HMAC_KEY)
        .map_err(|e| MiError::Crypto(format!("HMAC init failed: {e}")))?;
    mac.update(sign_str.as_bytes());
    let sign_hash_hex = hex::encode(mac.finalize().into_bytes());
    let current_sign = B64.encode(aes_cbc_encrypt(
        sign_hash_hex.as_bytes(),
        &ssecurity_key,
        UNLOCK_IV,
    )?);

    // 2. Encrypt every sorted param value
    let mut encoded_pairs = Vec::with_capacity(params.len() + 2);
    let mut post_params = Vec::with_capacity(params.len() + 2);
    for (k, v) in &params {
        let encrypted = B64.encode(aes_cbc_encrypt(v.as_bytes(), &ssecurity_key, UNLOCK_IV)?);
        encoded_pairs.push(format!("{k}={encrypted}"));
        post_params.push((k.clone(), encrypted));
    }

    // 3. Build SHA-1 signature over encrypted params + sign + ssecurity
    encoded_pairs.push(format!("sign={current_sign}"));
    encoded_pairs.push(ssecurity_b64.to_string());
    let sha1_input = format!("POST&{path}&{}", encoded_pairs.join("&"));
    let signature = B64.encode(Sha1::digest(sha1_input.as_bytes()));

    post_params.push(("sign".into(), current_sign));
    post_params.push(("signature".into(), signature));

    Ok(post_params)
}

/// Decrypt a Mi Unlock API response body into JSON.
pub fn decrypt_response(body_b64: &str, ssecurity_b64: &str) -> Result<serde_json::Value> {
    let trimmed = body_b64.trim();
    if trimmed.is_empty() {
        return Err(MiError::Crypto("Empty response from unlock server".into()));
    }
    if !trimmed.len().is_multiple_of(4) {
        return Err(MiError::Crypto("Invalid base64 response length".into()));
    }
    let ssecurity_key = B64.decode(ssecurity_b64)?;
    let encrypted = B64.decode(trimmed)?;
    let decrypted = aes_cbc_decrypt(&encrypted, &ssecurity_key, UNLOCK_IV)?;
    let inner_b64 = String::from_utf8(decrypted)
        .map_err(|e| MiError::Crypto(format!("Decrypted response not UTF-8: {e}")))?;
    let json_bytes = B64.decode(inner_b64.trim())?;
    let json_val: serde_json::Value = serde_json::from_slice(&json_bytes)?;
    Ok(json_val)
}

/// Execute a signed, encrypted POST request against the Mi Unlock API.
pub async fn send_unlock_request(
    domain: &str,
    path: &str,
    mut params: BTreeMap<String, String>,
    data_json: Option<&serde_json::Value>,
    service: &ServiceAuth,
) -> Result<serde_json::Value> {
    if let Some(d) = data_json {
        let json_str = serde_json::to_string(d)?;
        params.insert("data".into(), B64.encode(json_str.as_bytes()));
    }

    let signed_query = sign_params(path, params, &service.servicedata.ssecurity)?;
    let url = format!("{domain}{path}");

    static UNLOCK_HTTP_CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    let client = if let Some(c) = UNLOCK_HTTP_CLIENT.get() {
        c
    } else {
        let built = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()?;
        let _ = UNLOCK_HTTP_CLIENT.set(built);
        UNLOCK_HTTP_CLIENT.get().expect("client initialized")
    };

    let resp = client
        .post(&url)
        .query(&signed_query)
        .header("User-Agent", UNLOCK_USER_AGENT)
        .header("Cookie", service.cookie_header())
        .send()
        .await?;

    let status = resp.status();
    let text = resp.text().await?;
    if !status.is_success() {
        return Err(MiError::Http {
            status: status.as_u16(),
            message: format!("Unlock API request to {path} failed"),
        });
    }

    let json = decrypt_response(&text, &service.servicedata.ssecurity)?;
    if json.get("code").is_none() {
        return Err(MiError::Crypto(format!("Unexpected unlock response: {json}")));
    }
    Ok(json)
}

use md5::{Digest, Md5};
use rand::Rng;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::auth::ServiceAuth;
use crate::error::{MiError, Result};
use crate::unlock::codes::lookup_unlock_error;
use crate::unlock::crypto::send_unlock_request;
use crate::usb::FastbootClient;

pub const UNLOCK_CLIENT_ID: &str = "2";
pub const UNLOCK_CLIENT_VERSION: &str = "7.6.727.43";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClearDeviceNotice {
    pub notice: String,
    pub will_erase_data: bool,
    pub product: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnlockResult {
    pub product: String,
    pub encrypt_data_hex: String,
    pub fastboot_output: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum UnlockStage {
    FetchingNonce,
    ReadingProduct,
    CheckingClearNotice,
    WaitingConfirmation(ClearDeviceNotice),
    ReadingDeviceToken,
    RequestingEncryptData,
    StagingAndUnlocking,
    Completed(UnlockResult),
}

/// Generate a random 16-character lowercase ASCII string for `/api/v2/nonce`.
pub fn random_nonce_r() -> String {
    let mut rng = rand::thread_rng();
    (0..16)
        .map(|_| (b'a' + rng.gen_range(0..26)) as char)
        .collect()
}

/// Request a fresh single-use nonce from `/api/v2/nonce`.
pub async fn fetch_nonce(domain: &str, service: &ServiceAuth) -> Result<String> {
    let mut params = BTreeMap::new();
    params.insert("r".into(), random_nonce_r());

    let resp = send_unlock_request(domain, "/api/v2/nonce", params, None, service).await?;
    let code = resp.get("code").and_then(|v| v.as_i64()).unwrap_or(-1);
    if code != 0 {
        let msg = resp
            .get("descEN")
            .and_then(|v| v.as_str())
            .unwrap_or("Failed to obtain nonce")
            .to_string();
        return Err(MiError::UnlockApi {
            code,
            message: msg,
            raw: resp,
        });
    }

    resp.get("nonce")
        .and_then(|v| v.as_str())
        .map(String::from)
        .ok_or_else(|| MiError::UnlockApi {
            code: -1,
            message: "Response missing nonce field".into(),
            raw: resp,
        })
}

/// Check `/api/v2/unlock/device/clear` to retrieve warning notice and whether data will be erased.
pub async fn fetch_clear_notice(
    domain: &str,
    product: &str,
    service: &ServiceAuth,
) -> Result<ClearDeviceNotice> {
    let nonce = fetch_nonce(domain, service).await?;
    let mut params = BTreeMap::new();
    params.insert("appId".into(), "1".into());
    params.insert("nonce".into(), nonce);

    let data = serde_json::json!({ "product": product });
    let resp = send_unlock_request(
        domain,
        "/api/v2/unlock/device/clear",
        params,
        Some(&data),
        service,
    )
    .await?;

    let code = resp.get("code").and_then(|v| v.as_i64()).unwrap_or(-1);
    if code != 0 {
        let msg = format_unlock_error(code, &resp);
        return Err(MiError::UnlockApi {
            code,
            message: msg,
            raw: resp,
        });
    }

    let notice = resp
        .get("notice")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let clean_or_not = resp
        .get("cleanOrNot")
        .and_then(|v| v.as_i64())
        .unwrap_or(1);

    Ok(ClearDeviceNotice {
        notice,
        will_erase_data: clean_or_not == 1,
        product: product.to_string(),
    })
}

/// Fetch a fresh single-use nonce and request `encryptData` from `/api/v3/ahaUnlock`.
pub async fn fetch_unlock_encrypt_data(
    domain: &str,
    product: &str,
    device_token: &str,
    service: &ServiceAuth,
) -> Result<String> {
    // Always fetch a fresh nonce: /api/v2/nonce is single-use and the clear call consumed the first one.
    let nonce = fetch_nonce(domain, service).await?;
    let pc_id = hex::encode(Md5::digest(service.servicedata.device_id.as_bytes()));
    let uid = service.cookies.get("userId").cloned().unwrap_or_default();

    let data = serde_json::json!({
        "clientId": UNLOCK_CLIENT_ID,
        "clientVersion": UNLOCK_CLIENT_VERSION,
        "deviceInfo": {
            "boardVersion": "",
            "deviceName": "",
            "product": product,
            "socId": "",
        },
        "deviceToken": device_token,
        "language": "en",
        "operate": "unlock",
        "pcId": pc_id,
        "region": "",
        "uid": uid,
    });

    let mut params = BTreeMap::new();
    params.insert("appId".into(), "1".into());
    params.insert("nonce".into(), nonce);

    let resp = send_unlock_request(domain, "/api/v3/ahaUnlock", params, Some(&data), service).await?;
    let code = resp.get("code").and_then(|v| v.as_i64()).unwrap_or(-1);
    if code != 0 {
        let msg = format_unlock_error(code, &resp);
        return Err(MiError::UnlockApi {
            code,
            message: msg,
            raw: resp,
        });
    }

    resp.get("encryptData")
        .and_then(|v| v.as_str())
        .map(String::from)
        .ok_or_else(|| MiError::UnlockApi {
            code: -1,
            message: "Unlock response missing encryptData".into(),
            raw: resp,
        })
}

/// Complete bootloader unlock workflow (step 2 after user confirms clear notice).
pub async fn run_full_unlock<F>(
    domain: &str,
    service: &ServiceAuth,
    fastboot: &FastbootClient,
    product: &str,
    mut on_stage: F,
) -> Result<UnlockResult>
where
    F: FnMut(UnlockStage),
{
    on_stage(UnlockStage::ReadingDeviceToken);
    let device_token = fastboot.get_device_token().await?;

    on_stage(UnlockStage::RequestingEncryptData);
    let encrypt_hex = fetch_unlock_encrypt_data(domain, product, &device_token, service).await?;
    let encrypt_bytes = hex::decode(encrypt_hex.trim())?;

    on_stage(UnlockStage::StagingAndUnlocking);
    let resp = fastboot.stage_and_unlock(&encrypt_bytes).await?;
    let result = UnlockResult {
        product: product.to_string(),
        encrypt_data_hex: encrypt_hex,
        fastboot_output: resp.combined_text(),
    };
    on_stage(UnlockStage::Completed(result.clone()));
    Ok(result)
}

fn format_unlock_error(code: i64, raw: &serde_json::Value) -> String {
    let base = raw
        .get("descEN")
        .and_then(|v| v.as_str())
        .map(String::from)
        .unwrap_or_else(|| raw.to_string());
    if let Some(info) = lookup_unlock_error(code, &base) {
        format!("{base} — {} ({})", info.title, info.solution)
    } else {
        base
    }
}

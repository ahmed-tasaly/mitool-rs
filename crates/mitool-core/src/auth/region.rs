use crate::auth::config::{
    parse_xiaomi_json, shared_stateless_client, CONFIGURATION_URL, CONFIG_URL, REGION_URL,
};
use crate::auth::session::PassToken;
use crate::error::{MiError, Result};

pub const ALL_ZONES: &[&str] = &["Singapore", "China", "Russia", "India", "Europe"];

const EU_REGIONS: &[&str] = &[
    "AT", "BE", "BG", "HR", "CY", "CZ", "DK", "EE", "FI", "FR", "DE", "EL", "HU", "IS", "IE",
    "IT", "LV", "LI", "LT", "LU", "MT", "NL", "NO", "PL", "PT", "RO", "SK", "SI", "ES", "SE",
    "UK", "GB",
];

/// Map a two-letter Xiaomi account region code to its unlock data center zone.
pub fn region_to_zone(region: &str) -> &'static str {
    let r = region.trim().to_ascii_uppercase();
    match r.as_str() {
        "CN" => "China",
        "IN" => "India",
        "RU" => "Russia",
        code if EU_REGIONS.contains(&code) => "Europe",
        _ => "Singapore",
    }
}

/// Map a data center zone name to the corresponding Mi Unlock API domain.
pub fn zone_to_unlock_domain(zone: &str) -> Option<&'static str> {
    match zone {
        "Singapore" => Some("https://unlock.update.intl.miui.com"),
        "China" => Some("https://unlock.update.miui.com"),
        "India" => Some("https://in-unlock.update.intl.miui.com"),
        "Russia" => Some("https://ru-unlock.update.intl.miui.com"),
        "Europe" => Some("https://eu-unlock.update.intl.miui.com"),
        _ => None,
    }
}

/// Fetch the account's registered region code (e.g. "US", "CN", "IN", "DE").
pub async fn get_region(token: &PassToken) -> Result<String> {
    let client = shared_stateless_client()?;
    let resp = client
        .get(REGION_URL)
        .header("Cookie", token.cookie_header())
        .send()
        .await?;
    let status = resp.status();
    if !status.is_success() {
        return Err(MiError::Http {
            status: status.as_u16(),
            message: "Failed to fetch account region".into(),
        });
    }
    let text = resp.text().await?;
    let json = parse_xiaomi_json(&text)?;
    if let Some(region) = json
        .pointer("/data/region")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        Ok(region.to_string())
    } else {
        Err(MiError::Auth(format!(
            "Failed to get account region: {json}"
        )))
    }
}

/// Parse data center zone from Xiaomi's IDC JSON payload by numeric `userId`.
pub fn match_zone_in_idc_json(json: &serde_json::Value, user_id: u64) -> Option<String> {
    let idc = json.pointer("/data/idc")?.as_object()?;
    for (name, info) in idc {
        let min = info.get("userId.min").and_then(|v| v.as_u64());
        let max = info.get("userId.max").and_then(|v| v.as_u64());
        if let (Some(min), Some(max)) = (min, max) {
            if (min..=max).contains(&user_id) {
                return Some(name.clone());
            }
        }
        if let Some(ext) = info.get("extend.idRange").and_then(|v| v.as_array()) {
            for r in ext {
                let min = r.get("userId.min").and_then(|v| v.as_u64());
                let max = r.get("userId.max").and_then(|v| v.as_u64());
                if let (Some(min), Some(max)) = (min, max) {
                    if (min..=max).contains(&user_id) {
                        return Some(name.clone());
                    }
                }
            }
        }
    }
    None
}

/// Look up the account's data center zone using numeric `userId`.
pub async fn get_zone_by_user_id(user_id: u64) -> Result<Option<String>> {
    let client = shared_stateless_client()?;
    let resp = client
        .get(CONFIGURATION_URL)
        .query(&[("keys", "idc")])
        .send()
        .await?;
    let json: serde_json::Value = resp.json().await?;
    Ok(match_zone_in_idc_json(&json, user_id))
}

/// Look up the account's data center zone using Xiaomi's `regionConfig` endpoint.
pub async fn get_zone_by_region_config(region: &str) -> Result<Option<String>> {
    let client = shared_stateless_client()?;
    let resp = client
        .get(CONFIG_URL)
        .query(&[("key", "regionConfig")])
        .send()
        .await?;
    let text = resp.text().await?;
    let json = parse_xiaomi_json(&text)?;
    let Some(map) = json.get("regionConfig").and_then(|v| v.as_object()) else {
        return Ok(None);
    };
    for (zone, val) in map {
        if let Some(codes) = val.get("region.codes").and_then(|v| v.as_array()) {
            if codes.iter().any(|c| c.as_str() == Some(region)) {
                return Ok(Some(zone.clone()));
            }
        }
    }
    Ok(None)
}

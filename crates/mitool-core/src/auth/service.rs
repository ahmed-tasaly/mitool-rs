use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::collections::HashMap;

use crate::auth::config::{build_http_client, parse_xiaomi_json, SERVICELOGIN_URL};
use crate::auth::session::PassToken;
use crate::error::{MiError, Result};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceData {
    pub nonce: i64,
    pub ssecurity: String,
    #[serde(rename = "cUserId")]
    pub c_user_id: Option<String>,
    pub psecurity: Option<String>,
    #[serde(rename = "deviceId")]
    pub device_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceAuth {
    pub servicedata: ServiceData,
    pub cookies: HashMap<String, String>,
}

impl ServiceAuth {
    pub fn cookie_header(&self) -> String {
        self.cookies
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ")
    }
}

/// Compute Xiaomi's `clientSign = urlencode(base64(sha1("nonce={nonce}&{ssecurity}")))`.
pub fn compute_client_sign(nonce: i64, ssecurity: &str) -> String {
    let input = format!("nonce={nonce}&{ssecurity}");
    let digest = Sha1::digest(input.as_bytes());
    let b64 = B64.encode(digest);
    urlencoding::encode(&b64).into_owned()
}

/// Exchange a `PassToken` for a service-specific `ServiceAuth` (cookies + `ssecurity`).
pub async fn get_service(
    token: &PassToken,
    sid: &str,
    check_safe_address: bool,
) -> Result<ServiceAuth> {
    let client = build_http_client()?;

    let mut query = vec![("sid", sid.to_string()), ("_json", "true".to_string())];
    if check_safe_address {
        query.push(("checkSafeAddress", "true".to_string()));
    }

    let resp = client
        .get(SERVICELOGIN_URL)
        .query(&query)
        .header("Cookie", token.cookie_header())
        .send()
        .await?;

    let status = resp.status();
    if !status.is_success() {
        return Err(MiError::Http {
            status: status.as_u16(),
            message: format!("serviceLogin failed for sid={sid}"),
        });
    }

    let text = resp.text().await?;
    let json = parse_xiaomi_json(&text)?;

    let nonce = json
        .get("nonce")
        .and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        })
        .ok_or_else(|| MiError::Auth(format!("Missing nonce in serviceLogin response: {json}")))?;

    let ssecurity = json
        .get("ssecurity")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            MiError::Auth(format!(
                "Missing ssecurity in serviceLogin response (session may be expired): {json}"
            ))
        })?
        .to_string();

    let location = json
        .get("location")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| MiError::Auth(format!("Missing location in serviceLogin response: {json}")))?;

    let c_user_id = json
        .get("cUserId")
        .and_then(|v| v.as_str())
        .map(String::from);
    let psecurity = json
        .get("psecurity")
        .and_then(|v| v.as_str())
        .map(String::from);

    let client_sign = compute_client_sign(nonce, &ssecurity);
    let sep = if location.contains('?') { '&' } else { '?' };
    let redirect_url = format!("{location}{sep}clientSign={client_sign}");

    // Follow manually without redirects so we capture Set-Cookie headers on the target URL
    let no_redirect_client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(crate::auth::config::DEFAULT_USER_AGENT)
        .timeout(std::time::Duration::from_secs(30))
        .build()?;

    let resp2 = no_redirect_client
        .get(&redirect_url)
        .header("Cookie", token.cookie_header())
        .send()
        .await?;

    let mut cookies = HashMap::new();
    for val in resp2.headers().get_all(reqwest::header::SET_COOKIE) {
        if let Ok(s) = val.to_str() {
            if let Some(pair) = s.split(';').next() {
                if let Some((k, v)) = pair.split_once('=') {
                    cookies.insert(k.trim().to_string(), v.trim().to_string());
                }
            }
        }
    }

    // If the response redirected, follow once to collect any cookies set on the final hop
    if cookies.is_empty() {
        let resp3 = client
            .get(&redirect_url)
            .header("Cookie", token.cookie_header())
            .send()
            .await?;
        for cookie in resp3.cookies() {
            cookies.insert(cookie.name().to_string(), cookie.value().to_string());
        }
    }

    Ok(ServiceAuth {
        servicedata: ServiceData {
            nonce,
            ssecurity,
            c_user_id,
            psecurity,
            device_id: token.device_id.clone(),
        },
        cookies,
    })
}

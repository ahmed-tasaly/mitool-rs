use crate::error::{MiError, Result};

pub const BASE_URL: &str = "https://account.xiaomi.com";
pub const SERVICELOGIN_URL: &str = "https://account.xiaomi.com/pass/serviceLogin";
pub const SERVICELOGINAUTH2_URL: &str = "https://account.xiaomi.com/pass/serviceLoginAuth2";
pub const LIST_URL: &str = "https://account.xiaomi.com/identity/list";
pub const SEND_EM_TICKET: &str = "https://account.xiaomi.com/identity/auth/sendEmailTicket";
pub const SEND_PH_TICKET: &str = "https://account.xiaomi.com/identity/auth/sendPhoneTicket";
pub const VERIFY_EM: &str = "https://account.xiaomi.com/identity/auth/verifyEmail";
pub const VERIFY_PH: &str = "https://account.xiaomi.com/identity/auth/verifyPhone";
pub const USERQUOTA_URL: &str = "https://account.xiaomi.com/identity/pass/sms/userQuota";
pub const REGION_URL: &str = "https://account.xiaomi.com/pass/user/login/region";
pub const CONFIG_URL: &str = "https://account.xiaomi.com/pass2/config";
pub const LONGPOLLING_URL: &str = "https://account.xiaomi.com/longPolling/loginUrl";
pub const CONFIGURATION_URL: &str = "https://api.account.xiaomi.com/pass/configuration";

pub const SID_UNLOCK: &str = "unlockApi";
pub const SID_COMMUNITY: &str = "18n_bbs_global";

pub const DEFAULT_USER_AGENT: &str = "offici5l/migate";

/// Strip Xiaomi's 11-byte `&&&START&&&` prefix from API responses if present.
pub fn strip_xiaomi_prefix(text: &str) -> &str {
    const PREFIX: &str = "&&&START&&&";
    text.strip_prefix(PREFIX).unwrap_or(text)
}

/// Parse a Xiaomi JSON response that may begin with `&&&START&&&`.
pub fn parse_xiaomi_json(text: &str) -> Result<serde_json::Value> {
    let cleaned = strip_xiaomi_prefix(text.trim_start());
    serde_json::from_str(cleaned).map_err(|e| {
        MiError::Auth(format!(
            "Failed to parse Xiaomi JSON response: {e} (snippet: {})",
            &cleaned[..cleaned.len().min(160)]
        ))
    })
}

/// Build a standard reqwest client configured with MiGate headers and cookie store.
pub fn build_http_client() -> Result<reqwest::Client> {
    use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, ACCEPT_LANGUAGE, USER_AGENT};

    let mut headers = HeaderMap::new();
    headers.insert(USER_AGENT, HeaderValue::from_static(DEFAULT_USER_AGENT));
    headers.insert(
        ACCEPT,
        HeaderValue::from_static("application/json;charset=UTF-8"),
    );
    headers.insert(
        ACCEPT_LANGUAGE,
        HeaderValue::from_static("en-US,en;q=0.9"),
    );

    reqwest::Client::builder()
        .default_headers(headers)
        .cookie_store(true)
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(MiError::Network)
}

/// Shared stateless HTTP client (no shared cookie jar) for region/service lookups.
pub fn shared_stateless_client() -> Result<&'static reqwest::Client> {
    use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, ACCEPT_LANGUAGE, USER_AGENT};
    use std::sync::OnceLock;

    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    if let Some(c) = CLIENT.get() {
        return Ok(c);
    }
    let mut headers = HeaderMap::new();
    headers.insert(USER_AGENT, HeaderValue::from_static(DEFAULT_USER_AGENT));
    headers.insert(
        ACCEPT,
        HeaderValue::from_static("application/json;charset=UTF-8"),
    );
    headers.insert(
        ACCEPT_LANGUAGE,
        HeaderValue::from_static("en-US,en;q=0.9"),
    );
    let built = reqwest::Client::builder()
        .default_headers(headers)
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(MiError::Network)?;
    let _ = CLIENT.set(built);
    Ok(CLIENT.get().expect("client initialized"))
}

/// Shared no-redirect client used when capturing `Set-Cookie` on Xiaomi login redirects.
pub fn shared_no_redirect_client() -> Result<&'static reqwest::Client> {
    use std::sync::OnceLock;

    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    if let Some(c) = CLIENT.get() {
        return Ok(c);
    }
    let built = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(DEFAULT_USER_AGENT)
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(MiError::Network)?;
    let _ = CLIENT.set(built);
    Ok(CLIENT.get().expect("client initialized"))
}

/// Extract `name=value` cookie pairs from HTTP `Set-Cookie` headers.
pub fn extract_cookies_from_headers(
    headers: &reqwest::header::HeaderMap,
) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    for val in headers.get_all(reqwest::header::SET_COOKIE) {
        if let Ok(s) = val.to_str() {
            if let Some(pair) = s.split(';').next() {
                if let Some((k, v)) = pair.split_once('=') {
                    map.insert(k.trim().to_string(), v.trim().to_string());
                }
            }
        }
    }
    map
}

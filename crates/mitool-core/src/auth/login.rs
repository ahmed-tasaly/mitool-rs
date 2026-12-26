use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use url::Url;

use crate::auth::config::{
    build_http_client, extract_cookies_from_headers, parse_xiaomi_json, BASE_URL, LIST_URL,
    LONGPOLLING_URL, SEND_EM_TICKET, SEND_PH_TICKET, SERVICELOGINAUTH2_URL, SERVICELOGIN_URL,
    USERQUOTA_URL, VERIFY_EM, VERIFY_PH,
};
use crate::auth::session::PassToken;
use crate::error::{MiError, Result};

/// Initial parameters returned by `serviceLogin` needed for auth flows.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginInitData {
    pub sid: String,
    pub check_safe_address: bool,
    pub service_param: String,
    pub qs: String,
    pub callback: String,
    pub sign: String,
}

impl LoginInitData {
    pub fn to_form_params(&self) -> HashMap<String, String> {
        let mut map = HashMap::new();
        map.insert("sid".into(), self.sid.clone());
        map.insert("_json".into(), "true".into());
        if self.check_safe_address {
            map.insert("checkSafeAddress".into(), "true".into());
        }
        map.insert("serviceParam".into(), self.service_param.clone());
        map.insert("qs".into(), self.qs.clone());
        map.insert("callback".into(), self.callback.clone());
        map.insert("_sign".into(), self.sign.clone());
        map
    }
}

/// Active QR / Browser long-polling session.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QrLoginSession {
    pub login_url: String,
    pub lp_url: String,
    pub timeout_secs: u64,
    pub qr_tips: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TwoFactorOption {
    Phone,
    Email,
}

impl TwoFactorOption {
    pub fn address_type(&self) -> &'static str {
        match self {
            TwoFactorOption::Phone => "PH",
            TwoFactorOption::Email => "EM",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            TwoFactorOption::Phone => "Phone (SMS)",
            TwoFactorOption::Email => "Email",
        }
    }
}

/// State-machine outcome of a credential / CAPTCHA / 2FA login step.
#[derive(Debug, Clone)]
pub enum AuthStep {
    Success(PassToken),
    InvalidCredentials(String),
    CaptchaRequired {
        image_bytes: Vec<u8>,
        captcha_url: String,
        /// `true` if captcha is for 2FA code sending (`icode`), `false` for login (`captCode`).
        for_2fa_send: bool,
        send_option: Option<TwoFactorOption>,
        message: Option<String>,
    },
    TwoFactorRequired {
        options: Vec<TwoFactorOption>,
        context: String,
    },
    ActionRequired {
        url: String,
    },
}

#[derive(Debug, Clone)]
pub enum TwoFactorSendResult {
    Sent,
    Cooldown { wait_secs: u64 },
    CaptchaRequired {
        image_bytes: Vec<u8>,
        captcha_url: String,
    },
    QuotaExhausted,
    Error(String),
}

/// Stateful HTTP client driving Xiaomi account authentication (keeps cookies across steps).
pub struct AuthClient {
    client: reqwest::Client,
    last_user: Option<String>,
    last_hash: Option<String>,
    last_init: Option<LoginInitData>,
    last_captcha_url: Option<String>,
}

impl AuthClient {
    pub fn new() -> Result<Self> {
        Ok(Self {
            client: build_http_client()?,
            last_user: None,
            last_hash: None,
            last_init: None,
            last_captcha_url: None,
        })
    }

    /// Initialize a Xiaomi `serviceLogin` flow for a given `sid`.
    pub async fn init_service_login(
        &mut self,
        sid: &str,
        check_safe_address: bool,
    ) -> Result<LoginInitData> {
        let mut query = vec![("sid", sid.to_string()), ("_json", "true".to_string())];
        if check_safe_address {
            query.push(("checkSafeAddress", "true".to_string()));
        }
        let resp = self.client.get(SERVICELOGIN_URL).query(&query).send().await?;
        let text = resp.text().await?;
        let json = parse_xiaomi_json(&text)?;

        let init = LoginInitData {
            sid: sid.to_string(),
            check_safe_address,
            service_param: json
                .get("serviceParam")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string(),
            qs: json
                .get("qs")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string(),
            callback: json
                .get("callback")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string(),
            sign: json
                .get("_sign")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string(),
        };
        self.last_init = Some(init.clone());
        Ok(init)
    }

    /// Start a Browser / QR long-polling session.
    pub async fn start_qr_login(&self, init: &LoginInitData) -> Result<QrLoginSession> {
        let mut params = init.to_form_params();
        params.insert("_json".into(), "false".into());
        let resp = self
            .client
            .get(LONGPOLLING_URL)
            .query(&params)
            .send()
            .await?;
        let text = resp.text().await?;
        let json = parse_xiaomi_json(&text)?;

        let login_url = json
            .get("loginUrl")
            .and_then(|v| v.as_str())
            .ok_or_else(|| MiError::Auth(format!("Missing loginUrl: {json}")))?
            .to_string();
        let lp_url = json
            .get("lp")
            .and_then(|v| v.as_str())
            .ok_or_else(|| MiError::Auth(format!("Missing lp URL: {json}")))?
            .to_string();
        let timeout_secs = json.get("timeout").and_then(|v| v.as_u64()).unwrap_or(120);
        let qr_tips = json
            .get("qrTips")
            .and_then(|v| v.as_str())
            .unwrap_or("Scan with Mi Account app to log in")
            .to_string();

        Ok(QrLoginSession {
            login_url,
            lp_url,
            timeout_secs,
            qr_tips,
        })
    }

    /// Block until the QR / Browser long-poll completes or times out.
    pub async fn poll_qr_login(&self, session: &QrLoginSession) -> Result<PassToken> {
        let resp = self
            .client
            .get(&session.lp_url)
            .timeout(std::time::Duration::from_secs(session.timeout_secs.max(30)))
            .send()
            .await?;

        let status = resp.status();
        if status.as_u16() == 403 {
            return Err(MiError::Auth("Access denied during QR login".into()));
        }
        if !status.is_success() {
            return Err(MiError::Http {
                status: status.as_u16(),
                message: "QR long-poll failed".into(),
            });
        }

        let mut cookie_map = extract_cookies_from_headers(resp.headers());
        let text = resp.text().await?;
        let json = parse_xiaomi_json(&text).unwrap_or(serde_json::Value::Null);

        // Also check response body fields if present
        for key in ["deviceId", "passToken", "userId"] {
            if !cookie_map.contains_key(key) {
                if let Some(v) = json.get(key) {
                    if let Some(s) = v.as_str() {
                        cookie_map.insert(key.into(), s.into());
                    } else if let Some(n) = v.as_i64() {
                        cookie_map.insert(key.into(), n.to_string());
                    }
                }
            }
        }

        extract_pass_token(&cookie_map, &json)
    }

    /// Submit username/email/phone and password (hashed internally with uppercase MD5).
    pub async fn submit_credentials(
        &mut self,
        init: &LoginInitData,
        user: &str,
        password: &str,
        captcha_code: Option<&str>,
    ) -> Result<AuthStep> {
        let pwd_hash = hex::encode_upper(Md5::digest(password.trim().as_bytes()));
        self.last_init = Some(init.clone());
        self.last_user = Some(user.trim().to_string());
        self.last_hash = Some(pwd_hash.clone());

        let mut form = init.to_form_params();
        form.insert("user".into(), user.trim().to_string());
        form.insert("hash".into(), pwd_hash);
        if let Some(code) = captcha_code {
            form.insert("captCode".into(), code.trim().to_string());
        }

        self.post_auth2(form).await
    }

    /// Retry `serviceLoginAuth2` with a user-entered CAPTCHA code.
    pub async fn submit_login_captcha(&mut self, captcha_code: &str) -> Result<AuthStep> {
        let init = self
            .last_init
            .clone()
            .ok_or_else(|| MiError::Auth("No active login session".into()))?;
        let user = self
            .last_user
            .clone()
            .ok_or_else(|| MiError::Auth("No username stored".into()))?;
        let hash = self
            .last_hash
            .clone()
            .ok_or_else(|| MiError::Auth("No password hash stored".into()))?;

        let mut form = init.to_form_params();
        form.insert("user".into(), user);
        form.insert("hash".into(), hash);
        form.insert("captCode".into(), captcha_code.trim().to_string());

        self.post_auth2(form).await
    }

    async fn post_auth2(&mut self, form: HashMap<String, String>) -> Result<AuthStep> {
        let resp = self
            .client
            .post(SERVICELOGINAUTH2_URL)
            .form(&form)
            .send()
            .await?;
        let headers = resp.headers().clone();
        let text = resp.text().await?;
        let json = parse_xiaomi_json(&text)?;

        let code = json.get("code").and_then(|v| v.as_i64()).unwrap_or(-1);
        if code == 70016 {
            return Ok(AuthStep::InvalidCredentials(
                "Invalid username or password.".into(),
            ));
        }

        if code == 87001 {
            let cap_path = json
                .get("captchaUrl")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .or(self.last_captcha_url.as_deref())
                .ok_or_else(|| {
                    MiError::Auth("Xiaomi requested CAPTCHA but did not provide captchaUrl".into())
                })?;
            let cap_url = if cap_path.starts_with("http") {
                cap_path.to_string()
            } else {
                format!("{BASE_URL}{cap_path}")
            };
            self.last_captcha_url = Some(cap_url.clone());
            let image_bytes = self.client.get(&cap_url).send().await?.bytes().await?.to_vec();
            return Ok(AuthStep::CaptchaRequired {
                image_bytes,
                captcha_url: cap_url,
                for_2fa_send: false,
                send_option: None,
                message: None,
            });
        }

        if let Some(notification_url) = json.get("notificationUrl").and_then(|v| v.as_str()) {
            if ["callback", "SetEmail", "BindAppealOrSafePhone"]
                .iter()
                .any(|k| notification_url.contains(k))
            {
                return Ok(AuthStep::ActionRequired {
                    url: notification_url.to_string(),
                });
            }

            let parsed = Url::parse(notification_url).map_err(|_| {
                MiError::Auth(format!("Invalid notificationUrl: {notification_url}"))
            })?;
            let context = parsed
                .query_pairs()
                .find(|(k, _)| k == "context")
                .map(|(_, v)| v.into_owned())
                .ok_or_else(|| {
                    MiError::Auth(format!(
                        "Missing context parameter in notificationUrl: {notification_url}"
                    ))
                })?;

            let sid = self
                .last_init
                .as_ref()
                .map(|i| i.sid.as_str())
                .unwrap_or("passport");

            let list_resp = self
                .client
                .get(LIST_URL)
                .query(&[
                    ("sid", sid),
                    ("supportedMask", "0"),
                    ("context", context.as_str()),
                ])
                .send()
                .await?;
            let list_text = list_resp.text().await?;
            let list_json = parse_xiaomi_json(&list_text)?;

            let mut options = Vec::new();
            if let Some(arr) = list_json.get("options").and_then(|v| v.as_array()) {
                if arr.iter().any(|x| x.as_i64() == Some(4)) {
                    options.push(TwoFactorOption::Phone);
                }
                if arr.iter().any(|x| x.as_i64() == Some(8)) {
                    options.push(TwoFactorOption::Email);
                }
            }
            if options.is_empty() {
                return Err(MiError::Auth(format!(
                    "No supported 2FA options found: {list_json}"
                )));
            }

            return Ok(AuthStep::TwoFactorRequired { options, context });
        }

        let mut cookie_map = extract_cookies_from_headers(&headers);
        for key in ["deviceId", "passToken", "userId"] {
            if !cookie_map.contains_key(key) {
                if let Some(v) = json.get(key) {
                    if let Some(s) = v.as_str() {
                        cookie_map.insert(key.into(), s.into());
                    } else if let Some(n) = v.as_i64() {
                        cookie_map.insert(key.into(), n.to_string());
                    }
                }
            }
        }

        let token = extract_pass_token(&cookie_map, &json)?;
        // Clear credential hash from memory once login completes
        self.last_hash = None;
        Ok(AuthStep::Success(token))
    }

    /// Re-fetch the current CAPTCHA image bytes for refresh.
    pub async fn refresh_captcha_image(&self) -> Result<Vec<u8>> {
        let url = self
            .last_captcha_url
            .as_deref()
            .ok_or_else(|| MiError::Auth("No active CAPTCHA URL to refresh".into()))?;
        let sep = if url.contains('?') { '&' } else { '?' };
        let ts = chrono::Utc::now().timestamp_millis();
        let bytes = self
            .client
            .get(format!("{url}{sep}_t={ts}"))
            .send()
            .await?
            .bytes()
            .await?
            .to_vec();
        Ok(bytes)
    }

    /// Check remaining daily SMS/Email 2FA quota.
    pub async fn check_2fa_quota(&self, option: TwoFactorOption) -> Result<i64> {
        let form = [
            ("addressType", option.address_type()),
            ("contentType", "160040"),
            ("_json", "true"),
        ];
        let resp = self.client.post(USERQUOTA_URL).form(&form).send().await?;
        let text = resp.text().await?;
        let json = parse_xiaomi_json(&text)?;
        let info = json
            .get("info")
            .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
            .unwrap_or(0);
        Ok(info)
    }

    /// Send a 2FA ticket via Phone SMS or Email, optionally with a CAPTCHA `icode`.
    pub async fn send_2fa_code(
        &mut self,
        option: TwoFactorOption,
        captcha_code: Option<&str>,
    ) -> Result<TwoFactorSendResult> {
        let url = match option {
            TwoFactorOption::Email => SEND_EM_TICKET,
            TwoFactorOption::Phone => SEND_PH_TICKET,
        };

        let mut req = self.client.post(url);
        if let Some(code) = captcha_code {
            req = req.form(&[("icode", code.trim()), ("_json", "true")]);
        }

        let resp = req.send().await?;
        let text = resp.text().await?;
        let json = parse_xiaomi_json(&text)?;
        let code = json.get("code").and_then(|v| v.as_i64()).unwrap_or(-1);

        match code {
            0 => Ok(TwoFactorSendResult::Sent),
            87001 => {
                let cap_path = json
                    .get("captchaUrl")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .or(self.last_captcha_url.as_deref())
                    .ok_or_else(|| {
                        MiError::Auth("2FA CAPTCHA required but captchaUrl is missing".into())
                    })?;
                let cap_url = if cap_path.starts_with("http") {
                    cap_path.to_string()
                } else {
                    format!("{BASE_URL}{cap_path}")
                };
                self.last_captcha_url = Some(cap_url.clone());
                let image_bytes = self
                    .client
                    .get(&cap_url)
                    .send()
                    .await?
                    .bytes()
                    .await?
                    .to_vec();
                Ok(TwoFactorSendResult::CaptchaRequired {
                    image_bytes,
                    captcha_url: cap_url,
                })
            }
            20024 => {
                let wt = json
                    .pointer("/data/wt")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(60);
                Ok(TwoFactorSendResult::Cooldown { wait_secs: wt })
            }
            70022 => Ok(TwoFactorSendResult::Error(
                json.get("tips")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Rate limit reached")
                    .to_string(),
            )),
            _ => Ok(TwoFactorSendResult::Error(json.to_string())),
        }
    }

    /// Verify a 2FA code ticket and complete the login flow.
    pub async fn verify_2fa_code(
        &mut self,
        option: TwoFactorOption,
        ticket: &str,
    ) -> Result<AuthStep> {
        let url = match option {
            TwoFactorOption::Email => VERIFY_EM,
            TwoFactorOption::Phone => VERIFY_PH,
        };
        let resp = self
            .client
            .post(url)
            .form(&[
                ("ticket", ticket.trim()),
                ("trust", "true"),
                ("_json", "true"),
            ])
            .send()
            .await?;
        let text = resp.text().await?;
        let json = parse_xiaomi_json(&text)?;
        let code = json.get("code").and_then(|v| v.as_i64()).unwrap_or(-1);

        if code == 70014 {
            return Ok(AuthStep::InvalidCredentials("Invalid 2FA code.".into()));
        }
        if code != 0 {
            return Err(MiError::Auth(format!("2FA verification failed: {json}")));
        }

        let verify_loc = json
            .get("location")
            .and_then(|v| v.as_str())
            .ok_or_else(|| MiError::Auth(format!("Missing location after 2FA verify: {json}")))?;

        // Follow two non-redirect hops using the cookie-storing client? Wait: we want
        // to capture intermediate Location without auto-redirecting, using same cookie jar.
        let r1 = self.client.get(verify_loc).send().await?;
        let status = r1.status();
        if !(status.is_success() || status.is_redirection()) {
            return Err(MiError::Auth(format!(
                "2FA redirect failed with HTTP {status}"
            )));
        }
        let _ = r1.text().await;

        let init = self
            .last_init
            .clone()
            .ok_or_else(|| MiError::Auth("Missing login init state".into()))?;
        let mut form = init.to_form_params();
        if let Some(u) = &self.last_user {
            form.insert("user".into(), u.clone());
        }
        if let Some(h) = &self.last_hash {
            form.insert("hash".into(), h.clone());
        }
        self.post_auth2(form).await
    }
}

fn extract_pass_token(
    cookies: &HashMap<String, String>,
    raw_json: &serde_json::Value,
) -> Result<PassToken> {
    let missing: Vec<&str> = ["deviceId", "passToken", "userId"]
        .into_iter()
        .filter(|k| !cookies.contains_key(*k))
        .collect();
    if !missing.is_empty() {
        return Err(MiError::Auth(format!(
            "Login response missing required cookies: {} (response: {})",
            missing.join(", "),
            raw_json
        )));
    }
    Ok(PassToken {
        device_id: cookies["deviceId"].clone(),
        pass_token: cookies["passToken"].clone(),
        user_id: cookies["userId"].clone(),
    })
}

use serde::{Deserialize, Serialize};

use crate::auth::ServiceAuth;
use crate::community::version::{fetch_latest_version, AppVersion};
use crate::error::{MiError, Result};

pub const STATE_URL: &str = "https://sgp-api.buy.mi.com/bbs/api/global/user/bl-switch/state";
pub const APPLY_URL: &str = "https://sgp-api.buy.mi.com/bbs/api/global/apply/bl-auth";
pub const INFO_URL: &str = "https://sgp-api.buy.mi.com/bbs/api/global/user/data";

/// Exact Mi Community error code lookup matching `micommunity/parsers.py`.
pub fn check_code_response(code: i64, default_msg: &str) -> &str {
    match code {
        100001 => "参数错误 (Invalid parameter)",
        100002 => "csrf token 验证失败 (CSRF token verification failed)",
        100003 => "操作失败 (Operation failed)",
        100004 => "登录 (Login required / session expired)",
        100005 => "命中关键词（话题） (Blocked keyword)",
        100008 => "错误码 100008",
        100009 => "You have been banned from posting contents",
        100010 => "没有编辑权限 (No edit permission)",
        100011 => "用户名已经被占用 (Username already taken)",
        100012 => "用户已经修改过用户名 (Username already changed)",
        100013 => "没有新增权限 (No permission to add)",
        700001 => "delete account wait",
        700002 => "delete data done",
        700003 => "delete account done",
        1010020006 => "私信用户被拉黑 (Blocked from messaging)",
        _ => default_msg,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StateOutcome {
    /// 1 = granted, 2 = eligible to apply, 3 = account error / wait, 4 = registered < 30 days, -1 = api error
    pub code: i32,
    pub message: String,
    pub deadline_format: String,
    pub raw: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplyOutcome {
    /// 1 = success, 2 = account error, 3 = quota limit, 4 = failed, 5 = try in 1 min, 6 = try later, -1 = api error
    pub code: i32,
    pub message: String,
    pub server_ts: Option<i64>,
    pub raw: serde_json::Value,
}

pub fn parse_info(json: &serde_json::Value) -> Result<serde_json::Value> {
    let code = json.get("code").and_then(|v| v.as_i64()).unwrap_or(-1);
    if code != 0 {
        let default_msg = json.get("msg").and_then(|v| v.as_str()).unwrap_or("Unknown error");
        return Err(MiError::Api {
            code,
            message: check_code_response(code, default_msg).to_string(),
        });
    }
    Ok(json.get("data").cloned().unwrap_or(serde_json::Value::Null))
}

pub fn parse_state(json: &serde_json::Value) -> StateOutcome {
    let code = json.get("code").and_then(|v| v.as_i64()).unwrap_or(-1);
    if code != 0 {
        let default_msg = json.get("msg").and_then(|v| v.as_str()).unwrap_or("Unknown error");
        return StateOutcome {
            code: -1,
            message: check_code_response(code, default_msg).to_string(),
            deadline_format: String::new(),
            raw: json.clone(),
        };
    }

    let data = json.get("data").unwrap_or(&serde_json::Value::Null);
    let is_pass = data.get("is_pass").and_then(|v| v.as_i64()).unwrap_or(0);
    let button_state = data.get("button_state").and_then(|v| v.as_i64()).unwrap_or(0);
    let deadline_format = data
        .get("deadline_format")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    if is_pass == 1 {
        StateOutcome {
            code: 1,
            message: format!(
                "You have been granted access to unlock until Beijing time {deadline_format} (mm/dd/yyyy)"
            ),
            deadline_format,
            raw: json.clone(),
        }
    } else if button_state == 1 {
        StateOutcome {
            code: 2,
            message: "Apply for unlocking".into(),
            deadline_format,
            raw: json.clone(),
        }
    } else if button_state == 2 {
        StateOutcome {
            code: 3,
            message: format!("Account Error Please try again after {deadline_format} (mm/dd)"),
            deadline_format,
            raw: json.clone(),
        }
    } else {
        StateOutcome {
            code: 4,
            message: "Account must be registered over 30 days".into(),
            deadline_format,
            raw: json.clone(),
        }
    }
}

pub fn parse_apply(json: &serde_json::Value) -> ApplyOutcome {
    let server_ts = json.get("ts").and_then(|v| v.as_i64());
    let code = json.get("code").and_then(|v| v.as_i64()).unwrap_or(-1);
    if code != 0 {
        let default_msg = json.get("msg").and_then(|v| v.as_str()).unwrap_or("Unknown error");
        return ApplyOutcome {
            code: -1,
            message: check_code_response(code, default_msg).to_string(),
            server_ts,
            raw: json.clone(),
        };
    }

    let data = json.get("data").unwrap_or(&serde_json::Value::Null);
    let apply_result = data.get("apply_result").and_then(|v| v.as_i64()).unwrap_or(0);
    let deadline_format = data
        .get("deadline_format")
        .and_then(|v| v.as_str())
        .unwrap_or("");

    let (out_code, message) = match apply_result {
        1 => (1, "Application Successful".to_string()),
        2 | 4 => (
            2,
            format!("Account Error Please try again after {deadline_format} (mm/dd)"),
        ),
        3 => {
            let (d_date, d_time) = if deadline_format.is_empty() {
                ("", "00:00")
            } else if let Some((d, t)) = deadline_format.split_once(' ') {
                (d, t)
            } else {
                (deadline_format, "00:00")
            };
            (
                3,
                format!(
                    "Application quota limit reached, please try again after {d_date} (mm/dd) {d_time} (GMT+8)"
                ),
            )
        }
        5 => (
            4,
            "Sorry, application failed. Please try again later.".to_string(),
        ),
        6 => (5, "Please try again in a minute.".to_string()),
        7 => (6, "Please try again later.".to_string()),
        other => (-1, format!("Unknown apply_result: {other}")),
    };

    ApplyOutcome {
        code: out_code,
        message,
        server_ts,
        raw: json.clone(),
    }
}

/// Reusable keep-alive HTTP client for Mi Community API requests.
#[derive(Clone)]
pub struct CommunityClient {
    http: reqwest::Client,
    cookie_header: String,
    pub version: AppVersion,
}

impl CommunityClient {
    pub async fn new(service: &ServiceAuth, version: Option<AppVersion>) -> Result<Self> {
        let ver = match version {
            Some(v) => v,
            None => fetch_latest_version().await,
        };
        let token = service
            .cookies
            .get("new_bbs_serviceToken")
            .ok_or_else(|| {
                MiError::Auth("Service auth missing new_bbs_serviceToken cookie".into())
            })?;
        let device_id = &service.servicedata.device_id;
        let cookie_header = format!(
            "new_bbs_serviceToken={token};versionCode={};versionName={};deviceId={device_id};",
            ver.code(),
            ver.name()
        );

        static COMMUNITY_HTTP: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
        let http = if let Some(c) = COMMUNITY_HTTP.get() {
            c.clone()
        } else {
            let built = reqwest::Client::builder()
                .user_agent("okhttp/4.12.0")
                .gzip(true)
                .tcp_keepalive(Some(std::time::Duration::from_secs(30)))
                .timeout(std::time::Duration::from_secs(15))
                .build()?;
            let _ = COMMUNITY_HTTP.set(built);
            COMMUNITY_HTTP.get().expect("client initialized").clone()
        };

        Ok(Self {
            http,
            cookie_header,
            version: ver,
        })
    }

    pub async fn fetch_info(&self) -> Result<serde_json::Value> {
        let resp = self
            .http
            .get(INFO_URL)
            .header("Accept", "application/json")
            .header("Content-Type", "application/json; charset=utf-8")
            .header("Cookie", &self.cookie_header)
            .send()
            .await?;
        let json: serde_json::Value = resp.json().await?;
        parse_info(&json)
    }

    pub async fn fetch_state(&self) -> Result<StateOutcome> {
        let resp = self
            .http
            .get(STATE_URL)
            .header("Accept", "application/json")
            .header("Content-Type", "application/json; charset=utf-8")
            .header("Cookie", &self.cookie_header)
            .send()
            .await?;
        let json: serde_json::Value = resp.json().await?;
        Ok(parse_state(&json))
    }

    pub async fn apply(&self) -> Result<ApplyOutcome> {
        let resp = self
            .http
            .post(APPLY_URL)
            .header("Accept", "application/json")
            .header("Content-Type", "application/json; charset=utf-8")
            .header("Cookie", &self.cookie_header)
            .json(&serde_json::json!({ "is_retry": true }))
            .send()
            .await?;
        let json: serde_json::Value = resp.json().await?;
        Ok(parse_apply(&json))
    }
}

pub async fn fetch_community_info(service: &ServiceAuth) -> Result<serde_json::Value> {
    CommunityClient::new(service, None).await?.fetch_info().await
}

pub async fn fetch_unlock_state(service: &ServiceAuth) -> Result<StateOutcome> {
    CommunityClient::new(service, None).await?.fetch_state().await
}

pub async fn apply_unlock_permission(service: &ServiceAuth) -> Result<ApplyOutcome> {
    CommunityClient::new(service, None).await?.apply().await
}

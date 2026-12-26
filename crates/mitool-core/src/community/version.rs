use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const PLAY_STORE_URL: &str =
    "https://play.google.com/store/apps/details?id=com.mi.global.bbs&hl=en&gl=us";

pub const FALLBACK_VERSION: AppVersion = AppVersion {
    major: 5,
    minor: 4,
    patch: 11,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl AppVersion {
    pub fn name(&self) -> String {
        format!("{}.{}.{}", self.major, self.minor, self.patch)
    }

    pub fn code(&self) -> u32 {
        self.major * 100_000 + self.minor * 100 + self.patch
    }

    pub fn parse(s: &str) -> Option<Self> {
        let mut parts = s.trim().split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        Some(Self {
            major,
            minor,
            patch,
        })
    }
}

/// Extract the Mi Community version string from Google Play HTML `AF_initDataCallback` `ds:5`.
pub fn parse_version_from_play_html(html: &str) -> Option<AppVersion> {
    static CB_RE: OnceLock<Regex> = OnceLock::new();
    static DATA_RE: OnceLock<Regex> = OnceLock::new();

    let cb_re = CB_RE.get_or_init(|| {
        Regex::new(r"(?s)AF_initDataCallback[\s\S]*?</script").expect("valid cb regex")
    });
    let data_re = DATA_RE.get_or_init(|| {
        Regex::new(r"(?s)data:([\s\S]*?),\s*sideChannel:\s*\{\}\}\);</").expect("valid data regex")
    });

    for m in cb_re.find_iter(html) {
        let block = m.as_str();
        if !block.contains("ds:5'") {
            continue;
        }
        let Some(caps) = data_re.captures(block) else {
            continue;
        };
        let Ok(json) = serde_json::from_str::<serde_json::Value>(&caps[1]) else {
            continue;
        };
        if let Some(v_name) = json
            .pointer("/1/2/140/0/0/0")
            .and_then(|v| v.as_str())
        {
            if let Some(ver) = AppVersion::parse(v_name) {
                return Some(ver);
            }
        }
    }
    None
}

/// Fetch the latest Mi Community app version from Google Play (cached for 1 hour), falling back to `5.4.11`.
pub async fn fetch_latest_version() -> AppVersion {
    const CACHE_TTL: Duration = Duration::from_secs(3600);
    static VERSION_CACHE: OnceLock<Mutex<Option<(Instant, AppVersion)>>> = OnceLock::new();
    let cache = VERSION_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock() {
        if let Some((ts, ver)) = *guard {
            if ts.elapsed() < CACHE_TTL {
                return ver;
            }
        }
    }

    static PLAY_HTTP_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    let client = match PLAY_HTTP_CLIENT.get() {
        Some(c) => c,
        None => {
            let Ok(built) = reqwest::Client::builder()
                .timeout(Duration::from_secs(12))
                .build()
            else {
                return FALLBACK_VERSION;
            };
            let _ = PLAY_HTTP_CLIENT.set(built);
            PLAY_HTTP_CLIENT.get().expect("client initialized")
        }
    };

    let fetched = match client.get(PLAY_STORE_URL).send().await {
        Ok(resp) => match resp.text().await {
            Ok(html) => parse_version_from_play_html(&html).unwrap_or(FALLBACK_VERSION),
            Err(_) => FALLBACK_VERSION,
        },
        Err(_) => FALLBACK_VERSION,
    };

    if let Ok(mut guard) = cache.lock() {
        *guard = Some((Instant::now(), fetched));
    }
    fetched
}

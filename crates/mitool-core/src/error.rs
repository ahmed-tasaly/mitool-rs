use thiserror::Error;

pub type Result<T> = std::result::Result<T, MiError>;

#[derive(Error, Debug)]
pub enum MiError {
    #[error("Network error: {0}")]
    Network(#[from] reqwest::Error),

    #[error("HTTP error {status}: {message}")]
    Http { status: u16, message: String },

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("URL parse error: {0}")]
    Url(#[from] url::ParseError),

    #[error("Base64 decode error: {0}")]
    Base64(#[from] base64::DecodeError),

    #[error("Hex decode error: {0}")]
    Hex(#[from] hex::FromHexError),

    #[error("USB error: {0}")]
    Usb(String),

    #[error("USB device disconnected")]
    DeviceDisconnected,

    #[error("USB timeout: {0}")]
    Timeout(String),

    #[error("Device not found: {0}")]
    DeviceNotFound(String),

    #[error("Fastboot error: {0}")]
    Fastboot(String),

    #[error("ADB/MiAssistant error: {0}")]
    Adb(String),

    #[error("Authentication error: {0}")]
    Auth(String),

    #[error("Crypto error: {0}")]
    Crypto(String),

    #[error("API error (code {code}): {message}")]
    Api { code: i64, message: String },

    #[error("Unlock API error (code {code}): {message}")]
    UnlockApi {
        code: i64,
        message: String,
        raw: serde_json::Value,
    },

    #[error("ROM / archive error: {0}")]
    Archive(String),

    #[error("Script parse error: {0}")]
    ScriptParse(String),

    #[error("Validation error: {0}")]
    Validation(String),

    #[error("Operation cancelled")]
    Cancelled,

    #[error("NTP error: {0}")]
    Ntp(String),

    #[error("Not supported: {0}")]
    Unsupported(String),

    #[error("{0}")]
    Other(String),
}

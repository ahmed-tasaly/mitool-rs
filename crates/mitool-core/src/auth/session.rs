use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::error::{MiError, Result};

static DEFAULT_SESSION_DIR_OVERRIDE: OnceLock<PathBuf> = OnceLock::new();

/// Override the default session directory (used by Android to point at app `filesDir`).
pub fn set_default_session_dir(dir: PathBuf) {
    let _ = DEFAULT_SESSION_DIR_OVERRIDE.set(dir);
}

/// Persisted Xiaomi account authentication cookies for a given `sid`.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PassToken {
    #[serde(rename = "deviceId")]
    pub device_id: String,
    #[serde(rename = "passToken")]
    pub pass_token: String,
    #[serde(rename = "userId")]
    pub user_id: String,
}

impl std::fmt::Debug for PassToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PassToken")
            .field("device_id", &self.device_id)
            .field("pass_token", &"[REDACTED]")
            .field("user_id", &self.user_id)
            .finish()
    }
}

/// Validate a Xiaomi service identifier (`sid`) so it cannot escape the session directory.
pub fn validate_sid(sid: &str) -> Result<()> {
    let trimmed = sid.trim();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains("..")
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
    {
        return Err(MiError::Validation(format!(
            "Invalid service identifier (sid): '{sid}'"
        )));
    }
    Ok(())
}

impl PassToken {
    pub fn cookie_header(&self) -> String {
        format!(
            "deviceId={}; passToken={}; userId={}",
            self.device_id, self.pass_token, self.user_id
        )
    }
}

/// Manages session persistence on disk (compatible with desktop config dirs and Android app storage).
#[derive(Debug, Clone)]
pub struct SessionStore {
    base_dir: PathBuf,
}

impl SessionStore {
    pub fn new(base_dir: impl Into<PathBuf>) -> Self {
        Self {
            base_dir: base_dir.into(),
        }
    }

    /// Default platform-appropriate session directory.
    pub fn default_dir() -> PathBuf {
        if let Some(dir) = DEFAULT_SESSION_DIR_OVERRIDE.get() {
            return dir.clone();
        }
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("mitool")
            .join("sessions")
    }

    pub fn default_store() -> Self {
        Self::new(Self::default_dir())
    }

    pub fn base_dir(&self) -> &Path {
        &self.base_dir
    }

    pub fn session_path(&self, sid: &str) -> Result<PathBuf> {
        validate_sid(sid)?;
        Ok(self.base_dir.join(sid.trim()).join("session.json"))
    }

    pub fn load(&self, sid: &str) -> Result<Option<PassToken>> {
        let path = self.session_path(sid)?;
        if !path.exists() {
            return Ok(None);
        }
        let raw = std::fs::read_to_string(&path)?;
        match serde_json::from_str::<PassToken>(&raw) {
            Ok(token) => Ok(Some(token)),
            Err(e) => {
                // Match migate behavior: remove corrupted session file cleanly
                let _ = std::fs::remove_file(&path);
                Err(MiError::Auth(format!(
                    "Session file for '{sid}' was corrupted and removed: {e}"
                )))
            }
        }
    }

    pub fn save(&self, sid: &str, token: &PassToken) -> Result<()> {
        let path = self.session_path(sid)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&self.base_dir, std::fs::Permissions::from_mode(0o700));
                let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
            }
        }
        let json = serde_json::to_string_pretty(token)?;
        std::fs::write(&path, json)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }

    pub fn delete(&self, sid: &str) -> Result<bool> {
        let path = self.session_path(sid)?;
        if path.exists() {
            std::fs::remove_file(&path)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// List all saved sessions as `(sid, PassToken)`.
    pub fn list_all(&self) -> Vec<(String, PassToken)> {
        let mut results = Vec::new();
        let Ok(entries) = std::fs::read_dir(&self.base_dir) else {
            return results;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(sid) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if let Ok(Some(token)) = self.load(sid) {
                results.push((sid.to_string(), token));
            }
        }
        results.sort_by(|a, b| a.0.cmp(&b.0));
        results
    }
}

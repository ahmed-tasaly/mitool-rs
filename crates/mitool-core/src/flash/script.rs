use regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

use crate::error::{MiError, Result};

/// A single parsed step from a Xiaomi `flash_all*.sh` or `flash_all*.bat` script.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FlashStep {
    CheckProduct { expected: String },
    CheckAntiRollback { expected: String },
    Flash { partition: String, image_path: PathBuf },
    Erase { partition: String },
    SetActive { slot: String },
    Oem { args: String },
    Reboot,
}

impl FlashStep {
    pub fn display_summary(&self) -> String {
        match self {
            FlashStep::CheckProduct { expected } => format!("Verify product == {expected}"),
            FlashStep::CheckAntiRollback { expected } => format!("Verify anti >= {expected}"),
            FlashStep::Flash {
                partition,
                image_path,
            } => format!(
                "flash {partition} {}",
                image_path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default()
            ),
            FlashStep::Erase { partition } => format!("erase {partition}"),
            FlashStep::SetActive { slot } => format!("set_active {slot}"),
            FlashStep::Oem { args } => format!("oem {args}"),
            FlashStep::Reboot => "reboot".to_string(),
        }
    }

    pub fn is_destructive_lock(&self) -> bool {
        matches!(self, FlashStep::Oem { args } if args.trim().eq_ignore_ascii_case("lock"))
    }
}

/// Parse a Xiaomi Fastboot flash script (`.sh` or `.bat`) into typed `FlashStep` commands.
/// This allows pure-Rust flashing identically on Linux, Windows, and Android without bash/cmd.
pub fn parse_flash_script(script_path: &Path) -> Result<Vec<FlashStep>> {
    let content = std::fs::read_to_string(script_path)?;
    let rom_dir = script_path.parent().unwrap_or_else(|| Path::new("."));
    parse_flash_script_str(&content, rom_dir)
}

pub fn parse_flash_script_str(content: &str, rom_dir: &Path) -> Result<Vec<FlashStep>> {
    static PRODUCT_RE: OnceLock<Regex> = OnceLock::new();
    static ANTI_RE: OnceLock<Regex> = OnceLock::new();

    let product_re = PRODUCT_RE.get_or_init(|| {
        Regex::new(r#"(?i)product\s*:\s*\*?([A-Za-z0-9_.\-]+)"#).expect("valid product regex")
    });
    let anti_re = ANTI_RE.get_or_init(|| {
        Regex::new(r#"(?i)CURRENT_ANTI_VER\s*=\s*(\d+)"#).expect("valid anti regex")
    });

    let mut steps = Vec::new();

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty()
            || line.starts_with('#')
            || line.starts_with("::")
            || line.to_ascii_lowercase().starts_with("@echo")
            || line.to_ascii_lowercase().starts_with("rem ")
            || line.starts_with("echo ")
        {
            continue;
        }

        // Check anti-rollback version definition
        if let Some(caps) = anti_re.captures(line) {
            steps.push(FlashStep::CheckAntiRollback {
                expected: caps[1].to_string(),
            });
            continue;
        }

        // Check product assertion line
        if line.to_ascii_lowercase().contains("getvar product") {
            if let Some(caps) = product_re.captures(line) {
                steps.push(FlashStep::CheckProduct {
                    expected: caps[1].to_string(),
                });
                continue;
            }
        }

        if !line.to_ascii_lowercase().contains("fastboot") {
            continue;
        }

        // Split compound lines on `||` or `&&` and take the fastboot portion
        let fb_part = line
            .split("||")
            .next()
            .unwrap_or(line)
            .split("&&")
            .next()
            .unwrap_or(line)
            .trim();

        let tokens = tokenize_fastboot_line(fb_part);
        let Some(fb_idx) = tokens
            .iter()
            .position(|t| t.to_ascii_lowercase().contains("fastboot"))
        else {
            continue;
        };

        // Skip `$*` / `%*` argument placeholders immediately after fastboot
        let mut args = tokens[fb_idx + 1..]
            .iter()
            .filter(|t| *t != "$*" && *t != "%*")
            .map(|s| s.as_str())
            .collect::<Vec<_>>();

        // Strip trailing redirection like `2>&1` or `| grep ...`
        if let Some(pipe_pos) = args.iter().position(|t| *t == "|" || t.starts_with("2>")) {
            args.truncate(pipe_pos);
        }

        if args.is_empty() {
            continue;
        }

        match args[0].to_ascii_lowercase().as_str() {
            "flash" if args.len() >= 3 => {
                let partition = args[1].to_string();
                let image_path = resolve_rom_image_path(args[2], rom_dir)?;
                steps.push(FlashStep::Flash {
                    partition,
                    image_path,
                });
            }
            "erase" if args.len() >= 2 => {
                steps.push(FlashStep::Erase {
                    partition: args[1].to_string(),
                });
            }
            "set_active" if args.len() >= 2 => {
                steps.push(FlashStep::SetActive {
                    slot: args[1].to_string(),
                });
            }
            "oem" if args.len() >= 2 => {
                steps.push(FlashStep::Oem {
                    args: args[1..].join(" "),
                });
            }
            "reboot" => {
                steps.push(FlashStep::Reboot);
            }
            _ => {}
        }
    }

    Ok(steps)
}

fn tokenize_fastboot_line(line: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut quote_char = '"';

    for ch in line.chars() {
        if in_quotes {
            if ch == quote_char {
                in_quotes = false;
            } else {
                cur.push(ch);
            }
        } else if ch == '"' || ch == '\'' {
            in_quotes = true;
            quote_char = ch;
        } else if ch.is_whitespace() {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

fn resolve_rom_image_path(raw: &str, rom_dir: &Path) -> Result<PathBuf> {
    let mut s = raw
        .replace("$(dirname $0)/", "")
        .replace("`dirname $0`/", "")
        .replace("%~dp0", "")
        .replace('\\', "/");
    if let Some(stripped) = s.strip_prefix("./") {
        s = stripped.to_string();
    }
    let trimmed = s.trim_start_matches('/');
    let mut rel = PathBuf::new();
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(p) => rel.push(p),
            Component::CurDir => continue,
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(MiError::ScriptParse(format!(
                    "Unsafe image path in flash script: '{raw}'"
                )));
            }
        }
    }
    if rel.as_os_str().is_empty() {
        return Err(MiError::ScriptParse(format!(
            "Empty image path in flash script: '{raw}'"
        )));
    }
    Ok(rom_dir.join(rel))
}

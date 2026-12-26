use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use tar::Archive;

use crate::error::{MiError, Result};

pub const ARCHIVE_EXTENSION: &str = "tgz";
pub const IMAGES_FOLDER: &str = "images";

pub const FLASH_SCRIPT_STEMS: &[(&str, &str, bool)] = &[
    ("flash_all", "Flash all without locking bootloader", false),
    ("flash_all_lock", "Flash all and LOCK bootloader", true),
    (
        "flash_all_except_data_storage",
        "Flash all except data storage",
        false,
    ),
    (
        "flash_all_except_storage",
        "Flash all except storage",
        false,
    ),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RomKind {
    TgzArchive,
    ExtractedDir,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RomEntry {
    pub path: PathBuf,
    pub name: String,
    pub kind: RomKind,
    pub size_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlashScriptInfo {
    pub stem: String,
    pub label: String,
    pub path: PathBuf,
    pub locks_bootloader: bool,
}

/// Check whether a directory contains `images/` and at least one Xiaomi flash script.
pub fn is_flashable_dir(path: &Path) -> bool {
    let Ok(entries) = fs::read_dir(path) else {
        return false;
    };
    let mut has_images = false;
    let mut has_script = false;

    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str == IMAGES_FOLDER && entry.path().is_dir() {
            has_images = true;
        }
        for (stem, _, _) in FLASH_SCRIPT_STEMS {
            if name_str == format!("{stem}.sh") || name_str == format!("{stem}.bat") {
                has_script = true;
            }
        }
        if has_images && has_script {
            return true;
        }
    }
    false
}

/// Return available flash scripts in an extracted ROM folder (prefers `.sh`, also lists `.bat`).
pub fn available_flash_scripts(rom_dir: &Path) -> Vec<FlashScriptInfo> {
    let mut scripts = Vec::new();
    for &(stem, label, locks) in FLASH_SCRIPT_STEMS {
        let sh = rom_dir.join(format!("{stem}.sh"));
        let bat = rom_dir.join(format!("{stem}.bat"));
        if sh.exists() {
            scripts.push(FlashScriptInfo {
                stem: stem.to_string(),
                label: label.to_string(),
                path: sh,
                locks_bootloader: locks,
            });
        } else if bat.exists() {
            scripts.push(FlashScriptInfo {
                stem: stem.to_string(),
                label: label.to_string(),
                path: bat,
                locks_bootloader: locks,
            });
        }
    }
    scripts
}

/// Recursively scan a directory for `.tgz` fastboot ROM archives and extracted ROM folders.
pub fn find_roms(root: &Path) -> Vec<RomEntry> {
    let mut results = Vec::new();
    scan_dir(root, 0, &mut results);
    results.sort_by(|a, b| a.name.cmp(&b.name));
    results
}

fn scan_dir(dir: &Path, depth: usize, out: &mut Vec<RomEntry>) {
    if depth > 6 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if path.is_file() {
            let is_tgz = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case(ARCHIVE_EXTENSION))
                .unwrap_or(false);
            if is_tgz {
                let size_bytes = entry.metadata().ok().map(|m| m.len());
                out.push(RomEntry {
                    path,
                    name,
                    kind: RomKind::TgzArchive,
                    size_bytes,
                });
            }
        } else if path.is_dir() {
            if name == "Android" {
                continue;
            }
            if is_flashable_dir(&path) {
                out.push(RomEntry {
                    path,
                    name,
                    kind: RomKind::ExtractedDir,
                    size_bytes: None,
                });
            } else {
                scan_dir(&path, depth + 1, out);
            }
        }
    }
}

/// Safely strip the leading top-level directory component and reject path traversal.
pub fn safe_strip_member_path(dest: &Path, member_path: &Path) -> Option<PathBuf> {
    let comps: Vec<Component<'_>> = member_path.components().collect();
    if comps.len() <= 1 {
        return None;
    }
    let mut rel = PathBuf::new();
    for comp in &comps[1..] {
        match comp {
            Component::Normal(part) => rel.push(part),
            Component::CurDir => continue,
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if rel.as_os_str().is_empty() {
        return None;
    }
    let candidate = dest.join(&rel);
    if !candidate.starts_with(dest) {
        return None;
    }
    Some(candidate)
}

/// Safely extract a `.tgz` fastboot ROM archive into `<parent>/<stem>_extracted`.
pub fn extract_rom_tgz<F>(archive_path: &Path, on_progress: F) -> Result<PathBuf>
where
    F: FnMut(u64, u64, &str),
{
    extract_rom_tgz_cancellable(archive_path, None, on_progress)
}

/// Safely extract a `.tgz` fastboot ROM archive into `<parent>/<stem>_extracted` via atomic staging,
/// supporting cancellation without destroying any previously extracted valid folder.
pub fn extract_rom_tgz_cancellable<F>(
    archive_path: &Path,
    cancel: Option<&AtomicBool>,
    mut on_progress: F,
) -> Result<PathBuf>
where
    F: FnMut(u64, u64, &str),
{
    let stem = archive_path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| MiError::Archive("Invalid archive filename".into()))?;
    let parent = archive_path.parent().unwrap_or_else(|| Path::new("."));
    let dest = parent.join(format!("{stem}_extracted"));
    let staging = parent.join(format!(".{stem}_extracted_staging_{}", std::process::id()));

    if staging.exists() {
        let _ = fs::remove_dir_all(&staging);
    }
    fs::create_dir_all(&staging)?;

    let extract_res: Result<()> = (|| {
        let total_compressed = fs::metadata(archive_path)?.len().max(1);
        let file = BufReader::with_capacity(256 * 1024, File::open(archive_path)?);
        let bytes_read = Arc::new(AtomicU64::new(0));
        let counting = CountingReader::new(file, bytes_read.clone());
        let gz = GzDecoder::new(counting);
        let mut archive = Archive::new(gz);

        let mut copy_buf = vec![0u8; 256 * 1024];

        for entry_res in archive.entries()? {
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                return Err(MiError::Cancelled);
            }
            let mut entry = entry_res?;
            let raw_path = entry.path()?.into_owned();
            let Some(target_path) = safe_strip_member_path(&staging, &raw_path) else {
                continue;
            };

            let entry_name = target_path
                .strip_prefix(&staging)
                .unwrap_or(&target_path)
                .to_string_lossy()
                .to_string();

            if entry.header().entry_type().is_dir() {
                fs::create_dir_all(&target_path)?;
            } else if entry.header().entry_type().is_file() {
                if let Some(p) = target_path.parent() {
                    fs::create_dir_all(p)?;
                }
                let mut out_file = BufWriter::with_capacity(256 * 1024, File::create(&target_path)?);
                loop {
                    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                        return Err(MiError::Cancelled);
                    }
                    let n = entry.read(&mut copy_buf)?;
                    if n == 0 {
                        break;
                    }
                    out_file.write_all(&copy_buf[..n])?;
                }
                out_file.flush()?;
            }
            let read_so_far = bytes_read.load(Ordering::Relaxed).min(total_compressed);
            on_progress(read_so_far, total_compressed, &entry_name);
        }

        if !is_flashable_dir(&staging) {
            return Err(MiError::Archive(format!(
                "'{}' is not a valid Xiaomi fastboot ROM archive (missing images/ or flash scripts)",
                archive_path.display()
            )));
        }
        Ok(())
    })();

    if let Err(e) = extract_res {
        let _ = fs::remove_dir_all(&staging);
        return Err(e);
    }

    if dest.exists() {
        fs::remove_dir_all(&dest)?;
    }
    fs::rename(&staging, &dest)?;
    Ok(dest)
}

struct CountingReader<R> {
    inner: R,
    bytes_read: Arc<AtomicU64>,
}

impl<R> CountingReader<R> {
    fn new(inner: R, bytes_read: Arc<AtomicU64>) -> Self {
        Self { inner, bytes_read }
    }
}

impl<R: Read> Read for CountingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.bytes_read.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

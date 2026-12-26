use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

use crate::error::{MiError, Result};
use crate::fce::range_client::RangeReader;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteZipEntry {
    pub method: u16,
    pub comp_size: u64,
    pub uncomp_size: u64,
    pub lh_offset: u64,
}

/// Remote ZIP / ZIP64 central directory parser using only HTTP Range requests.
pub struct RemoteZipParser {
    client: Arc<dyn RangeReader>,
    pub files: HashMap<String, RemoteZipEntry>,
}

impl RemoteZipParser {
    pub fn new(client: Arc<dyn RangeReader>) -> Self {
        Self {
            client,
            files: HashMap::new(),
        }
    }

    pub async fn parse(&mut self) -> Result<&HashMap<String, RemoteZipEntry>> {
        let file_size = self.client.get_size().await?;
        let read_size = file_size.min(65536);
        let tail = self
            .client
            .fetch_range(file_size - read_size, file_size)
            .await?;

        let eocd_pos = find_sig_rev(&tail, b"PK\x05\x06").ok_or_else(|| {
            MiError::Archive(
                "Invalid ZIP file: EOCD signature not found (check that the URL is a direct link)."
                    .into(),
            )
        })?;
        if tail.len() - eocd_pos < 22 {
            return Err(MiError::Archive("Truncated ZIP EOCD record".into()));
        }

        let eocd = &tail[eocd_pos..];
        let mut cd_size = u32::from_le_bytes(eocd[12..16].try_into().unwrap()) as u64;
        let mut cd_offset = u32::from_le_bytes(eocd[16..20].try_into().unwrap()) as u64;

        if cd_offset == 0xFFFF_FFFF || cd_size == 0xFFFF_FFFF {
            if let Some(loc_pos) = find_sig_rev(&tail, b"PK\x06\x07") {
                if tail.len() - loc_pos >= 20 {
                    let end64_pos =
                        u64::from_le_bytes(tail[loc_pos + 8..loc_pos + 16].try_into().unwrap());
                    let end64 = self.client.fetch_range(end64_pos, end64_pos + 56).await?;
                    if end64.len() >= 56 && &end64[0..4] == b"PK\x06\x06" {
                        cd_size = u64::from_le_bytes(end64[40..48].try_into().unwrap());
                        cd_offset = u64::from_le_bytes(end64[48..56].try_into().unwrap());
                    }
                }
            }
        }

        let cd_end = cd_offset
            .checked_add(cd_size)
            .ok_or_else(|| MiError::Archive("ZIP central directory offset overflow".into()))?;
        let cd_data = self.client.fetch_range(cd_offset, cd_end).await?;

        let mut pos = 0usize;
        while pos + 46 <= cd_data.len() {
            if &cd_data[pos..pos + 4] != b"PK\x01\x02" {
                break;
            }
            let h = &cd_data[pos..pos + 46];
            let method = u16::from_le_bytes(h[10..12].try_into().unwrap());
            let mut comp_size = u32::from_le_bytes(h[20..24].try_into().unwrap()) as u64;
            let mut uncomp_size = u32::from_le_bytes(h[24..28].try_into().unwrap()) as u64;
            let name_len = u16::from_le_bytes(h[28..30].try_into().unwrap()) as usize;
            let extra_len = u16::from_le_bytes(h[30..32].try_into().unwrap()) as usize;
            let comment_len = u16::from_le_bytes(h[32..34].try_into().unwrap()) as usize;
            let mut lh_offset = u32::from_le_bytes(h[42..46].try_into().unwrap()) as u64;

            let name_end = pos + 46 + name_len;
            let extra_end = name_end + extra_len;
            if extra_end > cd_data.len() {
                break;
            }

            let fname = String::from_utf8_lossy(&cd_data[pos + 46..name_end]).to_string();
            let extra = &cd_data[name_end..extra_end];

            // Parse ZIP64 extra field (header ID 0x0001)
            if uncomp_size == 0xFFFF_FFFF
                || comp_size == 0xFFFF_FFFF
                || lh_offset == 0xFFFF_FFFF
            {
                let mut ep = 0usize;
                while ep + 4 <= extra.len() {
                    let hid = u16::from_le_bytes(extra[ep..ep + 2].try_into().unwrap());
                    let dsz = u16::from_le_bytes(extra[ep + 2..ep + 4].try_into().unwrap()) as usize;
                    if hid == 0x0001 && ep + 4 + dsz <= extra.len() {
                        let field = &extra[ep + 4..ep + 4 + dsz];
                        let mut fp = 0usize;
                        if uncomp_size == 0xFFFF_FFFF && fp + 8 <= field.len() {
                            uncomp_size = u64::from_le_bytes(field[fp..fp + 8].try_into().unwrap());
                            fp += 8;
                        }
                        if comp_size == 0xFFFF_FFFF && fp + 8 <= field.len() {
                            comp_size = u64::from_le_bytes(field[fp..fp + 8].try_into().unwrap());
                            fp += 8;
                        }
                        if lh_offset == 0xFFFF_FFFF && fp + 8 <= field.len() {
                            lh_offset = u64::from_le_bytes(field[fp..fp + 8].try_into().unwrap());
                        }
                        break;
                    }
                    ep += 4 + dsz;
                }
            }

            self.files.insert(
                fname,
                RemoteZipEntry {
                    method,
                    comp_size,
                    uncomp_size,
                    lh_offset,
                },
            );

            pos = extra_end + comment_len;
        }

        Ok(&self.files)
    }

    pub async fn get_data_start(&self, fname: &str) -> Result<u64> {
        let info = self
            .files
            .get(fname)
            .ok_or_else(|| MiError::Archive(format!("Entry '{fname}' not found in ZIP")))?;
        let hdr_end = info
            .lh_offset
            .checked_add(30)
            .ok_or_else(|| MiError::Archive("ZIP local header offset overflow".into()))?;
        let head = self.client.fetch_range(info.lh_offset, hdr_end).await?;
        if head.len() < 30 || &head[0..4] != b"PK\x03\x04" {
            return Err(MiError::Archive(format!(
                "Invalid local file header for '{fname}'"
            )));
        }
        let n_len = u16::from_le_bytes(head[26..28].try_into().unwrap()) as u64;
        let x_len = u16::from_le_bytes(head[28..30].try_into().unwrap()) as u64;
        hdr_end
            .checked_add(n_len)
            .and_then(|v| v.checked_add(x_len))
            .ok_or_else(|| MiError::Archive("ZIP data offset overflow".into()))
    }
}

fn find_sig_rev(haystack: &[u8], needle: &[u8; 4]) -> Option<usize> {
    if haystack.len() < 4 {
        return None;
    }
    (0..=haystack.len() - 4)
        .rev()
        .find(|&i| &haystack[i..i + 4] == needle)
}

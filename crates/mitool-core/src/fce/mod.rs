pub mod direct;
pub mod fasturl;
pub mod payload;
pub mod range_client;
pub mod zip_parser;

pub use direct::{extract_direct, extract_direct_cancellable};
pub use fasturl::{fasturl, XIAOMI_FAST_DOMAIN};
pub use payload::{
    decompress_payload_op, extract_payload_partition, extract_payload_partition_cancellable,
    list_payload_partitions, parse_payload_manifest, PartitionSummary, PayloadOp,
};
pub use range_client::{HttpRangeClient, RangeReader, SubRangeClient};
pub use zip_parser::{RemoteZipEntry, RemoteZipParser};

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use crate::error::{MiError, Result};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum RemoteItemKind {
    ZipFile { method: u16 },
    PayloadPartition { num_ops: usize },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteArchiveItem {
    pub name: String,
    pub display_path: String,
    pub size_bytes: u64,
    pub kind: RemoteItemKind,
    /// Path of nested stored ZIP if inside one.
    pub nested_zip: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteArchiveInfo {
    pub original_url: String,
    pub effective_url: String,
    pub archive_size: u64,
    pub items: Vec<RemoteArchiveItem>,
}

/// Inspect a remote firmware ZIP archive via HTTP Range requests, listing all files
/// and any partitions inside `payload.bin` (including inside nested stored ZIPs).
pub async fn inspect_remote_archive(url: &str) -> Result<RemoteArchiveInfo> {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err(MiError::Validation(
            "Invalid URL: must start with http:// or https://".into(),
        ));
    }
    let effective = fasturl(url);
    let client = Arc::new(HttpRangeClient::new(&effective, 12)?);
    let archive_size = client.get_size().await?;

    let mut parser = RemoteZipParser::new(client.clone());
    parser.parse().await?;

    let mut items = Vec::new();
    collect_items(client, &parser, None, &mut items).await?;

    Ok(RemoteArchiveInfo {
        original_url: url.to_string(),
        effective_url: effective,
        archive_size,
        items,
    })
}

fn collect_items<'a>(
    client: Arc<dyn RangeReader>,
    parser: &'a RemoteZipParser,
    nested_zip: Option<String>,
    out: &'a mut Vec<RemoteArchiveItem>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send + 'a>> {
    Box::pin(async move {
        let mut names: Vec<_> = parser.files.keys().cloned().collect();
        names.sort();

        for name in names {
            let entry = &parser.files[&name];
            if name.ends_with('/') {
                continue;
            }
            out.push(RemoteArchiveItem {
                name: name.rsplit('/').next().unwrap_or(&name).to_string(),
                display_path: match &nested_zip {
                    Some(nz) => format!("{nz} :: {name}"),
                    None => name.clone(),
                },
                size_bytes: entry.uncomp_size.max(entry.comp_size),
                kind: RemoteItemKind::ZipFile {
                    method: entry.method,
                },
                nested_zip: nested_zip.clone(),
            });

            if name == "payload.bin" {
                if let Ok(parts) = list_payload_partitions(client.as_ref(), parser).await {
                    for p in parts {
                        out.push(RemoteArchiveItem {
                            name: format!("{}.img", p.name),
                            display_path: format!("payload.bin :: {}.img", p.name),
                            size_bytes: p.size_bytes,
                            kind: RemoteItemKind::PayloadPartition { num_ops: p.num_ops },
                            nested_zip: nested_zip.clone(),
                        });
                    }
                }
            }
        }

        // Also peek into top-level nested stored ZIPs
        if nested_zip.is_none() {
            for (zname, info) in &parser.files {
                if zname.to_ascii_lowercase().ends_with(".zip") && info.method == 0 {
                    if let Ok(data_start) = parser.get_data_start(zname).await {
                        let sub = Arc::new(SubRangeClient::new(
                            client.clone(),
                            data_start,
                            info.comp_size,
                        ));
                        let mut sub_parser = RemoteZipParser::new(sub.clone());
                        if sub_parser.parse().await.is_ok() {
                            let _ = collect_items(sub, &sub_parser, Some(zname.clone()), out).await;
                        }
                    }
                }
            }
        }

        Ok(())
    })
}

/// Validate and extract a safe single-component filename for FCE output.
pub fn safe_output_filename(target_filename: &str) -> Result<String> {
    let trimmed = target_filename.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
    {
        return Err(MiError::Validation(format!(
            "Unsafe output filename: '{target_filename}'"
        )));
    }
    Ok(trimmed.to_string())
}

/// Extract a single file or `payload.bin` partition from a remote firmware ZIP without downloading the whole archive.
pub async fn extract_remote_item<F>(
    url: &str,
    target_filename: &str,
    out_dir: &Path,
    concurrency: usize,
    on_progress: F,
) -> Result<PathBuf>
where
    F: FnMut(u64, u64) + Send,
{
    extract_remote_item_cancellable(url, target_filename, out_dir, concurrency, None, on_progress)
        .await
}

/// Cancellable variant of `extract_remote_item`.
pub async fn extract_remote_item_cancellable<F>(
    url: &str,
    target_filename: &str,
    out_dir: &Path,
    concurrency: usize,
    cancel: Option<Arc<AtomicBool>>,
    mut on_progress: F,
) -> Result<PathBuf>
where
    F: FnMut(u64, u64) + Send,
{
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err(MiError::Validation(
            "Invalid URL: must start with http:// or https://".into(),
        ));
    }
    let safe_name = safe_output_filename(target_filename)?;
    std::fs::create_dir_all(out_dir)?;
    let effective = fasturl(url);
    let client: Arc<dyn RangeReader> = Arc::new(HttpRangeClient::new(&effective, concurrency.max(1))?);
    let mut parser = RemoteZipParser::new(client.clone());
    parser.parse().await?;

    let out_path = out_dir.join(&safe_name);
    let partition_name = safe_name.strip_suffix(".img").unwrap_or(&safe_name);

    let found = find_and_extract(
        client,
        &parser,
        &safe_name,
        partition_name,
        &out_path,
        concurrency.max(1),
        cancel,
        &mut on_progress,
    )
    .await?;

    if found {
        Ok(out_path)
    } else {
        Err(MiError::Archive(format!(
            "'{safe_name}' not found in remote archive (searched payload.bin and nested ZIPs)"
        )))
    }
}

#[allow(clippy::too_many_arguments)]
fn find_and_extract<'a>(
    client: Arc<dyn RangeReader>,
    parser: &'a RemoteZipParser,
    filename: &'a str,
    partition_name: &'a str,
    out_path: &'a Path,
    concurrency: usize,
    cancel: Option<Arc<AtomicBool>>,
    on_progress: &'a mut (dyn FnMut(u64, u64) + Send),
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<bool>> + Send + 'a>> {
    Box::pin(async move {
        let lower_target = filename.to_ascii_lowercase();
        let exact_match = parser.files.keys().find(|f| {
            f.rsplit('/')
                .next()
                .unwrap_or(f)
                .eq_ignore_ascii_case(&lower_target)
        });

        if let Some(real_name) = exact_match {
            extract_direct_cancellable(
                client,
                parser,
                real_name,
                out_path,
                concurrency,
                cancel,
                &mut *on_progress,
            )
            .await?;
            return Ok(true);
        }

        if parser.files.contains_key("payload.bin") {
            match extract_payload_partition_cancellable(
                client.clone(),
                parser,
                partition_name,
                out_path,
                concurrency,
                cancel.clone(),
                &mut *on_progress,
            )
            .await
            {
                Ok(()) => return Ok(true),
                Err(MiError::Cancelled) => return Err(MiError::Cancelled),
                Err(_) => {}
            }
        }

        let nested: Vec<String> = parser
            .files
            .iter()
            .filter(|(k, v)| k.to_ascii_lowercase().ends_with(".zip") && v.method == 0)
            .map(|(k, _)| k.clone())
            .collect();

        for zname in nested {
            if let Ok(data_start) = parser.get_data_start(&zname).await {
                let comp_size = parser.files[&zname].comp_size;
                let sub = Arc::new(SubRangeClient::new(client.clone(), data_start, comp_size));
                let mut sub_parser = RemoteZipParser::new(sub.clone());
                if sub_parser.parse().await.is_ok() {
                    match find_and_extract(
                        sub,
                        &sub_parser,
                        filename,
                        partition_name,
                        out_path,
                        concurrency,
                        cancel.clone(),
                        on_progress,
                    )
                    .await
                    {
                        Ok(true) => return Ok(true),
                        Err(MiError::Cancelled) => return Err(MiError::Cancelled),
                        _ => {}
                    }
                }
            }
        }

        Ok(false)
    })
}

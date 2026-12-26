use flate2::write::DeflateDecoder;
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use tokio::sync::Semaphore;

use crate::error::{MiError, Result};
use crate::fce::range_client::RangeReader;
use crate::fce::zip_parser::RemoteZipParser;

const CHUNK_SIZE: u64 = 4 * 1024 * 1024; // 4 MiB

/// Extract a direct entry from a remote ZIP (method 0 stored in parallel, method 8 deflated sequentially).
pub async fn extract_direct<F>(
    client: Arc<dyn RangeReader>,
    parser: &RemoteZipParser,
    filename: &str,
    output_path: &Path,
    concurrency: usize,
    on_progress: F,
) -> Result<()>
where
    F: FnMut(u64, u64),
{
    extract_direct_cancellable(client, parser, filename, output_path, concurrency, None, on_progress)
        .await
}

pub async fn extract_direct_cancellable<F>(
    client: Arc<dyn RangeReader>,
    parser: &RemoteZipParser,
    filename: &str,
    output_path: &Path,
    concurrency: usize,
    cancel: Option<Arc<AtomicBool>>,
    mut on_progress: F,
) -> Result<()>
where
    F: FnMut(u64, u64),
{
    let entry = parser
        .files
        .get(filename)
        .ok_or_else(|| MiError::Archive(format!("Entry '{filename}' not found in ZIP")))?;
    let start_pos = parser.get_data_start(filename).await?;
    let comp_size = entry.comp_size;

    if entry.method == 8 {
        let end_pos = start_pos
            .checked_add(comp_size)
            .ok_or_else(|| MiError::Archive("ZIP entry range overflow".into()))?;
        let out_file = BufWriter::with_capacity(256 * 1024, File::create(output_path)?);
        let mut decoder = DeflateDecoder::new(out_file);
        let mut cur = start_pos;
        while cur < end_pos {
            if cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
                let _ = std::fs::remove_file(output_path);
                return Err(MiError::Cancelled);
            }
            let take = CHUNK_SIZE.min(end_pos - cur);
            let data = client.fetch_range(cur, cur + take).await?;
            decoder.write_all(&data)?;
            cur += take;
            on_progress(cur - start_pos, comp_size);
        }
        decoder.finish()?;
        Ok(())
    } else {
        if comp_size == 0 {
            File::create(output_path)?;
            on_progress(0, 0);
            return Ok(());
        }
        let file = File::create(output_path)?;
        file.set_len(comp_size)?;
        let file = Arc::new(std::sync::Mutex::new(file));
        let done = Arc::new(AtomicU64::new(0));
        let sem = Arc::new(Semaphore::new(concurrency.max(1)));

        let mut handles = Vec::new();
        let mut offset = 0u64;
        while offset < comp_size {
            let size = CHUNK_SIZE.min(comp_size - offset);
            let c = client.clone();
            let f = file.clone();
            let d = done.clone();
            let s = sem.clone();
            let cancel_flag = cancel.clone();
            let remote_off = start_pos + offset;
            let file_off = offset;

            handles.push(tokio::spawn(async move {
                let _permit = s
                    .acquire()
                    .await
                    .map_err(|_| MiError::Other("Semaphore closed".into()))?;
                if cancel_flag
                    .as_ref()
                    .is_some_and(|flag| flag.load(Ordering::Relaxed))
                {
                    return Err(MiError::Cancelled);
                }
                let data = c.fetch_range(remote_off, remote_off + size).await?;
                {
                    let mut guard = f
                        .lock()
                        .map_err(|_| MiError::Other("Output file lock poisoned".into()))?;
                    guard.seek(SeekFrom::Start(file_off))?;
                    guard.write_all(&data)?;
                }
                let prev = d.fetch_add(size, Ordering::Relaxed);
                Ok::<u64, MiError>(prev + size)
            }));

            offset += size;
        }

        for h in handles {
            match h.await {
                Ok(Ok(cur)) => on_progress(cur.min(comp_size), comp_size),
                Ok(Err(e)) => {
                    let _ = std::fs::remove_file(output_path);
                    return Err(e);
                }
                Err(e) => {
                    let _ = std::fs::remove_file(output_path);
                    return Err(MiError::Other(e.to_string()));
                }
            }
        }
        Ok(())
    }
}

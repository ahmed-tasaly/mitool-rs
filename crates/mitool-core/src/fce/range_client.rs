use reqwest::header::{ACCEPT_ENCODING, ACCEPT_RANGES, CONTENT_LENGTH, CONTENT_RANGE, RANGE};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use crate::error::{MiError, Result};

/// Heap-allocated `Send` future alias (avoids pulling in the full `futures` crate).
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Abstraction over byte-range data sources (HTTP URLs, nested ZIP sub-ranges, or in-memory buffers).
pub trait RangeReader: Send + Sync {
    fn get_size(&self) -> BoxFuture<'_, Result<u64>>;
    fn fetch_range(&self, start: u64, end: u64) -> BoxFuture<'_, Result<Vec<u8>>>;
}

/// Async HTTP Range-request client with retries and connection pooling.
pub struct HttpRangeClient {
    url: String,
    http: reqwest::Client,
    pub concurrency: usize,
}

impl HttpRangeClient {
    pub fn new(url: &str, concurrency: usize) -> Result<Self> {
        static RANGE_HTTP: OnceLock<reqwest::Client> = OnceLock::new();
        let http = if let Some(c) = RANGE_HTTP.get() {
            c.clone()
        } else {
            let built = reqwest::Client::builder()
                .user_agent("fcetool")
                .timeout(Duration::from_secs(60))
                .pool_max_idle_per_host(32)
                .build()?;
            let _ = RANGE_HTTP.set(built);
            RANGE_HTTP.get().expect("client initialized").clone()
        };
        Ok(Self {
            url: url.to_string(),
            http,
            concurrency: concurrency.max(1),
        })
    }
}

impl RangeReader for HttpRangeClient {
    fn get_size(&self) -> BoxFuture<'_, Result<u64>> {
        Box::pin(async move {
            let head = self
                .http
                .head(&self.url)
                .header(ACCEPT_ENCODING, "identity")
                .send()
                .await?;

            let accept_ranges = head
                .headers()
                .get(ACCEPT_RANGES)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("none");

            if accept_ranges.eq_ignore_ascii_case("none") {
                // Fallback probe with Range: bytes=0-0 (some CDNs omit Accept-Ranges on HEAD)
                let probe = self
                    .http
                    .get(&self.url)
                    .header(ACCEPT_ENCODING, "identity")
                    .header(RANGE, "bytes=0-0")
                    .send()
                    .await?;
                if probe.status().as_u16() == 206 {
                    if let Some(cr) = probe.headers().get(CONTENT_RANGE).and_then(|v| v.to_str().ok()) {
                        if let Some((_, total)) = cr.split_once('/') {
                            if let Ok(sz) = total.trim().parse::<u64>() {
                                return Ok(sz);
                            }
                        }
                    }
                }
                return Err(MiError::Archive(
                    "Server does not support HTTP Range requests; cannot extract remotely.".into(),
                ));
            }

            if head.status().is_success() {
                if let Some(cl) = head
                    .headers()
                    .get(CONTENT_LENGTH)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.parse::<u64>().ok())
                {
                    return Ok(cl);
                }
            }

            let probe = self
                .http
                .get(&self.url)
                .header(ACCEPT_ENCODING, "identity")
                .header(RANGE, "bytes=0-0")
                .send()
                .await?;
            let status = probe.status().as_u16();
            if status == 206 || status == 200 {
                if let Some(cr) = probe.headers().get(CONTENT_RANGE).and_then(|v| v.to_str().ok()) {
                    if let Some((_, total)) = cr.split_once('/') {
                        if let Ok(sz) = total.trim().parse::<u64>() {
                            return Ok(sz);
                        }
                    }
                }
                if let Some(cl) = probe
                    .headers()
                    .get(CONTENT_LENGTH)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.parse::<u64>().ok())
                {
                    return Ok(cl);
                }
            }

            Err(MiError::Http {
                status,
                message: "Could not determine remote file size".into(),
            })
        })
    }

    fn fetch_range(&self, start: u64, end: u64) -> BoxFuture<'_, Result<Vec<u8>>> {
        Box::pin(async move {
            if end <= start {
                return Ok(Vec::new());
            }
            let range_hdr = format!("bytes={}-{}", start, end - 1);
            let mut last_err = MiError::Other("Range request failed".into());
            for attempt in 0..3 {
                match self
                    .http
                    .get(&self.url)
                    .header(ACCEPT_ENCODING, "identity")
                    .header(RANGE, &range_hdr)
                    .send()
                    .await
                {
                    Ok(resp) => {
                        let status = resp.status().as_u16();
                        if status == 206 {
                            return Ok(resp.bytes().await?.to_vec());
                        } else if status == 200 {
                            return Err(MiError::Archive(
                                "Server returned HTTP 200 instead of 206 Partial Content".into(),
                            ));
                        } else {
                            last_err = MiError::Http {
                                status,
                                message: format!("Range {range_hdr} returned HTTP {status}"),
                            };
                        }
                    }
                    Err(e) => {
                        last_err = MiError::Network(e);
                    }
                }
                if attempt < 2 {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
            Err(last_err)
        })
    }
}

/// View into a nested stored ZIP slice inside a parent `RangeReader`.
pub struct SubRangeClient {
    parent: Arc<dyn RangeReader>,
    offset: u64,
    size: u64,
}

impl SubRangeClient {
    pub fn new(parent: Arc<dyn RangeReader>, offset: u64, size: u64) -> Self {
        Self {
            parent,
            offset,
            size,
        }
    }
}

impl RangeReader for SubRangeClient {
    fn get_size(&self) -> BoxFuture<'_, Result<u64>> {
        let size = self.size;
        Box::pin(async move { Ok(size) })
    }

    fn fetch_range(&self, start: u64, end: u64) -> BoxFuture<'_, Result<Vec<u8>>> {
        let real_start = self.offset + start;
        let real_end = self.offset + end;
        self.parent.fetch_range(real_start, real_end)
    }
}

/// In-memory `RangeReader` useful for unit testing ZIP/payload parsers.
pub struct MemoryRangeReader(pub Vec<u8>);

impl RangeReader for MemoryRangeReader {
    fn get_size(&self) -> BoxFuture<'_, Result<u64>> {
        let len = self.0.len() as u64;
        Box::pin(async move { Ok(len) })
    }

    fn fetch_range(&self, start: u64, end: u64) -> BoxFuture<'_, Result<Vec<u8>>> {
        let s = start.min(self.0.len() as u64) as usize;
        let e = end.min(self.0.len() as u64) as usize;
        let slice = self.0[s..e].to_vec();
        Box::pin(async move { Ok(slice) })
    }
}

use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use tokio::sync::Semaphore;

use crate::error::{MiError, Result};
use crate::fce::range_client::RangeReader;
use crate::fce::zip_parser::RemoteZipParser;

pub const OP_REPLACE: u64 = 0;
pub const OP_REPLACE_BZ: u64 = 1;
pub const OP_REPLACE_XZ: u64 = 8;
pub const OP_ZSTD: u64 = 14;
pub const BLOCK_SIZE: u64 = 4096;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PayloadOp {
    pub op_type: u64,
    pub data_offset: u64,
    pub data_length: u64,
    pub dst_extents: Vec<(u64, u64)>, // (start_block, num_blocks)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartitionSummary {
    pub name: String,
    pub size_bytes: u64,
    pub num_ops: usize,
}

fn read_varint(data: &[u8], pos: &mut usize) -> Result<u64> {
    let mut res = 0u64;
    let mut shift = 0u32;
    loop {
        if *pos >= data.len() {
            return Err(MiError::Archive("Truncated varint in payload manifest".into()));
        }
        let b = data[*pos];
        *pos += 1;
        res |= ((b & 0x7F) as u64) << shift;
        if (b & 0x80) == 0 {
            return Ok(res);
        }
        shift += 7;
        if shift >= 64 {
            return Err(MiError::Archive("Overflow in protobuf varint".into()));
        }
    }
}

fn skip_field(data: &[u8], pos: &mut usize, wire_type: u64) -> Result<()> {
    match wire_type {
        0 => {
            let _ = read_varint(data, pos)?;
        }
        1 => {
            *pos = pos.saturating_add(8).min(data.len());
        }
        2 => {
            let l = read_varint(data, pos)? as usize;
            *pos = pos.saturating_add(l).min(data.len());
        }
        5 => {
            *pos = pos.saturating_add(4).min(data.len());
        }
        _ => {}
    }
    Ok(())
}

fn parse_op(buf: &[u8]) -> Result<PayloadOp> {
    let mut pos = 0usize;
    let mut op = PayloadOp {
        op_type: 0,
        data_offset: 0,
        data_length: 0,
        dst_extents: Vec::new(),
    };
    while pos < buf.len() {
        let tag = read_varint(buf, &mut pos)?;
        let field = tag >> 3;
        let wt = tag & 7;
        match field {
            1 => op.op_type = read_varint(buf, &mut pos)?,
            2 => op.data_offset = read_varint(buf, &mut pos)?,
            3 => op.data_length = read_varint(buf, &mut pos)?,
            6 => {
                let l = read_varint(buf, &mut pos)? as usize;
                let end = (pos + l).min(buf.len());
                let mut sb = 0u64;
                let mut nb = 0u64;
                while pos < end {
                    let etag = read_varint(buf, &mut pos)?;
                    match etag >> 3 {
                        1 => sb = read_varint(buf, &mut pos)?,
                        2 => nb = read_varint(buf, &mut pos)?,
                        _ => skip_field(buf, &mut pos, etag & 7)?,
                    }
                }
                op.dst_extents.push((sb, nb));
            }
            _ => skip_field(buf, &mut pos, wt)?,
        }
    }
    Ok(op)
}

/// Parse a `DeltaArchiveManifest` protobuf buffer into `(partition_name, Vec<PayloadOp>)`.
pub fn parse_payload_manifest(data: &[u8]) -> Result<Vec<(String, Vec<PayloadOp>)>> {
    let mut pos = 0usize;
    let mut partitions = Vec::new();

    while pos < data.len() {
        let tag = read_varint(data, &mut pos)?;
        let field = tag >> 3;
        let wt = tag & 7;
        if field == 13 && wt == 2 {
            let len = read_varint(data, &mut pos)? as usize;
            let p_end = (pos + len).min(data.len());
            let mut cur = pos;
            let mut name = String::new();
            let mut ops = Vec::new();

            while cur < p_end {
                let ptag = read_varint(data, &mut cur)?;
                let pf = ptag >> 3;
                let pwt = ptag & 7;
                match pf {
                    1 => {
                        let slen = read_varint(data, &mut cur)? as usize;
                        let send = (cur + slen).min(p_end);
                        name = String::from_utf8_lossy(&data[cur..send]).to_string();
                        cur = send;
                    }
                    8 => {
                        let olen = read_varint(data, &mut cur)? as usize;
                        let oend = (cur + olen).min(p_end);
                        ops.push(parse_op(&data[cur..oend])?);
                        cur = oend;
                    }
                    _ => skip_field(data, &mut cur, pwt)?,
                }
            }
            if !name.is_empty() {
                partitions.push((name, ops));
            }
            pos = p_end;
        } else {
            skip_field(data, &mut pos, wt)?;
        }
    }

    Ok(partitions)
}

/// Decompress a single `payload.bin` operation payload (`REPLACE`, `REPLACE_BZ`, `REPLACE_XZ`, `ZSTD`).
pub fn decompress_payload_op(data: &[u8], op_type: u64) -> Result<Vec<u8>> {
    match op_type {
        OP_REPLACE => Ok(data.to_vec()),
        OP_REPLACE_BZ => {
            let mut dec = bzip2_rs::DecoderReader::new(Cursor::new(data));
            let mut out = Vec::new();
            dec.read_to_end(&mut out)?;
            Ok(out)
        }
        OP_REPLACE_XZ => {
            let mut reader = Cursor::new(data);
            let mut out = Vec::new();
            lzma_rs::xz_decompress(&mut reader, &mut out)
                .map_err(|e| MiError::Archive(format!("XZ decompress failed: {e}")))?;
            Ok(out)
        }
        OP_ZSTD => {
            let mut dec = ruzstd::StreamingDecoder::new(Cursor::new(data))
                .map_err(|e| MiError::Archive(format!("ZSTD init failed: {e}")))?;
            let mut out = Vec::new();
            dec.read_to_end(&mut out)?;
            Ok(out)
        }
        other => Err(MiError::Unsupported(format!(
            "Unsupported payload.bin operation type: {other}"
        ))),
    }
}

async fn fetch_payload_header_and_manifest(
    client: &dyn RangeReader,
    parser: &RemoteZipParser,
) -> Result<(u64, Vec<u8>)> {
    let offset = parser.get_data_start("payload.bin").await?;
    let header = client.fetch_range(offset, offset + 24).await?;
    if header.len() < 24 || &header[0..4] != b"CrAU" {
        return Err(MiError::Archive("Invalid payload.bin CrAU magic header".into()));
    }
    let m_size = u64::from_be_bytes(header[12..20].try_into().unwrap());
    let ms_size = u32::from_be_bytes(header[20..24].try_into().unwrap()) as u64;
    let m_data = client.fetch_range(offset + 24, offset + 24 + m_size).await?;
    let base_off = offset + 24 + m_size + ms_size;
    Ok((base_off, m_data))
}

/// List every partition contained inside `payload.bin` of a remote OTA ZIP.
pub async fn list_payload_partitions(
    client: &dyn RangeReader,
    parser: &RemoteZipParser,
) -> Result<Vec<PartitionSummary>> {
    let (_, m_data) = fetch_payload_header_and_manifest(client, parser).await?;
    let partitions = parse_payload_manifest(&m_data)?;
    let mut out = Vec::with_capacity(partitions.len());
    for (name, ops) in partitions {
        let size_bytes = ops
            .iter()
            .flat_map(|op| op.dst_extents.iter())
            .map(|(s, n)| (s + n) * BLOCK_SIZE)
            .max()
            .unwrap_or(0);
        out.push(PartitionSummary {
            name,
            size_bytes,
            num_ops: ops.len(),
        });
    }
    Ok(out)
}

/// Extract a single partition from `payload.bin` inside a remote OTA ZIP using batched HTTP Range requests.
pub async fn extract_payload_partition<F>(
    client: Arc<dyn RangeReader>,
    parser: &RemoteZipParser,
    partition_name: &str,
    out_path: &Path,
    concurrency: usize,
    on_progress: F,
) -> Result<()>
where
    F: FnMut(u64, u64),
{
    extract_payload_partition_cancellable(
        client,
        parser,
        partition_name,
        out_path,
        concurrency,
        None,
        on_progress,
    )
    .await
}

pub async fn extract_payload_partition_cancellable<F>(
    client: Arc<dyn RangeReader>,
    parser: &RemoteZipParser,
    partition_name: &str,
    out_path: &Path,
    concurrency: usize,
    cancel: Option<Arc<AtomicBool>>,
    mut on_progress: F,
) -> Result<()>
where
    F: FnMut(u64, u64),
{
    let (base_off, m_data) = fetch_payload_header_and_manifest(client.as_ref(), parser).await?;
    let partitions = parse_payload_manifest(&m_data)?;
    let (_, mut ops) = partitions
        .into_iter()
        .find(|(n, _)| n == partition_name)
        .ok_or_else(|| {
            MiError::Archive(format!("Partition '{partition_name}' not found in payload.bin"))
        })?;

    let max_sz = ops
        .iter()
        .flat_map(|op| op.dst_extents.iter())
        .map(|(s, n)| (s + n) * BLOCK_SIZE)
        .max()
        .unwrap_or(0);

    let file = File::create(out_path)?;
    file.set_len(max_sz)?;
    let file = Arc::new(std::sync::Mutex::new(file));

    ops.sort_by_key(|op| op.data_offset);

    // Batch adjacent operations (gap <= 1 MiB, batch <= 32 MiB)
    let mut batches: Vec<(Vec<PayloadOp>, u64, u64)> = Vec::new();
    let mut cur_ops = Vec::new();
    let mut b_start = 0u64;
    let mut b_end = 0u64;
    for op in ops {
        if op.data_length == 0 {
            continue;
        }
        let s = op.data_offset;
        let e = s.saturating_add(op.data_length);
        if cur_ops.is_empty() {
            cur_ops.push(op);
            b_start = s;
            b_end = e;
        } else if s.saturating_sub(b_end) <= 1_048_576 && e.saturating_sub(b_start) <= 33_554_432 {
            cur_ops.push(op);
            b_end = e;
        } else {
            batches.push((std::mem::take(&mut cur_ops), b_start, b_end));
            cur_ops.push(op);
            b_start = s;
            b_end = e;
        }
    }
    if !cur_ops.is_empty() {
        batches.push((cur_ops, b_start, b_end));
    }

    let total_batches = batches.len().max(1) as u64;
    let completed = Arc::new(AtomicU64::new(0));
    let sem = Arc::new(Semaphore::new(concurrency.max(1)));
    let mut handles = Vec::new();

    for (ops_in, start, end) in batches {
        let c = client.clone();
        let f = file.clone();
        let s = sem.clone();
        let comp_counter = completed.clone();
        let cancel_flag = cancel.clone();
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
            let raw = c.fetch_range(base_off + start, base_off + end).await?;
            let cancel_blocking = cancel_flag.clone();
            tokio::task::spawn_blocking(move || -> Result<()> {
                for op in ops_in {
                    if cancel_blocking
                        .as_ref()
                        .is_some_and(|flag| flag.load(Ordering::Relaxed))
                    {
                        return Err(MiError::Cancelled);
                    }
                    let r_start = (op.data_offset.saturating_sub(start)) as usize;
                    let r_end = r_start.saturating_add(op.data_length as usize);
                    let slice = raw.get(r_start..r_end).ok_or_else(|| {
                        MiError::Archive(format!(
                            "Payload op slice [{r_start}..{r_end}] out of bounds (fetched {} bytes)",
                            raw.len()
                        ))
                    })?;
                    let dec = decompress_payload_op(slice, op.op_type)?;
                    let mut ptr = 0usize;
                    let mut guard = f
                        .lock()
                        .map_err(|_| MiError::Other("Output file lock poisoned".into()))?;
                    for (sb, nb) in op.dst_extents {
                        let sz = (nb * BLOCK_SIZE) as usize;
                        let end_ptr = (ptr + sz).min(dec.len());
                        if ptr >= dec.len() {
                            break;
                        }
                        guard.seek(SeekFrom::Start(sb * BLOCK_SIZE))?;
                        guard.write_all(&dec[ptr..end_ptr])?;
                        ptr += sz;
                    }
                }
                Ok(())
            })
            .await
            .map_err(|e| MiError::Other(e.to_string()))??;
            Ok::<u64, MiError>(comp_counter.fetch_add(1, Ordering::Relaxed) + 1)
        }));
    }

    for h in handles {
        match h.await {
            Ok(Ok(done)) => on_progress(done, total_batches),
            Ok(Err(e)) => {
                let _ = std::fs::remove_file(out_path);
                return Err(e);
            }
            Err(e) => {
                let _ = std::fs::remove_file(out_path);
                return Err(MiError::Other(e.to_string()));
            }
        }
    }

    Ok(())
}

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use crate::error::{MiError, Result};

pub const SPARSE_HEADER_MAGIC: u32 = 0xED26_FF3A;
pub const SPARSE_HEADER_SIZE: usize = 28;
pub const CHUNK_HEADER_SIZE: usize = 12;

pub const CHUNK_TYPE_RAW: u16 = 0xCAC1;
pub const CHUNK_TYPE_FILL: u16 = 0xCAC2;
pub const CHUNK_TYPE_DONT_CARE: u16 = 0xCAC3;
pub const CHUNK_TYPE_CRC32: u16 = 0xCAC4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SparseHeader {
    pub magic: u32,
    pub major_version: u16,
    pub minor_version: u16,
    pub file_hdr_sz: u16,
    pub chunk_hdr_sz: u16,
    pub blk_sz: u32,
    pub total_blks: u32,
    pub total_chunks: u32,
    pub image_checksum: u32,
}

impl SparseHeader {
    pub fn parse(buf: &[u8]) -> Option<Self> {
        if buf.len() < SPARSE_HEADER_SIZE {
            return None;
        }
        let magic = u32::from_le_bytes(buf[0..4].try_into().ok()?);
        if magic != SPARSE_HEADER_MAGIC {
            return None;
        }
        Some(Self {
            magic,
            major_version: u16::from_le_bytes(buf[4..6].try_into().ok()?),
            minor_version: u16::from_le_bytes(buf[6..8].try_into().ok()?),
            file_hdr_sz: u16::from_le_bytes(buf[8..10].try_into().ok()?),
            chunk_hdr_sz: u16::from_le_bytes(buf[10..12].try_into().ok()?),
            blk_sz: u32::from_le_bytes(buf[12..16].try_into().ok()?),
            total_blks: u32::from_le_bytes(buf[16..20].try_into().ok()?),
            total_chunks: u32::from_le_bytes(buf[20..24].try_into().ok()?),
            image_checksum: u32::from_le_bytes(buf[24..28].try_into().ok()?),
        })
    }

    pub fn encode(&self) -> [u8; SPARSE_HEADER_SIZE] {
        let mut out = [0u8; SPARSE_HEADER_SIZE];
        out[0..4].copy_from_slice(&self.magic.to_le_bytes());
        out[4..6].copy_from_slice(&self.major_version.to_le_bytes());
        out[6..8].copy_from_slice(&self.minor_version.to_le_bytes());
        out[8..10].copy_from_slice(&self.file_hdr_sz.to_le_bytes());
        out[10..12].copy_from_slice(&self.chunk_hdr_sz.to_le_bytes());
        out[12..16].copy_from_slice(&self.blk_sz.to_le_bytes());
        out[16..20].copy_from_slice(&self.total_blks.to_le_bytes());
        out[20..24].copy_from_slice(&self.total_chunks.to_le_bytes());
        out[24..28].copy_from_slice(&self.image_checksum.to_le_bytes());
        out
    }
}

fn encode_chunk_header(chunk_type: u16, chunk_sz: u32, total_sz: u32) -> [u8; CHUNK_HEADER_SIZE] {
    let mut out = [0u8; CHUNK_HEADER_SIZE];
    out[0..2].copy_from_slice(&chunk_type.to_le_bytes());
    out[2..4].copy_from_slice(&0u16.to_le_bytes()); // reserved
    out[4..8].copy_from_slice(&chunk_sz.to_le_bytes());
    out[8..12].copy_from_slice(&total_sz.to_le_bytes());
    out
}

/// Check if a file starts with the Android sparse image magic.
pub fn is_sparse_image(path: &Path) -> bool {
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let mut hdr = [0u8; 4];
    if f.read_exact(&mut hdr).is_err() {
        return false;
    }
    u32::from_le_bytes(hdr) == SPARSE_HEADER_MAGIC
}

/// Stream a raw or sparse image as one or more valid Fastboot download payloads,
/// each strictly `<= max_download_size`, holding only one chunk in RAM at a time.
///
/// The callback receives `(chunk_bytes, chunk_index, total_chunks_estimate)`.
pub fn for_each_sparse_chunk<F>(
    path: &Path,
    max_download_size: usize,
    mut on_chunk: F,
) -> Result<()>
where
    F: FnMut(Vec<u8>, usize, usize) -> Result<()>,
{
    let file_len = std::fs::metadata(path)?.len() as usize;
    if file_len <= max_download_size {
        let data = std::fs::read(path)?;
        return on_chunk(data, 0, 1);
    }

    if is_sparse_image(path) {
        stream_sparse_file(path, max_download_size, on_chunk)
    } else {
        stream_raw_as_sparse(path, max_download_size, on_chunk)
    }
}

/// Split a raw or sparse image into one or more valid Fastboot download payloads,
/// each strictly `<= max_download_size`.
pub fn split_sparse_or_raw(path: &Path, max_download_size: usize) -> Result<Vec<Vec<u8>>> {
    let mut parts = Vec::new();
    for_each_sparse_chunk(path, max_download_size, |chunk, _, _| {
        parts.push(chunk);
        Ok(())
    })?;
    Ok(parts)
}

fn stream_raw_as_sparse<F>(path: &Path, max_download_size: usize, mut on_chunk: F) -> Result<()>
where
    F: FnMut(Vec<u8>, usize, usize) -> Result<()>,
{
    const BLK_SZ: usize = 4096;
    let file_len = std::fs::metadata(path)?.len() as usize;
    let total_blks = file_len.div_ceil(BLK_SZ) as u32;
    let max_payload = max_download_size
        .saturating_sub(SPARSE_HEADER_SIZE + CHUNK_HEADER_SIZE * 2)
        & !(BLK_SZ - 1);
    if max_payload == 0 {
        return Err(MiError::Fastboot(
            "Device max-download-size too small to split image".into(),
        ));
    }

    let total_parts = file_len.div_ceil(max_payload).max(1);
    let mut f = BufReader::with_capacity(256 * 1024, File::open(path)?);
    let mut offset_blks: u32 = 0;
    let mut idx = 0usize;

    while (offset_blks as usize) * BLK_SZ < file_len {
        let rem_bytes = file_len - (offset_blks as usize) * BLK_SZ;
        let take_bytes = rem_bytes.min(max_payload);
        let chunk_blks = take_bytes.div_ceil(BLK_SZ) as u32;
        let padded_len = (chunk_blks as usize) * BLK_SZ;

        let mut data = vec![0u8; padded_len];
        let mut read = 0;
        while read < take_bytes {
            let n = f.read(&mut data[read..take_bytes])?;
            if n == 0 {
                break;
            }
            read += n;
        }

        let num_chunks = if offset_blks > 0 { 2 } else { 1 };
        let hdr = SparseHeader {
            magic: SPARSE_HEADER_MAGIC,
            major_version: 1,
            minor_version: 0,
            file_hdr_sz: SPARSE_HEADER_SIZE as u16,
            chunk_hdr_sz: CHUNK_HEADER_SIZE as u16,
            blk_sz: BLK_SZ as u32,
            total_blks,
            total_chunks: num_chunks,
            image_checksum: 0,
        };

        let mut buf = Vec::with_capacity(
            SPARSE_HEADER_SIZE + (num_chunks as usize) * CHUNK_HEADER_SIZE + padded_len,
        );
        buf.extend_from_slice(&hdr.encode());
        if offset_blks > 0 {
            buf.extend_from_slice(&encode_chunk_header(
                CHUNK_TYPE_DONT_CARE,
                offset_blks,
                CHUNK_HEADER_SIZE as u32,
            ));
        }
        buf.extend_from_slice(&encode_chunk_header(
            CHUNK_TYPE_RAW,
            chunk_blks,
            (CHUNK_HEADER_SIZE + padded_len) as u32,
        ));
        buf.extend_from_slice(&data);

        on_chunk(buf, idx, total_parts)?;
        idx += 1;
        offset_blks += chunk_blks;
    }

    Ok(())
}

fn stream_sparse_file<F>(path: &Path, max_download_size: usize, mut on_chunk: F) -> Result<()>
where
    F: FnMut(Vec<u8>, usize, usize) -> Result<()>,
{
    let file_len = std::fs::metadata(path)?.len() as usize;
    let total_est = file_len
        .div_ceil(max_download_size.saturating_sub(SPARSE_HEADER_SIZE + CHUNK_HEADER_SIZE).max(1))
        .max(1);
    let mut f = BufReader::with_capacity(256 * 1024, File::open(path)?);
    let mut hdr_buf = [0u8; SPARSE_HEADER_SIZE];
    f.read_exact(&mut hdr_buf)?;
    let src_hdr = SparseHeader::parse(&hdr_buf)
        .ok_or_else(|| MiError::Archive("Invalid Android sparse image header".into()))?;

    if src_hdr.file_hdr_sz as usize > SPARSE_HEADER_SIZE {
        let extra = src_hdr.file_hdr_sz as i64 - SPARSE_HEADER_SIZE as i64;
        f.seek(SeekFrom::Current(extra))?;
    }

    let mut cur_chunks: Vec<(u16, u32, Vec<u8>)> = Vec::new();
    let mut cur_size = SPARSE_HEADER_SIZE + CHUNK_HEADER_SIZE; // reserve for leading DONT_CARE
    let mut cur_start_blk: u32 = 0;
    let mut next_blk: u32 = 0;
    let mut part_idx = 0usize;

    let build_part = |chunks: &mut Vec<(u16, u32, Vec<u8>)>, start_blk: u32| -> Vec<u8> {
        let has_lead = start_blk > 0;
        let total_chunks = chunks.len() as u32 + if has_lead { 1 } else { 0 };
        let hdr = SparseHeader {
            magic: SPARSE_HEADER_MAGIC,
            major_version: src_hdr.major_version,
            minor_version: src_hdr.minor_version,
            file_hdr_sz: SPARSE_HEADER_SIZE as u16,
            chunk_hdr_sz: CHUNK_HEADER_SIZE as u16,
            blk_sz: src_hdr.blk_sz,
            total_blks: src_hdr.total_blks,
            total_chunks,
            image_checksum: 0,
        };
        let mut out = Vec::new();
        out.extend_from_slice(&hdr.encode());
        if has_lead {
            out.extend_from_slice(&encode_chunk_header(
                CHUNK_TYPE_DONT_CARE,
                start_blk,
                CHUNK_HEADER_SIZE as u32,
            ));
        }
        for (ctype, csz, payload) in chunks.drain(..) {
            out.extend_from_slice(&encode_chunk_header(
                ctype,
                csz,
                (CHUNK_HEADER_SIZE + payload.len()) as u32,
            ));
            out.extend_from_slice(&payload);
        }
        out
    };

    for _ in 0..src_hdr.total_chunks {
        let mut ch = [0u8; CHUNK_HEADER_SIZE];
        f.read_exact(&mut ch)?;
        let ctype = u16::from_le_bytes(ch[0..2].try_into().unwrap());
        let chunk_sz = u32::from_le_bytes(ch[4..8].try_into().unwrap());
        let total_sz = u32::from_le_bytes(ch[8..12].try_into().unwrap()) as usize;

        if src_hdr.chunk_hdr_sz as usize > CHUNK_HEADER_SIZE {
            let extra = src_hdr.chunk_hdr_sz as i64 - CHUNK_HEADER_SIZE as i64;
            f.seek(SeekFrom::Current(extra))?;
        }

        let payload_len = total_sz.saturating_sub(src_hdr.chunk_hdr_sz as usize);
        let mut payload = vec![0u8; payload_len];
        if payload_len > 0 {
            f.read_exact(&mut payload)?;
        }

        let chunk_wire_size = CHUNK_HEADER_SIZE + payload_len;
        if !cur_chunks.is_empty() && cur_size + chunk_wire_size > max_download_size {
            let part = build_part(&mut cur_chunks, cur_start_blk);
            on_chunk(part, part_idx, total_est)?;
            part_idx += 1;
            cur_start_blk = next_blk;
            cur_size = SPARSE_HEADER_SIZE + CHUNK_HEADER_SIZE;
        }

        if cur_chunks.is_empty() {
            cur_start_blk = next_blk;
        }
        cur_chunks.push((ctype, chunk_sz, payload));
        cur_size += chunk_wire_size;
        next_blk += chunk_sz;
    }

    if !cur_chunks.is_empty() {
        let part = build_part(&mut cur_chunks, cur_start_blk);
        on_chunk(part, part_idx, part_idx + 1)?;
    }
    Ok(())
}

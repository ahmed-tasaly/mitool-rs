use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use crate::error::{MiError, Result};
use crate::usb::transport::{open_usb_interface, UsbDeviceInfo, UsbInterfaceKind, UsbTransport};

pub const ADB_CNXN: u32 = u32::from_le_bytes(*b"CNXN");
pub const ADB_OPEN: u32 = u32::from_le_bytes(*b"OPEN");
pub const ADB_OKAY: u32 = u32::from_le_bytes(*b"OKAY");
pub const ADB_WRTE: u32 = u32::from_le_bytes(*b"WRTE");
pub const ADB_CLSE: u32 = u32::from_le_bytes(*b"CLSE");

pub const ADB_VERSION: u32 = 0x0100_0001;
pub const ADB_MAX_DATA: u32 = 1024 * 1024;
pub const DEFAULT_SIDELOAD_CHUNK_SIZE: usize = 64 * 1024;
const USB_TIMEOUT: Duration = Duration::from_secs(10);
const SIDELOAD_IDLE_LIMIT: Duration = Duration::from_secs(900);
const SYNC_IDLE_LIMIT: Duration = Duration::from_secs(30);
const SYNC_MAX_PATH: usize = 1024;
const MAX_CONSECUTIVE_IO_ERRORS: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdbPacket {
    pub cmd: u32,
    pub arg0: u32,
    pub arg1: u32,
    pub data: Vec<u8>,
}

/// Encode a 24-byte ADB USB packet header (`<6I`).
pub fn encode_adb_packet(cmd: u32, arg0: u32, arg1: u32, len: u32) -> [u8; 24] {
    let mut hdr = [0u8; 24];
    hdr[0..4].copy_from_slice(&cmd.to_le_bytes());
    hdr[4..8].copy_from_slice(&arg0.to_le_bytes());
    hdr[8..12].copy_from_slice(&arg1.to_le_bytes());
    hdr[12..16].copy_from_slice(&len.to_le_bytes());
    hdr[16..20].copy_from_slice(&0u32.to_le_bytes());
    hdr[20..24].copy_from_slice(&(cmd ^ 0xFFFF_FFFF).to_le_bytes());
    hdr
}

/// Decode a 24-byte ADB USB packet header and verify its magic complement.
pub fn decode_adb_packet(hdr: &[u8]) -> Result<(u32, u32, u32, u32)> {
    if hdr.len() < 24 {
        return Err(MiError::Adb("ADB packet header shorter than 24 bytes".into()));
    }
    let cmd = u32::from_le_bytes(hdr[0..4].try_into().unwrap());
    let arg0 = u32::from_le_bytes(hdr[4..8].try_into().unwrap());
    let arg1 = u32::from_le_bytes(hdr[8..12].try_into().unwrap());
    let length = u32::from_le_bytes(hdr[12..16].try_into().unwrap());
    let magic = u32::from_le_bytes(hdr[20..24].try_into().unwrap());
    if magic != (cmd ^ 0xFFFF_FFFF) {
        return Err(MiError::Adb(format!("Invalid ADB packet magic (cmd={cmd:#x})")));
    }
    Ok((cmd, arg0, arg1, length))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncEntry {
    pub name: String,
    pub mode: u32,
    pub size: u64,
    pub mtime: u64,
}

impl SyncEntry {
    pub fn is_dir(&self) -> bool {
        (self.mode & 0o170000) == 0o040000
    }
}

/// Parse `LIS2`/`DNT2` binary directory stream buffer.
pub fn parse_lis2_entries(mut buf: &[u8]) -> Result<(Vec<SyncEntry>, bool)> {
    let mut entries = Vec::new();
    while !buf.is_empty() {
        if buf.len() < 4 {
            break;
        }
        match &buf[..4] {
            b"DONE" => return Ok((entries, true)),
            b"FAIL" => return Err(MiError::Adb("LIS2 directory listing failed on device".into())),
            b"DNT2" => {
                if buf.len() < 76 {
                    break;
                }
                let mode = u32::from_le_bytes(buf[24..28].try_into().unwrap());
                let size = u64::from_le_bytes(buf[40..48].try_into().unwrap());
                let mtime = u64::from_le_bytes(buf[56..64].try_into().unwrap());
                let name_len = u32::from_le_bytes(buf[72..76].try_into().unwrap()) as usize;
                if name_len > SYNC_MAX_PATH {
                    return Err(MiError::Adb("LIS2 entry name exceeds max length".into()));
                }
                if buf.len() < 76 + name_len {
                    break;
                }
                let name = String::from_utf8_lossy(&buf[76..76 + name_len]).to_string();
                entries.push(SyncEntry {
                    name,
                    mode,
                    size,
                    mtime,
                });
                buf = &buf[76 + name_len..];
            }
            other => {
                return Err(MiError::Adb(format!(
                    "Unrecognized LIS2 tag: {:?}",
                    String::from_utf8_lossy(other)
                )));
            }
        }
    }
    Ok((entries, false))
}

/// Pure-Rust Xiaomi Mi Assistant (recovery sideload mode) USB client.
pub struct MiAssistantClient {
    transport: UsbTransport,
    pub banner: HashMap<String, String>,
    pub sideload_chunk_size: usize,
    next_local_id: u32,
}

impl MiAssistantClient {
    pub async fn connect(serial_filter: Option<&str>) -> Result<Self> {
        let transport = open_usb_interface(UsbInterfaceKind::AdbOrAssistant, serial_filter)?;
        Self::from_transport(transport).await
    }

    pub async fn from_transport(transport: UsbTransport) -> Result<Self> {
        let mut client = Self {
            transport,
            banner: HashMap::new(),
            sideload_chunk_size: DEFAULT_SIDELOAD_CHUNK_SIZE,
            next_local_id: 1,
        };
        client.handshake().await?;
        Ok(client)
    }

    pub fn device_info(&self) -> &UsbDeviceInfo {
        &self.transport.info
    }

    async fn send_packet(&self, cmd: u32, arg0: u32, arg1: u32, data: &[u8]) -> Result<()> {
        let hdr = encode_adb_packet(cmd, arg0, arg1, data.len() as u32);
        self.transport.bulk_write(&hdr, USB_TIMEOUT).await?;
        if !data.is_empty() {
            self.transport.bulk_write(data, USB_TIMEOUT).await?;
        }
        Ok(())
    }

    async fn read_packet(&self) -> Result<AdbPacket> {
        let hdr = self.transport.bulk_read(24, USB_TIMEOUT).await?;
        let (cmd, arg0, arg1, length) = decode_adb_packet(&hdr)?;
        let data = if length > 0 {
            self.transport
                .bulk_read_exact(length as usize, USB_TIMEOUT)
                .await?
        } else {
            Vec::new()
        };
        Ok(AdbPacket {
            cmd,
            arg0,
            arg1,
            data,
        })
    }

    async fn handshake(&mut self) -> Result<()> {
        self.send_packet(ADB_CNXN, ADB_VERSION, ADB_MAX_DATA, b"host::\0")
            .await?;

        for _ in 0..10 {
            let pkt = match self.read_packet().await {
                Ok(p) => p,
                Err(MiError::DeviceDisconnected) => return Err(MiError::DeviceDisconnected),
                Err(MiError::Timeout(_)) => continue,
                Err(e) => return Err(e),
            };
            if pkt.data.starts_with(b"sideload::") {
                if pkt.arg1 > 0 {
                    self.sideload_chunk_size = pkt.arg1 as usize;
                }
                let text = String::from_utf8_lossy(&pkt.data);
                let trimmed = text.trim_end_matches('\0');
                if let Some((_, props)) = trimmed.split_once("::") {
                    for pair in props.split(';') {
                        if let Some((k, v)) = pair.split_once('=') {
                            self.banner.insert(k.to_string(), v.to_string());
                        }
                    }
                }
                return Ok(());
            }
        }

        Err(MiError::Adb(
            "Device did not send a valid Mi Assistant sideload:: banner".into(),
        ))
    }

    fn alloc_local_id(&mut self) -> u32 {
        let id = self.next_local_id;
        self.next_local_id += 1;
        id
    }

    /// Execute a single Mi Assistant ADB service command (e.g. `getdevice:`, `reboot:`).
    pub async fn adb_cmd(&mut self, command: &str) -> Result<String> {
        let local_id = self.alloc_local_id();
        let mut payload = command.as_bytes().to_vec();
        payload.push(0);
        self.send_packet(ADB_OPEN, local_id, 0, &payload).await?;

        let mut response: Option<Vec<u8>> = None;
        let mut closed = false;

        for _ in 0..12 {
            let pkt = match self.read_packet().await {
                Ok(p) => p,
                Err(MiError::Timeout(_)) => continue,
                Err(e) => return Err(e),
            };
            if pkt.arg1 != local_id {
                continue;
            }
            if pkt.cmd == ADB_CLSE {
                closed = true;
                let _ = self.send_packet(ADB_CLSE, local_id, pkt.arg0, &[]).await;
                break;
            } else if pkt.cmd == ADB_OKAY {
                self.send_packet(ADB_OKAY, pkt.arg1, pkt.arg0, &[]).await?;
            } else if pkt.cmd == ADB_WRTE && !pkt.data.is_empty() {
                response = Some(pkt.data);
                self.send_packet(ADB_OKAY, pkt.arg1, pkt.arg0, &[]).await?;
            } else if !pkt.data.is_empty() && response.is_none() {
                response = Some(pkt.data);
            }
        }

        let Some(bytes) = response else {
            return if closed {
                Err(MiError::Adb(format!(
                    "Channel closed before receiving response for '{command}'"
                )))
            } else {
                Err(MiError::Timeout(format!(
                    "No response received for '{command}'"
                )))
            };
        };

        let text = String::from_utf8_lossy(&bytes);
        let text = text.trim_end_matches('\0');
        Ok(text.strip_suffix('\n').unwrap_or(text).to_string())
    }

    /// Perform a two-pass official Recovery ROM sideload (`sideload-host:{size}:{chunk}:{validate}:0`).
    pub async fn start_sideload<F>(
        &mut self,
        file_path: &Path,
        validate_token: &str,
        mut on_progress: F,
    ) -> Result<String>
    where
        F: FnMut(u8, u8, &str),
    {
        let file_size = std::fs::metadata(file_path)?.len();
        let chunk_size = self.sideload_chunk_size.max(4096) as u64;
        let service = format!("sideload-host:{file_size}:{chunk_size}:{validate_token}:0\0");

        let local_id = self.alloc_local_id();
        self.send_packet(ADB_OPEN, local_id, 0, service.as_bytes())
            .await?;

        let total_blocks = file_size.div_ceil(chunk_size).max(1) as usize;
        let mut pass1 = std::collections::HashSet::new();
        let mut pass2 = std::collections::HashSet::new();
        let mut phase: u8 = 1;
        let mut last_pct: i32 = -1;
        let mut final_message = String::new();
        let mut last_activity = Instant::now();
        let mut io_errors = 0usize;

        let mut f = File::open(file_path)?;
        let mut chunk_buf = vec![0u8; chunk_size as usize];

        loop {
            let pkt = match self.read_packet().await {
                Ok(p) => {
                    io_errors = 0;
                    last_activity = Instant::now();
                    p
                }
                Err(MiError::DeviceDisconnected) => return Err(MiError::DeviceDisconnected),
                Err(MiError::Timeout(_)) => {
                    if last_activity.elapsed() > SIDELOAD_IDLE_LIMIT {
                        return Err(MiError::Timeout(
                            "Device stopped responding during sideload".into(),
                        ));
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
                Err(e) => {
                    io_errors += 1;
                    if io_errors >= MAX_CONSECUTIVE_IO_ERRORS {
                        return Err(MiError::Adb(format!("Repeated USB errors: {e}")));
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            };

            if pkt.arg1 != local_id {
                continue;
            }
            if pkt.cmd == ADB_CLSE {
                if final_message.is_empty() && !pkt.data.is_empty() {
                    final_message = String::from_utf8_lossy(&pkt.data).to_string();
                }
                break;
            }
            if pkt.data.len() > 8 {
                final_message = String::from_utf8_lossy(&pkt.data).to_string();
                break;
            }
            if pkt.cmd == ADB_OKAY {
                self.send_packet(ADB_OKAY, pkt.arg1, pkt.arg0, &[]).await?;
                continue;
            }
            if pkt.cmd != ADB_WRTE {
                continue;
            }

            let req_text = String::from_utf8_lossy(&pkt.data);
            let digits: String = req_text
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            let block: u64 = digits.parse().unwrap_or(0);
            let offset = block * chunk_size;
            if offset > file_size {
                break;
            }
            let to_write = chunk_size.min(file_size - offset) as usize;
            f.seek(SeekFrom::Start(offset))?;
            f.read_exact(&mut chunk_buf[..to_write])?;

            let mut attempt = 0;
            loop {
                match self
                    .send_packet(ADB_WRTE, pkt.arg1, pkt.arg0, &chunk_buf[..to_write])
                    .await
                {
                    Ok(()) => {
                        self.send_packet(ADB_OKAY, pkt.arg1, pkt.arg0, &[]).await?;
                        break;
                    }
                    Err(MiError::DeviceDisconnected) => return Err(MiError::DeviceDisconnected),
                    Err(e) => {
                        attempt += 1;
                        if attempt >= 3 {
                            return Err(MiError::Adb(format!(
                                "Failed sending block {block}: {e}"
                            )));
                        }
                        tokio::time::sleep(Duration::from_millis(300)).await;
                    }
                }
            }

            if !pass1.contains(&block) {
                pass1.insert(block);
            } else {
                pass2.insert(block);
            }

            if phase == 1 {
                let pct = ((pass1.len() * 100) / total_blocks).min(100) as i32;
                if pct != last_pct {
                    last_pct = pct;
                    on_progress(1, pct as u8, "Transferring ROM...");
                }
                if pass1.len() >= total_blocks {
                    phase = 2;
                    last_pct = 0;
                    on_progress(2, 0, "Installing ROM...");
                }
            } else {
                let pct = ((pass2.len() * 100) / total_blocks).min(99) as i32;
                if pct != last_pct {
                    last_pct = pct;
                    on_progress(2, pct as u8, "Installing ROM...");
                }
            }
        }

        if final_message.to_lowercase().contains("complete") {
            on_progress(phase, 100, "Complete");
        }
        Ok(final_message)
    }

    /// Open a Sync v2 stream (`sync:\0`) for `LIS2` and `RCV2`.
    async fn open_sync_stream(&mut self) -> Result<(u32, u32)> {
        let local_id = self.alloc_local_id();
        self.send_packet(ADB_OPEN, local_id, 0, b"sync:\0").await?;
        let start = Instant::now();
        loop {
            if start.elapsed() > SYNC_IDLE_LIMIT {
                return Err(MiError::Timeout("Timed out opening sync: service".into()));
            }
            let pkt = match self.read_packet().await {
                Ok(p) => p,
                Err(MiError::Timeout(_)) => continue,
                Err(e) => return Err(e),
            };
            if pkt.arg1 != local_id {
                continue;
            }
            match pkt.cmd {
                ADB_OKAY => {
                    let remote_id = pkt.arg0;
                    self.send_packet(ADB_OKAY, local_id, remote_id, &[]).await?;
                    return Ok((local_id, remote_id));
                }
                ADB_CLSE => {
                    return Err(MiError::Adb("Device refused sync: service".into()));
                }
                _ => {}
            }
        }
    }

    /// List a remote directory using Sync v2 `LIS2`.
    pub async fn sync_list_v2(&mut self, remote_dir: &str) -> Result<Vec<SyncEntry>> {
        let mut path = remote_dir.trim().to_string();
        if !path.starts_with('/') {
            path.insert(0, '/');
        }
        if !path.ends_with('/') {
            path.push('/');
        }
        if path.len() > SYNC_MAX_PATH {
            return Err(MiError::Validation("Remote path is too long".into()));
        }

        let (local_id, remote_id) = self.open_sync_stream().await?;
        let mut req = Vec::with_capacity(8 + path.len());
        req.extend_from_slice(b"LIS2");
        req.extend_from_slice(&(path.len() as u32).to_le_bytes());
        req.extend_from_slice(path.as_bytes());
        self.send_packet(ADB_WRTE, local_id, remote_id, &req)
            .await?;

        let mut buf = Vec::new();
        let deadline = Instant::now() + SYNC_IDLE_LIMIT;

        while Instant::now() < deadline {
            let pkt = match self.read_packet().await {
                Ok(p) => p,
                Err(MiError::Timeout(_)) => continue,
                Err(e) => return Err(e),
            };
            if pkt.arg1 != local_id {
                continue;
            }
            match pkt.cmd {
                ADB_WRTE => {
                    buf.extend_from_slice(&pkt.data);
                    self.send_packet(ADB_OKAY, local_id, pkt.arg0, &[]).await?;
                    let (entries, done) = parse_lis2_entries(&buf)?;
                    if done {
                        let filtered = entries
                            .into_iter()
                            .filter(|e| e.name != "." && e.name != "..")
                            .collect();
                        return Ok(filtered);
                    }
                }
                ADB_OKAY => {
                    self.send_packet(ADB_OKAY, local_id, remote_id, &[]).await?;
                }
                ADB_CLSE => break,
                _ => {}
            }
        }

        let (entries, done) = parse_lis2_entries(&buf)?;
        if done {
            Ok(entries
                .into_iter()
                .filter(|e| e.name != "." && e.name != "..")
                .collect())
        } else {
            Err(MiError::Adb("LIS2 stream ended without DONE".into()))
        }
    }

    /// Pull a remote file using Sync v2 `RCV2` into `local_path`.
    pub async fn sync_pull_v2<F>(
        &mut self,
        remote_path: &str,
        local_path: &Path,
        mut on_progress: F,
    ) -> Result<u64>
    where
        F: FnMut(u64),
    {
        if remote_path.len() > SYNC_MAX_PATH {
            return Err(MiError::Validation("Remote path is too long".into()));
        }
        let (local_id, remote_id) = self.open_sync_stream().await?;

        let mut req = Vec::with_capacity(8 + remote_path.len());
        req.extend_from_slice(b"RCV2");
        req.extend_from_slice(&(remote_path.len() as u32).to_le_bytes());
        req.extend_from_slice(remote_path.as_bytes());
        self.send_packet(ADB_WRTE, local_id, remote_id, &req)
            .await?;
        self.send_packet(ADB_WRTE, local_id, remote_id, &[0u8; 8])
            .await?;

        let tmp_path = local_path.with_extension("part");
        let mut out_file = BufWriter::with_capacity(256 * 1024, File::create(&tmp_path)?);
        let mut buf: Vec<u8> = Vec::new();
        let mut cursor: usize = 0;
        let mut total_written: u64 = 0;
        let mut last_activity = Instant::now();
        let mut closed = false;

        let res: Result<u64> = async {
            loop {
                while buf.len() - cursor >= 4 {
                    let rem = &buf[cursor..];
                    let tag = &rem[..4];
                    match tag {
                        b"DONE" => return Ok(total_written),
                        b"FAIL" => {
                            if rem.len() < 8 {
                                break;
                            }
                            let n = u32::from_le_bytes(rem[4..8].try_into().unwrap()) as usize;
                            if rem.len() < 8 + n {
                                break;
                            }
                            let msg = String::from_utf8_lossy(&rem[8..8 + n]).to_string();
                            return Err(MiError::Adb(format!("RCV2 failed: {msg}")));
                        }
                        b"DATA" => {
                            if rem.len() < 8 {
                                break;
                            }
                            let n = u32::from_le_bytes(rem[4..8].try_into().unwrap()) as usize;
                            if n > ADB_MAX_DATA as usize {
                                return Err(MiError::Adb(format!(
                                    "Invalid RCV2 block size: {n}"
                                )));
                            }
                            if rem.len() < 8 + n {
                                break;
                            }
                            out_file.write_all(&rem[8..8 + n])?;
                            total_written += n as u64;
                            cursor += 8 + n;
                            if cursor >= 65_536 {
                                buf.drain(..cursor);
                                cursor = 0;
                            }
                            on_progress(total_written);
                        }
                        other => {
                            return Err(MiError::Adb(format!(
                                "Unexpected RCV2 reply tag: {:?}",
                                String::from_utf8_lossy(other)
                            )));
                        }
                    }
                }

                if closed {
                    return Ok(total_written);
                }

                match self.read_packet().await {
                    Ok(pkt) => {
                        if pkt.arg1 != local_id {
                            continue;
                        }
                        last_activity = Instant::now();
                        match pkt.cmd {
                            ADB_WRTE => {
                                buf.extend_from_slice(&pkt.data);
                                self.send_packet(ADB_OKAY, local_id, pkt.arg0, &[]).await?;
                            }
                            ADB_OKAY => {
                                self.send_packet(ADB_OKAY, local_id, remote_id, &[]).await?;
                            }
                            ADB_CLSE => closed = true,
                            _ => {}
                        }
                    }
                    Err(MiError::Timeout(_)) => {
                        if last_activity.elapsed() > SYNC_IDLE_LIMIT {
                            return Err(MiError::Timeout(
                                "Timed out waiting for RCV2 data".into(),
                            ));
                        }
                    }
                    Err(e) => return Err(e),
                }
            }
        }
        .await;

        let flush_res = out_file.flush();
        drop(out_file);
        match res.and_then(|bytes| flush_res.map(|_| bytes).map_err(MiError::Io)) {
            Ok(bytes) => {
                std::fs::rename(&tmp_path, local_path)?;
                Ok(bytes)
            }
            Err(e) => {
                let _ = std::fs::remove_file(&tmp_path);
                Err(e)
            }
        }
    }
}

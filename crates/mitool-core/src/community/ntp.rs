use chrono::{DateTime, FixedOffset, TimeZone, Utc};
use std::time::{Duration, Instant};
use tokio::net::UdpSocket;

use crate::error::{MiError, Result};

/// Seconds between NTP epoch (1900-01-01) and Unix epoch (1970-01-01).
const NTP_UNIX_OFFSET_SECS: u64 = 2_208_988_800;

pub const DEFAULT_NTP_SERVERS: &[&str] = &[
    "ntp1.aliyun.com:123",
    "ntp.aliyun.com:123",
    "pool.ntp.org:123",
];

#[derive(Debug, Clone)]
pub struct NtpSample {
    pub utc: DateTime<Utc>,
    pub beijing: DateTime<FixedOffset>,
    pub mono_ref: Instant,
    pub rtt: Duration,
    pub server: String,
}

impl NtpSample {
    /// Current Beijing time extrapolated monotonically from the NTP reference sample.
    pub fn now_beijing(&self) -> DateTime<FixedOffset> {
        let elapsed = chrono::Duration::from_std(self.mono_ref.elapsed()).unwrap_or_default();
        self.beijing + elapsed
    }
}

/// Build a minimal 48-byte SNTP v3 client request packet.
pub fn encode_sntp_request() -> [u8; 48] {
    let mut pkt = [0u8; 48];
    // LI = 0, VN = 3 (NTPv3), Mode = 3 (client) -> 0b00_011_011 = 0x1B
    pkt[0] = 0x1B;
    pkt
}

/// Parse the transmit timestamp (bytes 40..48) from a 48-byte SNTP response packet.
pub fn decode_sntp_response(pkt: &[u8]) -> Result<DateTime<Utc>> {
    if pkt.len() < 48 {
        return Err(MiError::Ntp(format!(
            "SNTP response too short ({} bytes)",
            pkt.len()
        )));
    }
    let tx_secs = u32::from_be_bytes(pkt[40..44].try_into().unwrap()) as u64;
    let tx_frac = u32::from_be_bytes(pkt[44..48].try_into().unwrap()) as u64;

    if tx_secs < NTP_UNIX_OFFSET_SECS {
        return Err(MiError::Ntp("Invalid NTP transmit timestamp".into()));
    }
    let unix_secs = (tx_secs - NTP_UNIX_OFFSET_SECS) as i64;
    let nanos = ((tx_frac * 1_000_000_000) >> 32) as u32;

    Utc.timestamp_opt(unix_secs, nanos)
        .single()
        .ok_or_else(|| MiError::Ntp("Timestamp out of range".into()))
}

/// Query an NTP server over UDP and return the UTC time sample.
pub async fn query_ntp_utc(server: &str, timeout: Duration) -> Result<NtpSample> {
    let socket = UdpSocket::bind("0.0.0.0:0")
        .await
        .map_err(|e| MiError::Ntp(format!("UDP bind failed: {e}")))?;

    let req = encode_sntp_request();
    let start = Instant::now();
    tokio::time::timeout(timeout, socket.send_to(&req, server))
        .await
        .map_err(|_| MiError::Ntp(format!("SNTP send timed out to {server}")))?
        .map_err(|e| MiError::Ntp(format!("SNTP send failed to {server}: {e}")))?;

    let mut buf = [0u8; 48];
    let (n, _) = tokio::time::timeout(timeout, socket.recv_from(&mut buf))
        .await
        .map_err(|_| MiError::Ntp(format!("SNTP receive timed out from {server}")))?
        .map_err(|e| MiError::Ntp(format!("SNTP receive failed from {server}: {e}")))?;

    let rtt = start.elapsed();
    let utc = decode_sntp_response(&buf[..n])?;
    let mono_ref = Instant::now();
    let beijing_offset = FixedOffset::east_opt(8 * 3600).unwrap();
    let beijing = utc.with_timezone(&beijing_offset);

    Ok(NtpSample {
        utc,
        beijing,
        mono_ref,
        rtt,
        server: server.to_string(),
    })
}

/// Query Beijing time trying each default NTP server in order.
pub async fn query_beijing_time() -> Result<NtpSample> {
    let mut last_err = MiError::Ntp("No NTP servers configured".into());
    for server in DEFAULT_NTP_SERVERS {
        match query_ntp_utc(server, Duration::from_secs(5)).await {
            Ok(sample) => return Ok(sample),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use flate2::write::GzEncoder;
use flate2::Compression;
use mitool_core::assistant::adb_usb::{
    decode_adb_packet, encode_adb_packet, parse_lis2_entries, ADB_CNXN,
};
use mitool_core::assistant::ota::{extract_validate, ota_decrypt, ota_encrypt};
use mitool_core::auth::config::{extract_cookies_from_headers, parse_xiaomi_json};
use mitool_core::auth::region::{
    match_zone_in_idc_json, region_to_zone, zone_to_unlock_domain,
};
use mitool_core::auth::service::compute_client_sign;
use mitool_core::auth::session::{validate_sid, PassToken, SessionStore};
use mitool_core::community::api::{check_code_response, parse_apply, parse_info, parse_state};
use mitool_core::community::ntp::{decode_sntp_response, encode_sntp_request};
use mitool_core::community::scheduler::next_midnight_target;
use mitool_core::community::version::parse_version_from_play_html;
use mitool_core::fce::fasturl::fasturl;
use mitool_core::fce::payload::{decompress_payload_op, parse_payload_manifest, OP_REPLACE};
use mitool_core::fce::range_client::MemoryRangeReader;
use mitool_core::fce::safe_output_filename;
use mitool_core::fce::zip_parser::RemoteZipParser;
use mitool_core::flash::rom::{extract_rom_tgz, safe_strip_member_path};
use mitool_core::flash::script::{parse_flash_script_str, FlashStep};
use mitool_core::unlock::codes::lookup_unlock_error;
use mitool_core::unlock::crypto::{aes_cbc_decrypt, aes_cbc_encrypt, decrypt_response, sign_params, UNLOCK_IV};
use mitool_core::usb::fastboot::{extract_token_from_response, FastbootResponse};
use mitool_core::usb::sparse::{
    for_each_sparse_chunk, split_sparse_or_raw, SparseHeader, SPARSE_HEADER_MAGIC,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[test]
fn test_auth_prefix_and_regions() {
    let v = parse_xiaomi_json("&&&START&&&{\"code\":0,\"region\":\"US\"}").unwrap();
    assert_eq!(v["code"], 0);
    assert_eq!(v["region"], "US");

    assert_eq!(region_to_zone("CN"), "China");
    assert_eq!(region_to_zone("IN"), "India");
    assert_eq!(region_to_zone("RU"), "Russia");
    assert_eq!(region_to_zone("DE"), "Europe");
    assert_eq!(region_to_zone("US"), "Singapore");

    assert_eq!(
        zone_to_unlock_domain("Singapore"),
        Some("https://unlock.update.intl.miui.com")
    );
    assert_eq!(
        zone_to_unlock_domain("China"),
        Some("https://unlock.update.miui.com")
    );

    let idc = serde_json::json!({
        "data": {
            "idc": {
                "Europe": {
                    "userId.min": 1000,
                    "userId.max": 2000,
                    "extend.idRange": [{"userId.min": 5000, "userId.max": 6000}]
                }
            }
        }
    });
    assert_eq!(match_zone_in_idc_json(&idc, 1500), Some("Europe".into()));
    assert_eq!(match_zone_in_idc_json(&idc, 5500), Some("Europe".into()));
    assert_eq!(match_zone_in_idc_json(&idc, 9999), None);

    let sign = compute_client_sign(123456, "c2VjcmV0");
    assert!(!sign.is_empty());
}

#[test]
fn test_unlock_crypto_roundtrip_and_sign() {
    let key = b"0123456789abcdef";
    let ssecurity = B64.encode(key);
    let mut params = BTreeMap::new();
    params.insert("r".into(), "abcdefghijklmnop".into());

    let signed = sign_params("/api/v2/nonce", params, &ssecurity).unwrap();
    let keys: Vec<&str> = signed.iter().map(|(k, _)| k.as_str()).collect();
    assert!(keys.contains(&"r"));
    assert!(keys.contains(&"sid"));
    assert!(keys.contains(&"sign"));
    assert!(keys.contains(&"signature"));

    let payload = serde_json::json!({"code": 0, "nonce": "test_nonce_123"});
    let inner_b64 = B64.encode(serde_json::to_vec(&payload).unwrap());
    let encrypted = aes_cbc_encrypt(inner_b64.as_bytes(), key, UNLOCK_IV).unwrap();
    let body_b64 = B64.encode(&encrypted);

    let dec = decrypt_response(&body_b64, &ssecurity).unwrap();
    assert_eq!(dec["code"], 0);
    assert_eq!(dec["nonce"], "test_nonce_123");

    // Verify padding error rejected
    assert!(aes_cbc_decrypt(&[0u8; 16], key, UNLOCK_IV).is_err());
}

#[test]
fn test_unlock_error_codes_lookup() {
    let e1 = lookup_unlock_error(20036, "Please unlock 168 hours later").unwrap();
    assert_eq!(e1.code, 20036);
    assert!(e1.title.to_lowercase().contains("waiting"));

    let e2 = lookup_unlock_error(20045, "The place where the account is registered does not match").unwrap();
    assert!(e2.title.to_lowercase().contains("region"));

    let e3 = lookup_unlock_error(10013, "less than 7 days").unwrap();
    assert!(e3.title.contains("7 days"));

    assert!(lookup_unlock_error(99999, "unknown").is_none());
}

#[test]
fn test_community_parsers_and_version() {
    assert!(check_code_response(100009, "x").contains("banned"));
    assert_eq!(parse_info(&serde_json::json!({"code":0,"data":{"uid":1}})).unwrap()["uid"], 1);
    assert!(parse_info(&serde_json::json!({"code":100004,"msg":"login"})).is_err());

    let s1 = parse_state(&serde_json::json!({"code":0,"data":{"is_pass":1,"deadline_format":"01/01/2027"}}));
    assert_eq!(s1.code, 1);
    let s2 = parse_state(&serde_json::json!({"code":0,"data":{"is_pass":0,"button_state":1}}));
    assert_eq!(s2.code, 2);
    let s3 = parse_state(&serde_json::json!({"code":0,"data":{"is_pass":0,"button_state":2,"deadline_format":"12/31"}}));
    assert_eq!(s3.code, 3);
    let s4 = parse_state(&serde_json::json!({"code":0,"data":{"is_pass":0,"button_state":3}}));
    assert_eq!(s4.code, 4);

    let a1 = parse_apply(&serde_json::json!({"code":0,"data":{"apply_result":1},"ts":1700000000}));
    assert_eq!(a1.code, 1);
    assert_eq!(a1.server_ts, Some(1700000000));
    let a3 = parse_apply(&serde_json::json!({"code":0,"data":{"apply_result":3,"deadline_format":"12/21 00:00"}}));
    assert_eq!(a3.code, 3);
    assert!(a3.message.contains("12/21"));

    let fake_html = r#"<script>AF_initDataCallback({key: 'ds:5', hash: '1', data:[0,[0,0,[null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,null,[[["5.5.2"]]]]]], sideChannel: {}});</script>"#;
    let ver = parse_version_from_play_html(fake_html).unwrap();
    assert_eq!(ver.name(), "5.5.2");
    assert_eq!(ver.code(), 500502);
}

#[test]
fn test_ntp_codec_and_midnight_target() {
    let req = encode_sntp_request();
    assert_eq!(req[0], 0x1B);

    let mut resp = [0u8; 48];
    // Unix time 1_700_000_000 => NTP time 1_700_000_000 + 2_208_988_800 = 3_908_988_800
    resp[40..44].copy_from_slice(&3_908_988_800u32.to_be_bytes());
    let dt = decode_sntp_response(&resp).unwrap();
    assert_eq!(dt.timestamp(), 1_700_000_000);

    let bj = dt.with_timezone(&chrono::FixedOffset::east_opt(8 * 3600).unwrap());
    let target = next_midnight_target(bj, 500);
    assert!(target > bj);
    assert_eq!(target.format("%H:%M:%S").to_string(), "23:59:59");
}

#[test]
fn test_flash_script_parser_and_safe_tgz() {
    let sh = r#"
fastboot $* getvar product 2>&1 | grep "^product: *aurora"
CURRENT_ANTI_VER=1
fastboot $* flash boot `dirname $0`/images/boot.img || @echo "Flash boot error" && exit 1
fastboot $* erase metadata
fastboot $* set_active a
fastboot $* oem lock
fastboot $* reboot
"#;
    let steps = parse_flash_script_str(sh, Path::new("/rom")).unwrap();
    assert!(matches!(steps[0], FlashStep::CheckProduct { ref expected } if expected == "aurora"));
    assert!(matches!(steps[1], FlashStep::CheckAntiRollback { ref expected } if expected == "1"));
    assert!(matches!(steps[2], FlashStep::Flash { ref partition, .. } if partition == "boot"));
    assert!(matches!(steps[3], FlashStep::Erase { ref partition } if partition == "metadata"));
    assert!(matches!(steps[4], FlashStep::SetActive { ref slot } if slot == "a"));
    assert!(steps[5].is_destructive_lock());
    assert!(matches!(steps[6], FlashStep::Reboot));

    // Path traversal rejection
    let dest = PathBuf::from("/tmp/dest");
    assert!(safe_strip_member_path(&dest, Path::new("top/../../evil")).is_none());
    assert!(safe_strip_member_path(&dest, Path::new("top/images/boot.img")).is_some());

    // Round-trip valid .tgz extraction
    let tmp = std::env::temp_dir().join(format!("mitool_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let tgz_path = tmp.join("test_rom.tgz");
    {
        let file = std::fs::File::create(&tgz_path).unwrap();
        let gz = GzEncoder::new(file, Compression::fast());
        let mut tar = tar::Builder::new(gz);
        let data = b"fastboot $* reboot\n";
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        tar.append_data(&mut header, "rom_root/flash_all.sh", &data[..]).unwrap();

        let img = b"dummyboot";
        let mut h2 = tar::Header::new_gnu();
        h2.set_size(img.len() as u64);
        h2.set_mode(0o644);
        h2.set_cksum();
        tar.append_data(&mut h2, "rom_root/images/boot.img", &img[..]).unwrap();
        tar.finish().unwrap();
    }

    let extracted = extract_rom_tgz(&tgz_path, |_, _, _| {}).unwrap();
    assert!(extracted.join("images/boot.img").exists());
    assert!(extracted.join("flash_all.sh").exists());
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn test_assistant_adb_and_ota_crypto() {
    let hdr = encode_adb_packet(ADB_CNXN, 1, 1024, 7);
    let (cmd, arg0, arg1, len) = decode_adb_packet(&hdr).unwrap();
    assert_eq!((cmd, arg0, arg1, len), (ADB_CNXN, 1, 1024, 7));

    let payload = serde_json::json!({"d": "aurora", "v": "OS2.0"});
    let enc = ota_encrypt(&payload).unwrap();
    let dec = ota_decrypt(&enc).unwrap();
    assert_eq!(dec["d"], "aurora");

    let tree = serde_json::json!({
        "LatestRom": {"md5": "abc", "Validate": "tok1", "Erase": "0"},
        "Other": {"nested": {"md5": "def", "Validate": "tok2", "Erase": "1"}}
    });
    let found = extract_validate(&tree);
    assert_eq!(found.len(), 2);

    // Build a LIS2 DNT2 buffer + DONE
    let mut lis2 = Vec::new();
    lis2.extend_from_slice(b"DNT2");
    lis2.extend_from_slice(&[0u8; 20]); // bytes 4..24
    lis2.extend_from_slice(&0o100644u32.to_le_bytes()); // mode at 24..28
    lis2.extend_from_slice(&[0u8; 12]); // bytes 28..40
    lis2.extend_from_slice(&4096u64.to_le_bytes()); // size at 40..48
    lis2.extend_from_slice(&[0u8; 8]); // bytes 48..56
    lis2.extend_from_slice(&1700000000u64.to_le_bytes()); // mtime at 56..64
    lis2.extend_from_slice(&[0u8; 8]); // bytes 64..72
    let name = b"last_log";
    lis2.extend_from_slice(&(name.len() as u32).to_le_bytes()); // name_len at 72..76
    lis2.extend_from_slice(name);
    lis2.extend_from_slice(b"DONE");

    let (entries, done) = parse_lis2_entries(&lis2).unwrap();
    assert!(done);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "last_log");
    assert_eq!(entries[0].size, 4096);
}

#[tokio::test]
async fn test_fce_fasturl_zip_and_payload_manifest() {
    let orig = "https://bigota.d.miui.com/OS1.0/rom.zip";
    let fast = fasturl(orig);
    assert!(fast.contains("bkt-sgp-miui-ota-update-alisgp.oss-ap-southeast-1.aliyuncs.com"));

    // Build a minimal stored ZIP in memory
    let mut zip = Vec::new();
    let fname = b"boot.img";
    let fdata = b"BOOTDATA";
    // Local file header
    zip.extend_from_slice(b"PK\x03\x04");
    zip.extend_from_slice(&20u16.to_le_bytes()); // version
    zip.extend_from_slice(&0u16.to_le_bytes()); // flags
    zip.extend_from_slice(&0u16.to_le_bytes()); // method = store
    zip.extend_from_slice(&0u32.to_le_bytes()); // mod time/date
    zip.extend_from_slice(&0u32.to_le_bytes()); // crc
    zip.extend_from_slice(&(fdata.len() as u32).to_le_bytes()); // comp
    zip.extend_from_slice(&(fdata.len() as u32).to_le_bytes()); // uncomp
    zip.extend_from_slice(&(fname.len() as u16).to_le_bytes()); // name len
    zip.extend_from_slice(&0u16.to_le_bytes()); // extra len
    zip.extend_from_slice(fname);
    zip.extend_from_slice(fdata);

    let cd_offset = zip.len() as u32;
    // Central directory header
    zip.extend_from_slice(b"PK\x01\x02");
    zip.extend_from_slice(&20u16.to_le_bytes());
    zip.extend_from_slice(&20u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes()); // store
    zip.extend_from_slice(&0u32.to_le_bytes());
    zip.extend_from_slice(&0u32.to_le_bytes());
    zip.extend_from_slice(&(fdata.len() as u32).to_le_bytes());
    zip.extend_from_slice(&(fdata.len() as u32).to_le_bytes());
    zip.extend_from_slice(&(fname.len() as u16).to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes()); // extra
    zip.extend_from_slice(&0u16.to_le_bytes()); // comment
    zip.extend_from_slice(&0u16.to_le_bytes()); // disk
    zip.extend_from_slice(&0u16.to_le_bytes()); // iattr
    zip.extend_from_slice(&0u32.to_le_bytes()); // eattr
    zip.extend_from_slice(&0u32.to_le_bytes()); // local header offset
    zip.extend_from_slice(fname);
    let cd_size = zip.len() as u32 - cd_offset;

    // EOCD
    zip.extend_from_slice(b"PK\x05\x06");
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&1u16.to_le_bytes());
    zip.extend_from_slice(&1u16.to_le_bytes());
    zip.extend_from_slice(&cd_size.to_le_bytes());
    zip.extend_from_slice(&cd_offset.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());

    let reader = Arc::new(MemoryRangeReader(zip));
    let mut parser = RemoteZipParser::new(reader);
    let files = parser.parse().await.unwrap();
    assert!(files.contains_key("boot.img"));
    assert_eq!(files["boot.img"].comp_size, 8);

    // Payload manifest minimal protobuf: field 13 (0x6A) -> partition name field 1 (0x0A) "boot"
    let part = [0x0A, 4, b'b', b'o', b'o', b't'];
    let mut manifest = vec![0x6A, part.len() as u8];
    manifest.extend_from_slice(&part);
    let parts = parse_payload_manifest(&manifest).unwrap();
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].0, "boot");
    assert_eq!(decompress_payload_op(b"hello", OP_REPLACE).unwrap(), b"hello");
}

#[test]
fn test_fastboot_token_and_sparse_split() {
    let resp = FastbootResponse {
        info_lines: vec!["token: ABCD".into(), "token: 1234".into()],
        okay: "".into(),
    };
    assert_eq!(extract_token_from_response(&resp), "ABCD1234");

    // Raw file larger than max_download_size gets split into valid sparse chunks
    let tmp = std::env::temp_dir().join(format!("mitool_sparse_{}.img", std::process::id()));
    let raw = vec![0x5Au8; 64 * 1024]; // 64 KiB
    std::fs::write(&tmp, &raw).unwrap();
    let chunks = split_sparse_or_raw(&tmp, 32 * 1024).unwrap();
    assert!(chunks.len() >= 2);
    for c in &chunks {
        assert!(c.len() <= 32 * 1024);
        let hdr = SparseHeader::parse(c).unwrap();
        assert_eq!(hdr.magic, SPARSE_HEADER_MAGIC);
    }

    let mut streamed = 0usize;
    for_each_sparse_chunk(&tmp, 32 * 1024, |chunk, idx, total| {
        assert!(chunk.len() <= 32 * 1024);
        assert!(idx < total.max(idx + 1));
        assert_eq!(SparseHeader::parse(&chunk).unwrap().magic, SPARSE_HEADER_MAGIC);
        streamed += 1;
        Ok(())
    })
    .unwrap();
    assert_eq!(streamed, chunks.len());
    let _ = std::fs::remove_file(&tmp);
}

#[test]
fn test_session_store_security_and_redaction() {
    assert!(validate_sid("unlockApi").is_ok());
    assert!(validate_sid("18n_bbs_global").is_ok());
    assert!(validate_sid("").is_err());
    assert!(validate_sid("../etc/passwd").is_err());
    assert!(validate_sid("a/b").is_err());
    assert!(validate_sid("..").is_err());

    let tok = PassToken {
        device_id: "dev123".into(),
        pass_token: "super_secret_token_value".into(),
        user_id: "42".into(),
    };
    let dbg = format!("{tok:?}");
    assert!(!dbg.contains("super_secret_token_value"));
    assert!(dbg.contains("[REDACTED]"));

    let tmp = std::env::temp_dir().join(format!("mitool_sess_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let store = SessionStore::new(&tmp);
    store.save("unlockApi", &tok).unwrap();
    let loaded = store.load("unlockApi").unwrap().unwrap();
    assert_eq!(loaded, tok);
    assert!(store.load("../escape").is_err());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = store.session_path("unlockApi").unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    assert!(store.delete("unlockApi").unwrap());
    assert!(store.load("unlockApi").unwrap().is_none());
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn test_security_sanitizers_and_cookies() {
    // FCE filename sanitizer
    assert_eq!(safe_output_filename("boot.img").unwrap(), "boot.img");
    assert!(safe_output_filename("../boot.img").is_err());
    assert!(safe_output_filename("dir/boot.img").is_err());
    assert!(safe_output_filename("..").is_err());
    assert!(safe_output_filename("").is_err());

    // Flash script traversal rejection
    let evil = "fastboot $* flash boot ../../etc/shadow\n";
    assert!(parse_flash_script_str(evil, Path::new("/rom")).is_err());

    // Shared cookie header extractor
    let mut headers = reqwest::header::HeaderMap::new();
    headers.append(
        reqwest::header::SET_COOKIE,
        "userId=12345; Path=/; HttpOnly".parse().unwrap(),
    );
    headers.append(
        reqwest::header::SET_COOKIE,
        "passToken=abc=def; Secure".parse().unwrap(),
    );
    let map = extract_cookies_from_headers(&headers);
    assert_eq!(map.get("userId").map(String::as_str), Some("12345"));
    assert_eq!(map.get("passToken").map(String::as_str), Some("abc=def"));
}

pub const XIAOMI_FAST_DOMAIN: &str =
    "bkt-sgp-miui-ota-update-alisgp.oss-ap-southeast-1.aliyuncs.com";

pub const XIAOMI_ORIGINAL_DOMAINS: &[&str] = &[
    "ultimateota.d.miui.com",
    "superota.d.miui.com",
    "bigota.d.miui.com",
    "cdnorg.d.miui.com",
    "bn.d.miui.com",
    "hugeota.d.miui.com",
    "cdn-ota.azureedge.net",
    "airtel.bigota.d.miui.com",
];

/// Rewrite known Xiaomi OTA CDN mirrors to the faster OSS endpoint (exact `fcetool/fasturl.py` port).
pub fn fasturl(url: &str) -> String {
    for orig in XIAOMI_ORIGINAL_DOMAINS {
        if url.contains(orig) {
            return url.replace(orig, XIAOMI_FAST_DOMAIN);
        }
    }
    url.to_string()
}

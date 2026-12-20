use serde::{Deserialize, Serialize};

/// Complete structured reference entry for a Xiaomi Mi Unlock API error code.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnlockCodeInfo {
    pub code: i64,
    pub title: &'static str,
    pub keyword: &'static str,
    pub cause: &'static str,
    pub solution: &'static str,
}

const UNLOCK_CODES: &[UnlockCodeInfo] = &[
    UnlockCodeInfo {
        code: 10000,
        title: "Request parameter error",
        keyword: "parameter",
        cause: "Invalid device token or product.",
        solution: "Restart the tool and ensure your device is properly connected in Fastboot mode.",
    },
    UnlockCodeInfo {
        code: 10013,
        title: "Device not activated",
        keyword: "not activated",
        cause: "Motherboard replacement, changed IMEI, installment purchase, or custom DNS in use.",
        solution: "Disable custom DNS, switch SIM slot, toggle Find My Device, enable Call History & Messages sync in Xiaomi Cloud on mobile data, rebind account in Developer Options, and wait 24 hours.",
    },
    UnlockCodeInfo {
        code: 10013,
        title: "Device activated for less than 7 days",
        keyword: "7 days",
        cause: "Likely due to the SIM card not being activated for at least 7 days.",
        solution: "Activate SIM in Xiaomi Cloud on mobile data, rebind account in Developer Options, and wait for the 7-day period (UTC+8) to expire.",
    },
    UnlockCodeInfo {
        code: 10013,
        title: "Device activation time too short",
        keyword: "too short",
        cause: "Phone purchase or activation period hasn't exceeded 7 days yet.",
        solution: "Wait for the displayed number of hours to expire, then run the tool again.",
    },
    UnlockCodeInfo {
        code: 10023,
        title: "Annual device limit reached",
        keyword: "more devices",
        cause: "Since 2025, only one device per year can be unlocked per Xiaomi account.",
        solution: "Use a new Xiaomi account, or wait one year.",
    },
    UnlockCodeInfo {
        code: 20030,
        title: "Monthly unlock token limit reached",
        keyword: "this month",
        cause: "You already retrieved a new encryptData (token) this month with this account.",
        solution: "Wait until the 1st of next month.",
    },
    UnlockCodeInfo {
        code: 20031,
        title: "Account not bound to device",
        keyword: "Mi Unlock status",
        cause: "Account is not bound in Developer Options -> Mi Unlock Status.",
        solution: "Go to Developer Options -> Mi Unlock Status -> Agree -> Add account and device. If already bound, try manually changing dataCenterZone.",
    },
    UnlockCodeInfo {
        code: 20033,
        title: "Account not authorized to unlock",
        keyword: "not authorized",
        cause: "The account has been restricted by Xiaomi servers due to suspicious activity.",
        solution: "Try enabling Find Device in settings. If that fails, use a different Xiaomi account.",
    },
    UnlockCodeInfo {
        code: 20035,
        title: "Outdated unlock client version",
        keyword: "upgrade",
        cause: "The tool is using an outdated clientVersion.",
        solution: "Update to the latest version of mitool-rs.",
    },
    UnlockCodeInfo {
        code: 20036,
        title: "Waiting period active",
        keyword: "hours later",
        cause: "Normal Xiaomi bootloader unlock waiting period (varies by device).",
        solution: "Wait until the displayed hours expire without re-adding your account in MIUI (which resets the timer). If stuck at 144h, the account may be suspended.",
    },
    UnlockCodeInfo {
        code: 20038,
        title: "Device locked by Find Device",
        keyword: "查找手机",
        cause: "The device is locked by a Xiaomi account via Find Device.",
        solution: "Log in to i.mi.com/mobile/find with that account, select the device, and disable Locate Device.",
    },
    UnlockCodeInfo {
        code: 20039,
        title: "Device basic data verification failed",
        keyword: "basic data",
        cause: "The device token is incomplete and missing required fields.",
        solution: "No confirmed solution at this time. Verify device firmware and Fastboot connection.",
    },
    UnlockCodeInfo {
        code: 20041,
        title: "No phone number linked",
        keyword: "phone number",
        cause: "The Xiaomi account has no associated phone number.",
        solution: "Add a phone number at https://account.xiaomi.com/pass/serviceLogin?checkSafePhone=true",
    },
    UnlockCodeInfo {
        code: 20045,
        title: "Invalid server region / region mismatch",
        keyword: "official website",
        cause: "Invalid dataCenterZone selected.",
        solution: "Change dataCenterZone manually in the tool and retry.",
    },
    UnlockCodeInfo {
        code: 20045,
        title: "Account region does not match device region",
        keyword: "does not match",
        cause: "Mismatch between account region and device sale region (e.g. Global account on China device).",
        solution: "Use a Xiaomi account registered in the same region as the device (Chinese device -> Chinese account).",
    },
    UnlockCodeInfo {
        code: 30002,
        title: "Mi Community authorization required",
        keyword: "Mi Community",
        cause: "Account is not bound in Mi Unlock Status or lacks HyperOS unlock authorization.",
        solution: "Apply for unlock permission in the Mi Community tab, then go to Developer Options -> Mi Unlock Status -> Add account and device. If already bound, try switching dataCenterZone.",
    },
];

pub fn all_unlock_codes() -> &'static [UnlockCodeInfo] {
    UNLOCK_CODES
}

/// Look up the best-matching error reference entry for a given Mi Unlock API code and message.
pub fn lookup_unlock_error(code: i64, message: &str) -> Option<&'static UnlockCodeInfo> {
    let lower = message.to_lowercase();
    let matches: Vec<&UnlockCodeInfo> = UNLOCK_CODES.iter().filter(|e| e.code == code).collect();
    if matches.is_empty() {
        return None;
    }
    if matches.len() == 1 {
        return Some(matches[0]);
    }
    matches
        .iter()
        .find(|e| lower.contains(&e.keyword.to_lowercase()))
        .copied()
        .or_else(|| Some(matches[0]))
}

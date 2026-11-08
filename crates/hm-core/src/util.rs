//! 跨 crate 共用的小纯函数（TD-03）：此前各 crate 各写一份、口径靠人肉对齐。
//!
//! | 函数 | 原先的副本 |
//! | --- | --- |
//! | [`crate::util::sha256_hex`] | `hm-core/tracker/match_.rs`（手写 FIPS 180-4）、`hm-data/matches/record.rs`、`hm-app/ipc/data.rs` |
//! | [`crate::util::days_from_civil`] / [`crate::util::civil_from_days`] | `hm-core/log/time.rs`、`hm-data/clock.rs`（两个方向）、`hm-data/cloud/parse.rs`、`hm-app/logging.rs` |
//!
//! cardId 多键集合在 [`crate::card_id::group_id_set`]。

use sha2::{Digest as _, Sha256};

/// SHA-256 的小写十六进制摘要。
///
/// `matchSourceKey` / `legacy:` 战绩键都靠它与 TS 逐字节一致（老用户升级后按键去重），
/// 口径锁在 FIPS 180-4 的官方向量上（见单测）。
#[must_use]
pub fn sha256_hex(data: &[u8]) -> String {
    use std::fmt::Write as _;
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(64);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// 公历年月日 → 自 1970-01-01 起的天数（Howard Hinnant `days_from_civil`）。
///
/// `month` 取 1..=12；`day` 可越界（0、负数或超过当月天数），结果按天线性顺延——
/// 调用方借此表达「本月第 0 天」「下月第 1 天」。
#[must_use]
pub fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400; // [0, 399]
    let mp = (month + 9) % 12; // [0, 11]
    let doy = (153 * mp + 2) / 5 + day - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    era * 146_097 + doe - 719_468
}

/// 自 1970-01-01 起的天数 → 公历 `(年, 月, 日)`（Howard Hinnant `civil_from_days`）。
#[must_use]
pub fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097); // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::{civil_from_days, days_from_civil, sha256_hex};

    /// FIPS 180-4 官方向量（原手写实现的同一组用例）。
    #[test]
    fn sha256_matches_fips_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        assert_eq!(
            sha256_hex(&[b'a'; 1000]),
            "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3"
        );
    }

    #[test]
    fn civil_round_trips_across_eras() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19_782), (2024, 2, 29));
        assert_eq!(days_from_civil(2024, 2, 29), 19_782);
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        // 日越界线性顺延：3 月第 0 天 = 2 月最后一天
        assert_eq!(days_from_civil(2024, 3, 0), days_from_civil(2024, 2, 29));
        for days in (-800_000..800_000).step_by(97) {
            let (y, m, d) = civil_from_days(days);
            assert!((1..=12).contains(&m) && (1..=31).contains(&d));
            assert_eq!(days_from_civil(y, m, d), days, "{y}-{m}-{d}");
        }
    }
}

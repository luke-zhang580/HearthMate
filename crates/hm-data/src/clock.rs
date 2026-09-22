//! 时钟与本地日历。
//!
//! TS 侧到处直接用 `Date.now()` 与 `new Date(ts).getFullYear()`（本地时区）。
//! Rust 标准库没有时区，因此这里分两层：
//!
//! - [`Clock`]：墙钟。生产用系统时钟，测试 / 金标注入固定值
//!   （TS 侧 `ArenaStore` 的 `opts.now`、`dumpGolden` 的 `GOLDEN_NOW_MS` 同一用途）。
//! - [`LocalTz`]：某一时刻的本地 UTC 偏移。`matchMonthKey`（`YYYY-MM`）、
//!   CSV 的 `formatLocalIso`、「今日战绩」的本地 00:00 都按本地日历算，换机器换时区
//!   结果就不同——这是 TS 既有口径，向后兼容要求原样保留。
//!
//! 日历换算（epoch 毫秒 ↔ 年月日时分秒）用 Howard Hinnant 的 `civil_from_days`，
//! 不依赖第三方格式化，保证与 JS `Date` 的公历口径逐字段一致（含 1970 年前的负时间戳）。

use std::time::{SystemTime, UNIX_EPOCH};

/// 系统墙钟（epoch 毫秒）。时钟早于 1970 时返回负值，与 `Date.now()` 同域。
#[must_use]
pub fn system_now_ms() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_millis()).unwrap_or(i64::MAX),
        Err(e) => -i64::try_from(e.duration().as_millis()).unwrap_or(i64::MAX),
    }
}

/// 墙钟来源。`Fixed` 用于测试与金标（TS 的 `opts.now` 注入点）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Clock {
    /// 系统时钟。
    #[default]
    System,
    /// 固定时刻（epoch 毫秒）。
    Fixed(i64),
}

impl Clock {
    /// 当前时刻（epoch 毫秒）。
    #[must_use]
    pub fn now_ms(&self) -> i64 {
        match self {
            Self::System => system_now_ms(),
            Self::Fixed(ms) => *ms,
        }
    }
}

/// 本地时区口径。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LocalTz {
    /// 跟随操作系统（生产口径，与 JS `new Date(...)` 一致）。
    #[default]
    System,
    /// 固定 UTC 偏移（分钟，东为正）。金标钉 `TZ=UTC` 即 `Fixed(0)`。
    Fixed(i32),
}

impl LocalTz {
    /// 该时刻的本地 UTC 偏移（分钟，东为正）。
    ///
    /// 对应 JS 的 `-new Date(ts).getTimezoneOffset()`。
    #[must_use]
    pub fn offset_minutes(&self, ts_ms: i64) -> i32 {
        match self {
            Self::Fixed(min) => *min,
            Self::System => {
                use chrono::{Local, TimeZone};
                match Local.timestamp_millis_opt(ts_ms) {
                    chrono::LocalResult::Single(dt) | chrono::LocalResult::Ambiguous(dt, _) => {
                        use chrono::Offset;
                        dt.offset().fix().local_minus_utc() / 60
                    }
                    // 夏令时跳变的「不存在时刻」：退到 UTC，宁可差一小时也不 panic
                    chrono::LocalResult::None => 0,
                }
            }
        }
    }
}

impl LocalTz {
    /// 换成 `hm-core` 的偏移注入件（Tracker / 竞技场解析器 / tail 锚点共用同一来源）。
    ///
    /// `Fixed(0)` 退化为 [`hm_core::log::time::LocalOffset::utc`]，与金标口径一致。
    #[must_use]
    pub fn local_offset(self) -> hm_core::log::time::LocalOffset {
        match self {
            Self::Fixed(min) => hm_core::log::time::LocalOffset::fixed(min),
            Self::System => {
                hm_core::log::time::LocalOffset::from_fn(move |ts| self.offset_minutes(ts))
            }
        }
    }
}

/// 本地日历字段（年、月 1–12、日 1–31、时、分、秒、毫秒）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CivilTime {
    /// 公历年（可为负，与 JS `getFullYear()` 同域）。
    pub year: i64,
    /// 月份 1–12。
    pub month: u32,
    /// 日 1–31。
    pub day: u32,
    /// 时 0–23。
    pub hour: u32,
    /// 分 0–59。
    pub minute: u32,
    /// 秒 0–59。
    pub second: u32,
    /// 毫秒 0–999。
    pub millis: u32,
}

/// 天数（自 1970-01-01）→ 公历年月日（Howard Hinnant `civil_from_days`）。
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32; // [1, 12]
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 公历年月日 → 天数（自 1970-01-01）（Howard Hinnant `days_from_civil`）。
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64; // [0, 399]
    let mp = if m > 2 { m - 3 } else { m + 9 } as u64; // [0, 11]
    let doy = (153 * mp + 2) / 5 + u64::from(d) - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    era * 146_097 + doe as i64 - 719_468
}

/// 欧几里得除法（向下取整），负毫秒也能正确落到前一天。
fn div_floor(a: i64, b: i64) -> i64 {
    let q = a / b;
    if a % b != 0 && ((a < 0) != (b < 0)) {
        q - 1
    } else {
        q
    }
}

fn rem_floor(a: i64, b: i64) -> i64 {
    a - div_floor(a, b) * b
}

const MS_PER_DAY: i64 = 86_400_000;

/// epoch 毫秒 + 本地偏移 → 本地日历字段。
#[must_use]
pub fn civil_from_ms(ts_ms: i64, offset_minutes: i32) -> CivilTime {
    let local = ts_ms + i64::from(offset_minutes) * 60_000;
    let days = div_floor(local, MS_PER_DAY);
    let ms_of_day = rem_floor(local, MS_PER_DAY);
    let (year, month, day) = civil_from_days(days);
    CivilTime {
        year,
        month,
        day,
        hour: (ms_of_day / 3_600_000) as u32,
        minute: ((ms_of_day / 60_000) % 60) as u32,
        second: ((ms_of_day / 1_000) % 60) as u32,
        millis: (ms_of_day % 1_000) as u32,
    }
}

/// 本地日历字段 → epoch 毫秒（给定偏移）。
#[must_use]
pub fn ms_from_civil(civil: &CivilTime, offset_minutes: i32) -> i64 {
    let days = days_from_civil(civil.year, civil.month, civil.day);
    days * MS_PER_DAY
        + i64::from(civil.hour) * 3_600_000
        + i64::from(civil.minute) * 60_000
        + i64::from(civil.second) * 1_000
        + i64::from(civil.millis)
        - i64::from(offset_minutes) * 60_000
}

/// 该时刻所在**本地**自然日的 00:00（epoch 毫秒）。
///
/// 对应 TS `todayRecordFrom` 里的 `start.setHours(0,0,0,0)`。
#[must_use]
pub fn local_day_start_ms(ts_ms: i64, tz: LocalTz) -> i64 {
    let offset = tz.offset_minutes(ts_ms);
    let civil = civil_from_ms(ts_ms, offset);
    let midnight = CivilTime {
        hour: 0,
        minute: 0,
        second: 0,
        millis: 0,
        ..civil
    };
    // 与 JS `setHours(0,0,0,0)` 同口径：偏移按**原时刻**取（同一天内偏移基本不变；
    // 夏令时跳变日的边缘差一小时，JS 也有同样的行为差）。
    ms_from_civil(&midnight, offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch_round_trips() {
        for ts in [0i64, 1_768_478_400_000, -1, -86_400_000, 1_789_819_200_000] {
            let civil = civil_from_ms(ts, 0);
            assert_eq!(ms_from_civil(&civil, 0), ts, "ts={ts}");
        }
    }

    #[test]
    fn known_instants_match_js_date() {
        // new Date(Date.UTC(2026, 0, 15, 12)) → 2026-01-15T12:00:00Z
        let c = civil_from_ms(1_768_478_400_000, 0);
        assert_eq!((c.year, c.month, c.day, c.hour), (2026, 1, 15, 12));
        // GOLDEN_NOW_MS = Date.UTC(2026, 8, 19, 12)
        let c = civil_from_ms(1_789_819_200_000, 0);
        assert_eq!((c.year, c.month, c.day, c.hour), (2026, 9, 19, 12));
        // 1969-12-31T23:59:59.999Z
        let c = civil_from_ms(-1, 0);
        assert_eq!(
            (c.year, c.month, c.day, c.hour, c.minute, c.second, c.millis),
            (1969, 12, 31, 23, 59, 59, 999)
        );
    }

    #[test]
    fn offset_shifts_calendar_day() {
        // UTC 2026-01-15T12:00Z 在 UTC+8 是 20:00 同日，在 UTC-8 是 04:00 同日
        assert_eq!(civil_from_ms(1_768_478_400_000, 480).hour, 20);
        assert_eq!(civil_from_ms(1_768_478_400_000, -480).hour, 4);
        // 跨日：UTC 23:50 在 UTC+8 已是次日 07:50
        let ts = 1_768_478_400_000 + 11 * 3_600_000 + 50 * 60_000; // 23:50Z
        let c = civil_from_ms(ts, 480);
        assert_eq!((c.day, c.hour, c.minute), (16, 7, 50));
    }

    #[test]
    fn day_start_is_local_midnight() {
        let ts = 1_768_478_400_000; // 2026-01-15T12:00Z
        assert_eq!(
            local_day_start_ms(ts, LocalTz::Fixed(0)),
            ts - 12 * 3_600_000
        );
        assert_eq!(
            local_day_start_ms(ts, LocalTz::Fixed(480)),
            ts - 20 * 3_600_000
        );
    }
}

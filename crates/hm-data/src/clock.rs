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

/// 跨启动复用本地日历聚合时绑定系统时区；读取失败不允许复用盘上日历缓存。
#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "Windows 时区标识通过 Win32 读取，输出指针只借用本地独占结构体"
)]
pub(crate) fn system_calendar_fingerprint(_now_ms: i64) -> Option<String> {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::Time::{
        GetDynamicTimeZoneInformation, DYNAMIC_TIME_ZONE_INFORMATION, TIME_ZONE_ID_INVALID,
    };
    let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
    // SAFETY: Win32 只在调用期间写入这份独占、正确大小且已初始化的输出结构体。
    if unsafe { GetDynamicTimeZoneInformation(&raw mut zone) } == TIME_ZONE_ID_INVALID {
        return None;
    }
    let date = |value: SYSTEMTIME| {
        [
            value.wYear,
            value.wMonth,
            value.wDayOfWeek,
            value.wDay,
            value.wHour,
            value.wMinute,
            value.wSecond,
            value.wMilliseconds,
        ]
    };
    let key_end = zone
        .TimeZoneKeyName
        .iter()
        .position(|c| *c == 0)
        .unwrap_or(zone.TimeZoneKeyName.len());
    Some(format!(
        "windows:{:?}:{:?}:{}:{}:{}:{:?}:{:?};TZ:{:?}",
        &zone.TimeZoneKeyName[..key_end],
        zone.DynamicDaylightTimeDisabled,
        zone.Bias,
        zone.StandardBias,
        zone.DaylightBias,
        date(zone.StandardDate),
        date(zone.DaylightDate),
        std::env::var_os("TZ")
    ))
}

/// 非 Windows 平台暂用偏移锚点；不同 DST 切换日或历史规则更新仍可能需要重建缓存。
#[cfg(not(windows))]
pub(crate) fn system_calendar_fingerprint(now_ms: i64) -> Option<String> {
    let year = civil_from_ms(now_ms, 0).year;
    let offset_at = |month| {
        let anchor = CivilTime {
            year,
            month,
            day: 15,
            hour: 12,
            minute: 0,
            second: 0,
            millis: 0,
        };
        LocalTz::System.offset_minutes(ms_from_civil(&anchor, 0))
    };
    Some(format!(
        "system:{year}:{}:{}:{};TZ:{:?}",
        LocalTz::System.offset_minutes(now_ms),
        offset_at(1),
        offset_at(7),
        std::env::var_os("TZ")
    ))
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
    let (year, month, day) = hm_core::util::civil_from_days(days);
    // 月 1..=12、日 1..=31，不会截断
    CivilTime {
        year,
        month: month as u32,
        day: day as u32,
        hour: (ms_of_day / 3_600_000) as u32,
        minute: ((ms_of_day / 60_000) % 60) as u32,
        second: ((ms_of_day / 1_000) % 60) as u32,
        millis: (ms_of_day % 1_000) as u32,
    }
}

/// epoch 毫秒 → UTC ISO 8601 毫秒串，如 `2026-09-19T08:07:06.005Z`（日志行时间戳、备份包目录名与清单的
/// `createdAt`）。0–9999 年与 JS `toISOString()` 逐字符一致；范围外的年份不按 JS 写成带符号的六位年。
#[must_use]
pub fn iso_utc(epoch_ms: i64) -> String {
    let days = epoch_ms.div_euclid(MS_PER_DAY);
    let rem = epoch_ms.rem_euclid(MS_PER_DAY);
    let (y, m, d) = hm_core::util::civil_from_days(days);
    let ms = rem % 1000;
    let secs = rem / 1000;
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{ms:03}Z",
        secs / 3600,
        (secs / 60) % 60,
        secs % 60
    )
}

/// 本地日历字段 → epoch 毫秒（给定偏移）。
#[must_use]
pub fn ms_from_civil(civil: &CivilTime, offset_minutes: i32) -> i64 {
    let days =
        hm_core::util::days_from_civil(civil.year, i64::from(civil.month), i64::from(civil.day));
    days * MS_PER_DAY
        + i64::from(civil.hour) * 3_600_000
        + i64::from(civil.minute) * 60_000
        + i64::from(civil.second) * 1_000
        + i64::from(civil.millis)
        - i64::from(offset_minutes) * 60_000
}

/// 解析已发生的 ISO 日期；空值、非法值、纪元以前及未来时间不作为已知事实。
#[must_use]
pub fn parse_past_iso8601_ms(date: Option<&str>, now: i64) -> Option<i64> {
    let ts = parse_iso8601_ms(date?.trim())?;
    (ts > 0 && ts <= now).then_some(ts)
}

/// ISO-8601 / RFC3339 文本 → epoch 毫秒：`YYYY-MM-DD`，或
/// `YYYY-MM-DD[T| ]HH:MM[:SS[.fff…]][Z|±HH[:MM]]`。
///
/// crate 内唯一一份（IR-G3-10）：竞技场补丁日（`arena::season::arena_patch_date_ms`）与云统计
/// 载荷时间戳（`cloud::parse::payload_source_updated_at`）都走这里。此前两边各写一份，赛季那份
/// 忽略时区偏移——`+08:00` 的补丁日晚算 8 小时，窗口边界附近的轮次归属与云统计对不上。
///
/// 口径：只有日期、或有时刻但没写偏移的，都按 UTC（与上游实测形状一致；TS `Date.parse` 对
/// 无偏移的日期时刻按本地时区，这一点不跟）；小数秒取前三位；时 / 分 / 秒越界返回 `None`；
/// 偏移之后的尾随字符不看。无法解析返回 `None`（等价于 TS `Date.parse` → `NaN`）。
#[must_use]
pub fn parse_iso8601_ms(text: &str) -> Option<i64> {
    let s = text.trim();
    let bytes = s.as_bytes();
    if bytes.len() < 10 || bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return None;
    }
    let year: i64 = s.get(0..4)?.parse().ok()?;
    let month: u32 = s.get(5..7)?.parse().ok()?;
    let day: u32 = s.get(8..10)?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (mut hour, mut minute, mut second, mut millis) = (0u32, 0u32, 0u32, 0u32);
    let mut offset_minutes = 0i32;
    if bytes.len() > 10 {
        if !matches!(bytes.get(10), Some(b'T' | b' ')) {
            return None;
        }
        hour = s.get(11..13)?.parse().ok()?;
        if bytes.get(13) != Some(&b':') {
            return None;
        }
        minute = s.get(14..16)?.parse().ok()?;
        let mut rest = s.get(16..).unwrap_or("");
        if let Some(sec) = rest.strip_prefix(':') {
            second = sec.get(0..2)?.parse().ok()?;
            rest = sec.get(2..).unwrap_or("");
        }
        if let Some(frac) = rest.strip_prefix('.') {
            let digits: String = frac.chars().take_while(char::is_ascii_digit).collect();
            let scaled = format!("{digits:0<3}");
            millis = scaled.get(0..3)?.parse().ok()?;
            rest = frac.get(digits.len()..).unwrap_or("");
        }
        if let Some(tz) = rest.strip_prefix(['+', '-']) {
            let sign = if rest.starts_with('-') { -1 } else { 1 };
            let h: i32 = tz.get(0..2)?.parse().ok()?;
            let m_text = tz.get(2..).unwrap_or("");
            let m_text = m_text.strip_prefix(':').unwrap_or(m_text);
            let m: i32 = m_text.get(0..2).and_then(|t| t.parse().ok()).unwrap_or(0);
            if h > 23 || m > 59 {
                return None;
            }
            offset_minutes = sign * (h * 60 + m);
        }
        if hour > 23 || minute > 59 || second > 59 {
            return None;
        }
    }
    Some(ms_from_civil(
        &CivilTime {
            year,
            month,
            day,
            hour,
            minute,
            second,
            millis,
        },
        offset_minutes,
    ))
}

/// 该时刻所在**本地**自然日的起点（epoch 毫秒）：墙钟 00:00。夏令时恰在午夜起跳的那天（智利等西半球时区）
/// 墙钟 00:00 不存在，起点是当天第一个存在的时刻（新偏移下的 01:00），不会落到前一天的 23:00。
///
/// 对应 TS `todayRecordFrom` 里的 `start.setHours(0,0,0,0)`（JS 对不存在的本地时刻同样顺延）。
/// 换算在 [`hm_core::log::time::LocalOffset::local_day_start_ms`]。
#[must_use]
pub fn local_day_start_ms(ts_ms: i64, tz: LocalTz) -> i64 {
    tz.local_offset().local_day_start_ms(ts_ms)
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

    /// 闰年（含世纪闰年与世纪平年）、毫秒 0 / 999、1970 前后、四位年边界与 `i64` 两端。
    #[test]
    fn iso_utc_formats_edges() {
        for (ms, want) in [
            (0, "1970-01-01T00:00:00.000Z"),
            (999, "1970-01-01T00:00:00.999Z"),
            (-1, "1969-12-31T23:59:59.999Z"),
            (-86_400_000, "1969-12-31T00:00:00.000Z"),
            (1_758_240_000_005, "2025-09-19T00:00:00.005Z"),
            (951_782_400_000, "2000-02-29T00:00:00.000Z"),
            (1_709_251_199_999, "2024-02-29T23:59:59.999Z"),
            (-2_203_891_200_001, "1900-02-28T23:59:59.999Z"),
            (-2_203_891_200_000, "1900-03-01T00:00:00.000Z"),
            (253_402_300_799_999, "9999-12-31T23:59:59.999Z"),
            (253_402_300_800_000, "10000-01-01T00:00:00.000Z"),
            (-62_167_219_200_000, "0000-01-01T00:00:00.000Z"),
            (-62_167_219_200_001, "-001-12-31T23:59:59.999Z"),
            (i64::MAX, "292278994-08-17T07:12:55.807Z"),
            (i64::MIN, "-292275055-05-16T16:47:04.192Z"),
        ] {
            assert_eq!(iso_utc(ms), want, "{ms}");
        }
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

    /// IR-G3-10：crate 内唯一的 ISO 解析器——日期 / 日期时刻 / 小数秒 / Z / ±HH:MM / ±HHMM / ±HH。
    #[test]
    fn iso8601_parses_dates_times_and_offsets() {
        let midnight = 1_788_220_800_000; // 2026-09-01T00:00:00Z
        for (text, expected) in [
            ("2026-09-01", Some(midnight)),
            ("  2026-09-01  ", Some(midnight)),
            ("2026-09-01T00:00:00Z", Some(midnight)),
            ("2026-09-01T00:00:00.000Z", Some(midnight)),
            ("2026-09-01 00:00:00", Some(midnight)),
            ("2026-09-01T00:00Z", Some(midnight)),
            ("2026-09-01T12:34:56.7Z", Some(midnight + 45_296_700)),
            ("2026-09-01T12:34:56.789123Z", Some(midnight + 45_296_789)),
            ("2026-09-01T08:00:00+08:00", Some(midnight)),
            ("2026-09-01T08:00:00+0800", Some(midnight)),
            ("2026-09-01T08:00:00+08", Some(midnight)),
            ("2026-08-31T19:00:00-05:00", Some(midnight)),
            ("2026-09-01T05:30:00.000+05:30", Some(midnight)),
            ("nope", None),
            ("2026/09/01", None),
            ("2026-13-01", None),
            ("2026-09-01X00:00:00Z", None),
            ("2026-09-01T24:00:00Z", None),
            ("2026-09-01T00:60:00Z", None),
            ("2026-09-01T00:00:00+24:00", None),
        ] {
            assert_eq!(parse_iso8601_ms(text), expected, "{text:?}");
        }
    }
}

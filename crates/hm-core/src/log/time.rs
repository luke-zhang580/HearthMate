//! `src/main/hs/logTime.ts` 的机械翻译：炉石日志的时间锚（L7）。
//!
//! 日志行只有时分秒、没有日期，所以任何绝对时刻都要靠一个「锚」：
//! - 实时行锚当前墙钟（会话可跨日，启动时的 mtime 会逐渐过期）；
//! - 追赶行锚会话起始日（目录名日期）并按时刻回退前向推进，推不动时才回落 mtime 单次回卷。
//!
//! # 与 TS 的一处语义差异（已登记）
//!
//! TS 的 [`day_start_ms`] / [`session_day_start_ms`] 用 `new Date(y, m, d)`，即**本地时区**；
//! `hm-core` 不依赖任何日历 crate，这里一律按 **UTC** 折日。金标导出进程自身钉死
//! `TZ=UTC`（`fixtures/golden/README.md`「已消除的非确定性」一节），故对拍逐位一致。
//! 需要本地时区口径时由 `hm-app` 侧把偏移量并进锚点后再调用本模块（波次 2 接线）。

use std::sync::LazyLock;

use regex::Regex;

/// JS 正则里的 `.`：排除 `\n` `\r` `\u2028` `\u2029`。
///
/// Rust 的 `.` 只排除 `\n`，**行尾残留的 `\r` 会被它吃掉**——而 TS 靠这一点把
/// 「CRLF 没剥干净」的行整条丢掉（`powerLogRealFormat.test.ts`：若 `\r` 混进解析器，
/// 标签值会被污染）。这条差异是金标 421 例里唯一一个能照出来的，必须逐字对齐。
pub const JS_DOT: &str = r"[^\n\r\x{2028}\x{2029}]";

/// 日志行：级别 + 时分秒 + 正文。四份合一（Power / Decks / Arena / LogWatcher 共用）。
///
/// TS：`/^[DIWE] ([\d:.]+)\s+(.*)$/`。两处改写：`\d` 在 Rust 的 `regex` 里默认是
/// Unicode Nd（JS 是 `[0-9]`），`.` 的排除集也不同（见 [`JS_DOT`]）。
/// 本正则是所有日志通道的**闸门**：它不匹配的行一律丢弃，因此下游拿到的 `rest`
/// 必然不含 `\r`，其余正则里的 `.` 可以照搬。
pub static RE_LOG_LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(r"^[DIWE] ([0-9:.]+)\s+({JS_DOT}*)$")).expect("RE_LOG_LINE")
});

/// 行内时间：只有时分秒（小数秒位数不定，炉石为 7 位 100ns）。
pub static RE_LOG_TIME_PART: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([0-9]{1,2}):([0-9]{2}):([0-9]{2})(?:\.([0-9]+))?$").expect("RE_LOG_TIME_PART")
});

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// 时刻回退超过此阈值才判跨日（乱序几分钟不算）。
pub const DAY_ROLLBACK_MS: i64 = 60 * 60 * 1000;
/// 推进结果允许比「现在」超前的容差（时区 / 时钟漂移）。
pub const FUTURE_TOLERANCE_MS: i64 = 60 * 60 * 1000;
/// 锚点刚过午夜时，前一晚 23:xx 的行应归到前一天。
const MIDNIGHT_ROLLBACK_WINDOW_MS: i64 = 6 * 60 * 60 * 1000;

/// 把整行按 [`RE_LOG_LINE`] 拆成 `(时间段, 正文)`；不匹配返回 `None`。
#[must_use]
pub fn split_log_line(line: &str) -> Option<(&str, &str)> {
    let caps = RE_LOG_LINE.captures(line)?;
    let time = caps.get(1)?.as_str();
    let rest = caps.get(2)?.as_str();
    // 借用原始行的切片，避免热路径上每行两次 String 分配。
    Some((time, rest))
}

/// 行内时间 → 日内毫秒；无法解析返回 `None`。
///
/// 小数秒沿用 TS 的 `Number('0.' + frac) * 1000` 再 `Math.floor`：两边都是 f64，
/// `.9999999` 一致地落到 999 而不是进位成 1000（金标向量里有这一条）。
#[must_use]
pub fn log_time_of_day_ms(time_part: Option<&str>) -> Option<i64> {
    let caps = RE_LOG_TIME_PART.captures(time_part.unwrap_or(""))?;
    let h: i64 = caps.get(1)?.as_str().parse().ok()?;
    let m: i64 = caps.get(2)?.as_str().parse().ok()?;
    let s: i64 = caps.get(3)?.as_str().parse().ok()?;
    let millis = fraction_millis(caps.get(4).map(|g| g.as_str()));
    Some(((h * 60 + m) * 60 + s) * 1000 + millis)
}

/// `Number('0.<frac>') * 1000` 后取下整。`frac` 缺省按 `'0'`（= 0 毫秒）。
fn fraction_millis(frac: Option<&str>) -> i64 {
    let text = format!("0.{}", frac.unwrap_or("0"));
    let value: f64 = text.parse().unwrap_or(0.0);
    (value * 1000.0).floor() as i64
}

/// 整行 → 日内毫秒（行首级别与时间由 [`RE_LOG_LINE`] 剥离）；无时间返回 `None`。
#[must_use]
pub fn line_time_of_day_ms(line: &str) -> Option<i64> {
    log_time_of_day_ms(split_log_line(line).map(|(time, _)| time))
}

/// 整行 → 日内 100ns ticks（LogWatcher 的归并排序口径）；无时间返回 `None`。
#[must_use]
pub fn log_time_ticks(line: &str) -> Option<i64> {
    let time_part = split_log_line(line).map(|(time, _)| time).unwrap_or("");
    let caps = RE_LOG_TIME_PART.captures(time_part)?;
    let h: i64 = caps.get(1)?.as_str().parse().ok()?;
    let m: i64 = caps.get(2)?.as_str().parse().ok()?;
    let s: i64 = caps.get(3)?.as_str().parse().ok()?;
    // TS：`Number(frac.slice(0, 7).padEnd(7, '0'))`。缺省小数位按 0 补足到 7 位。
    let raw = caps.get(4).map(|g| g.as_str()).unwrap_or("");
    let mut fraction = String::with_capacity(7);
    fraction.push_str(&raw[..raw.len().min(7)]);
    while fraction.len() < 7 {
        fraction.push('0');
    }
    let fraction: i64 = fraction.parse().unwrap_or(0);
    Some((h * 3600 + m * 60 + s) * 10_000_000 + fraction)
}

/// 某个时刻所在自然日的 00:00（UTC，见模块头注释的差异登记）。
#[must_use]
pub fn day_start_ms(at_ms: i64) -> i64 {
    at_ms.div_euclid(DAY_MS) * DAY_MS
}

/// 会话目录名 `Hearthstone_YYYY_MM_DD_HH_MM_SS` 里的日期 → 当日 00:00；解析不出返回 0。
#[must_use]
pub fn session_day_start_ms(session_key: &str) -> i64 {
    static RE_DATE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(20[0-9]{2})[_-]([0-9]{2})[_-]([0-9]{2})").expect("RE_DATE"));
    let Some(caps) = RE_DATE.captures(session_key) else {
        return 0;
    };
    let y: i64 = caps[1].parse().unwrap_or(0);
    let m: i64 = caps[2].parse().unwrap_or(0);
    let d: i64 = caps[3].parse().unwrap_or(0);
    civil_day_start_ms(y, m, d)
}

/// `new Date(y, m - 1, d).getTime()` 的 UTC 版。
///
/// JS 的 `Date` 会把越界的月 / 日**滚进**相邻月份（`new Date(2026, 12, 32)` = 2027-01-01），
/// 这里用 Howard Hinnant 的 `days_from_civil` 复现同样的滚动语义。
#[must_use]
pub fn civil_day_start_ms(year: i64, month: i64, day: i64) -> i64 {
    // 月份先归一到 1..=12，溢出部分滚进年；日的溢出由 days_from_civil 的公式天然承担。
    let month0 = month - 1;
    let year = year + month0.div_euclid(12);
    let month = month0.rem_euclid(12) + 1;
    days_from_civil(year, month, day) * DAY_MS
}

/// 民用日历 → Unix 纪元日数（Howard Hinnant, `chrono`-free）。`month` ∈ 1..=12。
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 }.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// 锚定折叠：把日内时刻贴到锚点所在的自然日；落在锚点之后太远就回卷一天。
///
/// 只处理单日回卷，多日会话请用 [`LogDayCursor`]。
#[must_use]
pub fn anchored_log_time_ms(tod_ms: i64, anchor_ms: i64) -> Option<i64> {
    if anchor_ms <= 0 {
        return None;
    }
    let mut candidate = day_start_ms(anchor_ms) + tod_ms;
    if candidate > anchor_ms + MIDNIGHT_ROLLBACK_WINDOW_MS {
        candidate -= DAY_MS;
    }
    Some(candidate)
}

/// 跨多日前向推进的日期游标（追赶用）。
///
/// 日志行按文件顺序到达，时刻回退超阈值即跨日；推进后若落到「现在」之后（超容差）
/// 说明回退是乱序而非跨日，拒绝推进。单调水位保证同一次追赶内事件不回退
/// （否则战绩 / 轮次窗口会串）。
#[derive(Debug, Clone, Default)]
pub struct LogDayCursor {
    day_ms: i64,
    /// `-1` = 尚无参照（对应 TS 的 `lastTodMs = -1`）。
    last_tod_ms: i64,
    last_ts: i64,
}

impl LogDayCursor {
    #[must_use]
    pub fn new() -> Self {
        Self {
            day_ms: 0,
            last_tod_ms: -1,
            last_ts: 0,
        }
    }

    /// 以 `start_day_ms`（会话起始日 00:00）开始计。0 表示未就绪。
    pub fn reset(&mut self, start_day_ms: i64) {
        self.day_ms = if start_day_ms > 0 { start_day_ms } else { 0 };
        self.last_tod_ms = -1;
        self.last_ts = 0;
    }

    #[must_use]
    pub fn active(&self) -> bool {
        self.day_ms > 0
    }

    /// `tod_ms` → 绝对毫秒；`limit_ms` 是「不该超过」的上界（文件 mtime 或当前墙钟）。
    pub fn resolve(&mut self, tod_ms: i64, limit_ms: i64) -> i64 {
        if self.last_tod_ms >= 0 && self.last_tod_ms - tod_ms > DAY_ROLLBACK_MS {
            let advanced = self.day_ms + DAY_MS;
            if advanced + tod_ms <= limit_ms + FUTURE_TOLERANCE_MS {
                self.day_ms = advanced;
            }
        }
        self.last_tod_ms = tod_ms;
        let mut candidate = self.day_ms + tod_ms;
        if candidate > limit_ms + FUTURE_TOLERANCE_MS {
            candidate = limit_ms;
        }
        if candidate < self.last_ts {
            candidate = self.last_ts;
        }
        self.last_ts = candidate;
        candidate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_line_splits_level_and_time() {
        let (time, rest) = split_log_line("D 10:00:00.0000000 GameState.DebugPrintPower() - X")
            .expect("应匹配日志行");
        assert_eq!(time, "10:00:00.0000000");
        assert_eq!(rest, "GameState.DebugPrintPower() - X");
        assert!(split_log_line("没有级别前缀的行").is_none());
    }

    /// 行尾残留 `\r` 时整行不匹配（TS 同款：`.` 不吃 `\r`）。
    #[test]
    fn trailing_cr_rejects_the_line() {
        assert!(
            split_log_line("D 03:14:15.1234567 GameState.DebugPrintPower() - CREATE_GAME\r")
                .is_none()
        );
        assert!(
            split_log_line("D 03:14:15.1234567 GameState.DebugPrintPower() - CREATE_GAME")
                .is_some()
        );
    }

    #[test]
    fn fraction_floors_like_js() {
        assert_eq!(
            log_time_of_day_ms(Some("23:59:59.9999999")),
            Some(86_399_999)
        );
        assert_eq!(log_time_of_day_ms(Some("00:00:01.5")), Some(1_500));
        assert_eq!(log_time_of_day_ms(Some("9:5:3")), None);
        assert_eq!(log_time_of_day_ms(Some("24:00:00")), Some(86_400_000));
        assert_eq!(log_time_of_day_ms(None), None);
    }

    #[test]
    fn ticks_pad_to_seven_digits() {
        assert_eq!(
            log_time_ticks("E 06:30:00 no fraction"),
            Some(234_000_000_000)
        );
        assert_eq!(
            log_time_ticks("W 23:50:00.1234567 something"),
            Some(858_001_234_567)
        );
        assert_eq!(log_time_ticks("D not-a-time body"), None);
    }

    #[test]
    fn civil_dates_match_utc_epoch() {
        assert_eq!(
            session_day_start_ms("Hearthstone_2026_09_17_20_00_00"),
            1_789_603_200_000
        );
        assert_eq!(
            session_day_start_ms("Hearthstone_2026-09-17_20_00_00"),
            1_789_603_200_000
        );
        assert_eq!(session_day_start_ms("Hearthstone_no_date"), 0);
        assert_eq!(civil_day_start_ms(1970, 1, 1), 0);
    }

    #[test]
    fn anchored_rolls_back_over_midnight() {
        // 锚点 2026-09-18 00:30，行是前一晚 23:50 → 归到 09-17。
        let anchor = 1_789_691_400_000;
        assert_eq!(
            anchored_log_time_ms(85_800_000, anchor),
            Some(1_789_689_000_000)
        );
        assert_eq!(anchored_log_time_ms(85_800_000, 0), None);
    }
}

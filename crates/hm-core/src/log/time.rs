//! `archive/electron-ts:src/main/hs/logTime.ts` 的机械翻译：炉石日志的时间锚（L7）。
//!
//! 日志行只有时分秒、没有日期，所以任何绝对时刻都要靠一个「锚」：
//! - 实时行锚当前墙钟（会话可跨日，启动时的 mtime 会逐渐过期）；
//! - 追赶行锚会话起始日（目录名日期）并按时刻回退前向推进，推不动时才回落 mtime 单次回卷。
//!
//! # 本地时区：两个时间帧与 [`LocalOffset`]
//!
//! 炉石日志行的时分秒、会话目录名 `Hearthstone_YYYY_MM_DD_HH_MM_SS` 都是**本地墙钟**；
//! 文件 mtime、系统「现在」、落库的 `ts` 是 **epoch**。两者差一个本地 UTC 偏移。
//!
//! 本模块的折日函数（[`day_start_ms`] / [`session_day_start_ms`] / [`civil_day_start_ms`]）
//! 只做纯算术，按「把输入当 UTC」折日——喂 epoch 就是 UTC 折日，喂**墙钟帧**
//! （`epoch + 偏移`，见 [`LocalOffset::to_wall`]）就是本地折日。
//! 凡是把「日志时刻」与「epoch 锚点」拼到一起的地方，都必须先把锚点换进墙钟帧、
//! 拼完再用 [`LocalOffset::from_wall`] 换回 epoch（CR-01～03：UTC+8 下曾整体偏 8 / 16 h）。
//!
//! `hm-core` 不依赖时区数据：偏移由调用方注入（`hm-app` 注入系统时区，
//! `hm_data::clock::LocalTz::local_offset`）。缺省 [`LocalOffset::utc`]，两个帧重合——
//! 金标导出进程钉死 `TZ=UTC`（`fixtures/golden/README.md`「已消除的非确定性」一节），
//! 故缺省口径与金标逐位一致。

use std::sync::{Arc, LazyLock};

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

/// 本地 UTC 偏移的来源（分钟，东为正；对应 JS 的 `-new Date(ts).getTimezoneOffset()`）。
///
/// 一份实例贯穿 Tracker / Arena 解析器 / tail 归并，保证三处折日同源。
/// 克隆是 `Arc` 共享，开销可忽略。
#[derive(Clone, Default)]
pub struct LocalOffset {
    /// `None` = UTC（缺省、金标口径）。
    source: Option<Arc<dyn Fn(i64) -> i32 + Send + Sync>>,
}

impl std::fmt::Debug for LocalOffset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.source {
            None => f.write_str("LocalOffset(UTC)"),
            Some(_) => f.write_str("LocalOffset(injected)"),
        }
    }
}

impl LocalOffset {
    /// UTC（墙钟帧 = epoch）。
    #[must_use]
    pub fn utc() -> Self {
        Self::default()
    }

    /// 固定偏移（测试用；`+480` = UTC+8）。
    #[must_use]
    pub fn fixed(minutes: i32) -> Self {
        if minutes == 0 {
            return Self::utc();
        }
        Self::from_fn(move |_| minutes)
    }

    /// 由调用方给出「某 epoch 时刻的本地偏移（分钟）」。
    #[must_use]
    pub fn from_fn(f: impl Fn(i64) -> i32 + Send + Sync + 'static) -> Self {
        Self {
            source: Some(Arc::new(f)),
        }
    }

    /// `epoch_ms` 时刻的偏移（毫秒）。
    #[must_use]
    pub fn offset_ms(&self, epoch_ms: i64) -> i64 {
        self.source
            .as_ref()
            .map_or(0, |f| i64::from(f(epoch_ms)) * 60_000)
    }

    /// epoch → 本地墙钟帧（把本地年月日时分秒当 UTC 读出的毫秒数）。
    #[must_use]
    pub fn to_wall(&self, epoch_ms: i64) -> i64 {
        epoch_ms + self.offset_ms(epoch_ms)
    }

    /// 本地墙钟帧 → epoch。偏移按「近似 epoch」再取一次，夏令时跳变日边缘的误差不超过一次跳变。
    #[must_use]
    pub fn from_wall(&self, wall_ms: i64) -> i64 {
        if self.source.is_none() {
            return wall_ms;
        }
        let guess = wall_ms - self.offset_ms(wall_ms);
        wall_ms - self.offset_ms(guess)
    }

    /// 与 [`LocalOffset::to_wall`] 相同，但 `0`（= 锚点不可用）原样保留。
    #[must_use]
    pub fn anchor_to_wall(&self, epoch_ms: i64) -> i64 {
        if epoch_ms == 0 {
            0
        } else {
            self.to_wall(epoch_ms)
        }
    }

    /// 该时刻所在**本地**自然日 00:00 的 epoch。
    ///
    /// 与 `hm_data::clock::local_day_start_ms` 同口径：偏移按**原时刻**取
    /// （JS `setHours(0,0,0,0)` 的行为）。
    #[must_use]
    pub fn local_day_start_ms(&self, epoch_ms: i64) -> i64 {
        let off = self.offset_ms(epoch_ms);
        day_start_ms(epoch_ms + off) - off
    }
}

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

/// 某个时刻所在自然日的 00:00，按「输入即 UTC」折日（喂墙钟帧即本地折日，见模块头）。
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
    crate::util::days_from_civil(year, month, day) * DAY_MS
}

/// 锚定折叠（TS `anchoredLogTimeMs`）：把日内时刻贴到锚点所在的**本地**自然日；
/// 落在锚点之后太远就回卷一天。
///
/// 本地时区必须显式给出（A1-09）：早先这里是按 UTC 折日的无参版本，生产零调用，
/// 新调用方一旦直接用它就回到 CR-02。`anchor_ms` 与返回值都是 epoch。
///
/// 只处理单日回卷，多日会话请用 [`LogDayCursor`]。
#[must_use]
pub fn anchored_log_time_ms(tod_ms: i64, anchor_ms: i64, tz: &LocalOffset) -> Option<i64> {
    if anchor_ms <= 0 {
        return None;
    }
    let mut candidate = tz.local_day_start_ms(anchor_ms) + tod_ms;
    if candidate > anchor_ms + MIDNIGHT_ROLLBACK_WINDOW_MS {
        candidate -= DAY_MS;
    }
    Some(candidate)
}

/// 追赶首行所在日的「文件尾锚定」推算（B1-08 / A1-01 ②）。
///
/// 由 watcher 预扫回放区间（`tail::TickRollbackCounter`）得出：以 `Power.log` mtime
/// 锚死最后一行，再按回退次数反推首行所在日。与 Decks 交错（CR-03）、竞技场（P2-13）同口径。
/// 两个字段都在**墙钟帧**。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CatchupDayHint {
    /// 回放区间首个带时间的行所在日 00:00（墙钟帧）。
    pub day_ms: i64,
    /// 该行的日内毫秒（与 `day_ms` 配对：`day_ms` 是**这一行**的日期）。
    pub first_tod_ms: i64,
}

/// 游标以 `(day_ms, reference_tod_ms)` 起步时，`tod_ms` 这一行会落在哪一天（不计上限钳制）。
///
/// `reference_tod_ms < 0` = 无参照（首行就在 `day_ms` 当天）；`day_ms <= 0` = 未就绪，返回 0。
#[must_use]
pub fn cursor_first_line_day(day_ms: i64, reference_tod_ms: i64, tod_ms: i64) -> i64 {
    if day_ms <= 0 {
        return 0;
    }
    if reference_tod_ms >= 0 && reference_tod_ms - tod_ms > DAY_ROLLBACK_MS {
        day_ms + DAY_MS
    } else {
        day_ms
    }
}

/// 跨多日前向推进的日期游标（追赶用）。
///
/// 日志行按文件顺序到达，时刻回退超阈值即跨日；推进后若落到「现在」之后（超容差）
/// 说明回退是乱序而非跨日，拒绝推进。单调水位保证同一次追赶内事件不回退
/// （否则战绩 / 轮次窗口会串）。
///
/// **帧无关**：起始日、上限与返回值必须同一帧。日志时刻是本地墙钟，所以调用方一律喂
/// **墙钟帧**（起始日 = 目录名日期零点、上限 = `LocalOffset::to_wall(mtime)`），出口再逐条
/// `LocalOffset::from_wall`（B1-07：在 epoch 帧里「epoch 午夜 + 本地时刻」跨夏令时会偏 1 h）。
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
        self.reset_with_reference(start_day_ms, -1);
    }

    /// 同 [`LogDayCursor::reset`]，另给首行一个参照时刻（A1-01 ①）：`start_day_ms` 是
    /// `reference_tod_ms` **那一刻**所在的日期。会话目录名 `Hearthstone_…_23_00_00` 的
    /// 启动时刻就是这样的参照——首行 00:37 比 23:00 回退 >1 h，即已跨午夜
    /// （与竞技场 `catchup_last_tod_ms` 取会话启动时刻同口径）。`-1` = 无参照。
    pub fn reset_with_reference(&mut self, start_day_ms: i64, reference_tod_ms: i64) {
        self.day_ms = if start_day_ms > 0 { start_day_ms } else { 0 };
        self.last_tod_ms = if reference_tod_ms >= 0 {
            reference_tod_ms
        } else {
            -1
        };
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
    fn local_offset_converts_between_frames() {
        let utc = LocalOffset::utc();
        let cst = LocalOffset::fixed(480);
        // 2026-09-17 20:00 UTC+8 = 12:00Z
        let epoch = 1_789_603_200_000 + 12 * 3_600_000;
        assert_eq!(utc.to_wall(epoch), epoch);
        assert_eq!(cst.to_wall(epoch), 1_789_603_200_000 + 20 * 3_600_000);
        assert_eq!(cst.from_wall(cst.to_wall(epoch)), epoch);
        assert_eq!(cst.anchor_to_wall(0), 0, "0 = 锚点不可用，原样保留");
        // 本地 00:00 = 前一天 16:00Z
        assert_eq!(
            cst.local_day_start_ms(epoch),
            1_789_603_200_000 - 8 * 3_600_000
        );
        assert_eq!(utc.local_day_start_ms(epoch), day_start_ms(epoch));
        // 目录名日期（墙钟帧）→ 本地 00:00 epoch
        let wall = session_day_start_ms("Hearthstone_2026_09_17_20_00_00");
        assert_eq!(cst.from_wall(wall), 1_789_603_200_000 - 8 * 3_600_000);
        assert_eq!(LocalOffset::fixed(-330).offset_ms(0), -330 * 60_000);
    }

    #[test]
    fn anchored_rolls_back_over_midnight() {
        // 锚点 2026-09-18 00:30，行是前一晚 23:50 → 归到 09-17。
        let anchor = 1_789_691_400_000;
        let utc = LocalOffset::utc();
        assert_eq!(
            anchored_log_time_ms(85_800_000, anchor, &utc),
            Some(1_789_689_000_000)
        );
        assert_eq!(anchored_log_time_ms(85_800_000, 0, &utc), None);
    }

    /// A1-09：折日走注入的本地时区。UTC+8 下锚点 2026-09-18 00:30（本地）=
    /// 09-17 16:30Z，行 23:50 是本地前一晚 → 09-17 23:50 本地 = 09-17 15:50Z。
    /// 按 UTC 折日会贴到 09-17 23:50Z（晚 8 h）。
    #[test]
    fn anchored_folds_on_the_injected_local_day() {
        let cst = LocalOffset::fixed(480);
        let anchor = 1_789_691_400_000 - 8 * 3_600_000;
        assert_eq!(
            anchored_log_time_ms(85_800_000, anchor, &cst),
            Some(1_789_689_000_000 - 8 * 3_600_000)
        );
    }
}

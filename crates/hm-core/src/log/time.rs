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

/// 一天的毫秒数（本模块、tail 与 Arena 的折日 / 跨日推进共用）。
pub(crate) const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// 时刻回退超过此阈值才判跨日（乱序几分钟不算）。
pub const DAY_ROLLBACK_MS: i64 = 60 * 60 * 1000;
/// 推进结果允许比「现在」超前的容差（时区 / 时钟漂移）。
pub const FUTURE_TOLERANCE_MS: i64 = 60 * 60 * 1000;
/// 锚点刚过午夜时，前一晚 23:xx 的行应归到前一天：单日锚定折叠里落在锚点之后超过它就回卷一天。
pub(crate) const MIDNIGHT_ROLLBACK_WINDOW_MS: i64 = 6 * 60 * 60 * 1000;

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
    /// 午夜偏移与输入时刻可能不同（夏令时切换日），按午夜的墙钟时间换回 epoch。
    /// 午夜恰逢春跳（智利等西半球时区 00:00 直接跳到 01:00）时本地没有 00:00：
    /// 当天从跳变那一刻开始，即按跳变前的偏移读到午夜的时刻。
    #[must_use]
    pub fn local_day_start_ms(&self, epoch_ms: i64) -> i64 {
        let midnight = day_start_ms(self.to_wall(epoch_ms));
        let start = self.from_wall(midnight);
        if self.to_wall(start) < midnight {
            midnight - self.offset_ms(start)
        } else {
            start
        }
    }
}

/// 把整行拆成 `(时间段, 正文)`；不是日志行返回 `None`。
///
/// 口径是 TS 的行正则 `/^[DIWE] ([\d:.]+)\s+(.*)$/`（Power / Decks / Arena / LogWatcher 共用），按 JS 语义
/// 改写两处：`\d` 只认 ASCII 数字；`.` 排除 JS 的四个行终止符 `\n` `\r` `\u{2028}` `\u{2029}`。Rust 正则的
/// `.` 只排除 `\n`，**行尾残留的 `\r` 会被它吃掉**——而 TS 靠这一点把「CRLF 没剥干净」的行整条丢掉
/// （`powerLogRealFormat.test.ts`：`\r` 混进解析器会污染标签值），金标照得出这条差异，必须逐字对齐。
/// 本函数是所有日志通道的**闸门**：不匹配的行一律丢弃，下游拿到的正文必然不含 `\r`。
///
/// **手写前缀解析而不跑正则**：冷启动追赶里同一行要被切三遍（预扫 ticks、Decks 交错、解析器分流），
/// 全行正则（两个捕获组 + Unicode 排除类）实测 3.4 µs/行，是追赶 98% CPU 的来源；前缀解析约 0.1 µs/行。
/// 与正则逐位等价由 `split_log_line_matches_the_regex_oracle`（生成的边角行逐条对拍正则）守住：
///
/// - `[DIWE]` + 一个 ASCII 空格；
/// - 时间段 = 其后**最长**的 `[0-9:.]` 串（至少一个字符；正则的贪婪回溯不会给出更短的解）；
/// - 至少一个空白，再**贪婪**吃掉整段空白（`\s` = Unicode `White_Space`，与
///   [`char::is_whitespace`] 同一集合，含 `\r` `\u{2028}` `\u{2029}`）；
/// - 剩余正文不得含 `\n` `\r` `\u{2028}` `\u{2029}`，否则整行拒收。
#[must_use]
pub fn split_log_line(line: &str) -> Option<(&str, &str)> {
    // 纯下标循环、不走迭代器适配器：调试档（工作区代码 opt-level 0）里也要比正则快
    let b = line.as_bytes();
    let n = b.len();
    if n < 4 || !matches!(b[0], b'D' | b'I' | b'W' | b'E') || b[1] != b' ' {
        return None;
    }
    let mut i = 2;
    while i < n && matches!(b[i], b'0'..=b'9' | b':' | b'.') {
        i += 1;
    }
    let time_end = i;
    if time_end == 2 {
        return None;
    }
    while i < n {
        match b[i] {
            // ASCII 里的 White_Space：\t \n \v \f \r 与空格
            b'\t'..=b'\r' | b' ' => i += 1,
            0x80.. => match line[i..].chars().next() {
                Some(c) if c.is_whitespace() => i += c.len_utf8(),
                _ => break,
            },
            _ => break,
        }
    }
    if i == time_end {
        return None;
    }
    // 时间段全是 ASCII，`i` 停在字符边界上
    let rest = &line[i..];
    if has_js_line_break(rest) {
        return None;
    }
    // 借用原始行的切片，热路径上不分配
    Some((&line[2..time_end], rest))
}

/// 串里有没有 JS 正则 `.` 不匹配的行终止符（`\n` `\r` `\u{2028}` `\u{2029}`）。
///
/// `\u{2028}` / `\u{2029}` 的 UTF-8 是 `E2 80 A8` / `E2 80 A9`：按字节找 `\n` `\r` `0xE2`
/// 三个候选（`memchr3`），命中 `0xE2` 再看后两个字节。
fn has_js_line_break(s: &str) -> bool {
    let b = s.as_bytes();
    let mut from = 0;
    while let Some(i) = memchr::memchr3(b'\n', b'\r', 0xE2, &b[from..]) {
        let at = from + i;
        if b[at] != 0xE2 {
            return true;
        }
        if b.get(at + 1) == Some(&0x80) && matches!(b.get(at + 2), Some(0xA8 | 0xA9)) {
            return true;
        }
        from = at + 1;
    }
    false
}

/// 行内时间段拆出的时、分、秒与小数位（口径见 [`parse_time_part`]）。
struct TimeParts<'a> {
    h: i64,
    m: i64,
    s: i64,
    /// 小数点后的数字串（没有小数部分为 `None`；有则至少一位）
    frac: Option<&'a str>,
}

/// 行内时间段只有时分秒（小数秒位数不定，炉石为 7 位 100ns）。手写解析，逐位等价于 TS 的时间段正则
/// `^([0-9]{1,2}):([0-9]{2}):([0-9]{2})(?:\.([0-9]+))?$`（对拍见 `time_part_matches_the_regex_oracle`）。
fn parse_time_part(t: &str) -> Option<TimeParts<'_>> {
    let b = t.as_bytes();
    let n = b.len();
    let digit = |i: usize| -> Option<i64> {
        match b.get(i) {
            Some(d @ b'0'..=b'9') => Some(i64::from(d - b'0')),
            _ => None,
        }
    };
    // 时：1–2 位，紧跟 ':'
    let (h, m_at) = if b.get(1) == Some(&b':') {
        (digit(0)?, 2)
    } else if b.get(2) == Some(&b':') {
        (digit(0)? * 10 + digit(1)?, 3)
    } else {
        return None;
    };
    let m = digit(m_at)? * 10 + digit(m_at + 1)?;
    if b.get(m_at + 2) != Some(&b':') {
        return None;
    }
    let s = digit(m_at + 3)? * 10 + digit(m_at + 4)?;
    let tail_at = m_at + 5;
    let frac = if tail_at == n {
        None
    } else {
        if b[tail_at] != b'.' || tail_at + 1 == n {
            return None;
        }
        let mut i = tail_at + 1;
        while i < n {
            if !b[i].is_ascii_digit() {
                return None;
            }
            i += 1;
        }
        Some(&t[tail_at + 1..])
    };
    Some(TimeParts { h, m, s, frac })
}

/// 行内时间 → 日内毫秒；无法解析返回 `None`。
///
/// 小数秒沿用 TS 的 `Number('0.' + frac) * 1000` 再 `Math.floor`：两边都是 f64，
/// `.9999999` 一致地落到 999 而不是进位成 1000（金标向量里有这一条）。
#[must_use]
pub fn log_time_of_day_ms(time_part: Option<&str>) -> Option<i64> {
    let TimeParts { h, m, s, frac } = parse_time_part(time_part.unwrap_or(""))?;
    let millis = fraction_millis(frac);
    Some(((h * 60 + m) * 60 + s) * 1000 + millis)
}

/// `Number('0.<frac>') * 1000` 后取下整。`frac` 缺省按 `'0'`（= 0 毫秒）。
fn fraction_millis(frac: Option<&str>) -> i64 {
    let text = format!("0.{}", frac.unwrap_or("0"));
    let value: f64 = text.parse().unwrap_or(0.0);
    (value * 1000.0).floor() as i64
}

/// 整行 → 日内毫秒（时间段由 [`split_log_line`] 剥出）；无时间返回 `None`。
#[must_use]
pub fn line_time_of_day_ms(line: &str) -> Option<i64> {
    log_time_of_day_ms(split_log_line(line).map(|(time, _)| time))
}

/// 整行 → 日内 100ns ticks（LogWatcher 的归并排序口径）；无时间返回 `None`。
#[must_use]
pub fn log_time_ticks(line: &str) -> Option<i64> {
    let (time_part, _) = split_log_line(line)?;
    let TimeParts { h, m, s, frac } = parse_time_part(time_part)?;
    // TS：`Number(frac.slice(0, 7).padEnd(7, '0'))`。缺省小数位按 0 补足到 7 位。
    // 小数位全是 ASCII 数字（`parse_time_part` 已校验），按位累加，不再拼串再 parse。
    let raw = frac.unwrap_or("").as_bytes();
    let mut fraction = 0_i64;
    for i in 0..7 {
        fraction = fraction * 10 + raw.get(i).map_or(0, |d| i64::from(d - b'0'));
    }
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
    let mut wall = day_start_ms(tz.to_wall(anchor_ms)) + tod_ms;
    if tz.from_wall(wall) > anchor_ms + MIDNIGHT_ROLLBACK_WINDOW_MS {
        wall -= DAY_MS;
    }
    Some(tz.from_wall(wall))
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
/// 说明回退是乱序而非跨日，拒绝推进。单调水位保证**同一局内**事件不回退（开局早于结算）；
/// 新的一局由调用方 [`LogDayCursor::begin_game`] 放掉上一局的水位（IR-A-01）。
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

    /// 新的一局开局（IR-A-01）：单调水位只在同一局内生效，开局时放掉上一局的结束时刻。
    ///
    /// 相邻两局跨了一天、但后一局开局时刻比前一局结束时刻早不到 [`DAY_ROLLBACK_MS`] 时，游标判不出
    /// 跨日（按乱序处理、不进日）；水位若跨局共用，后一局整局被钳到前一局结束时刻，与实时记录差出
    /// 非整日的偏差（几十分钟 / 23 h 40 m），落库的同键 24 h 兜底接不住，每次重启复制一条。放掉水位后
    /// 后一局落在游标当天的真实时刻：与实时要么相同、要么差整日。日期推进的参照（上一行时刻）不动。
    pub fn begin_game(&mut self) {
        self.last_ts = 0;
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

    /// TS 的行正则按 JS 语义改写（`\d` → `[0-9]`；`.` → 排除 JS 的四个行终止符），[`split_log_line`] 的对拍基准。
    static RE_LOG_LINE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^[DIWE] ([0-9:.]+)\s+([^\n\r\x{2028}\x{2029}]*)$").expect("RE_LOG_LINE")
    });

    /// TS 的时间段正则，[`parse_time_part`] 的对拍基准。
    static RE_LOG_TIME_PART: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^([0-9]{1,2}):([0-9]{2}):([0-9]{2})(?:\.([0-9]+))?$")
            .expect("RE_LOG_TIME_PART")
    });

    /// 正则口径的参照实现（手写解析之前的生产代码，逐字保留作对拍基准）。
    fn split_by_regex(line: &str) -> Option<(&str, &str)> {
        let caps = RE_LOG_LINE.captures(line)?;
        Some((caps.get(1)?.as_str(), caps.get(2)?.as_str()))
    }

    fn ticks_by_regex(line: &str) -> Option<i64> {
        let time_part = split_by_regex(line).map(|(time, _)| time).unwrap_or("");
        let caps = RE_LOG_TIME_PART.captures(time_part)?;
        let h: i64 = caps.get(1)?.as_str().parse().ok()?;
        let m: i64 = caps.get(2)?.as_str().parse().ok()?;
        let s: i64 = caps.get(3)?.as_str().parse().ok()?;
        let raw = caps.get(4).map(|g| g.as_str()).unwrap_or("");
        let mut fraction = String::with_capacity(7);
        fraction.push_str(&raw[..raw.len().min(7)]);
        while fraction.len() < 7 {
            fraction.push('0');
        }
        let fraction: i64 = fraction.parse().unwrap_or(0);
        Some((h * 3600 + m * 60 + s) * 10_000_000 + fraction)
    }

    fn tod_by_regex(time_part: Option<&str>) -> Option<i64> {
        let caps = RE_LOG_TIME_PART.captures(time_part.unwrap_or(""))?;
        let h: i64 = caps.get(1)?.as_str().parse().ok()?;
        let m: i64 = caps.get(2)?.as_str().parse().ok()?;
        let s: i64 = caps.get(3)?.as_str().parse().ok()?;
        let millis = fraction_millis(caps.get(4).map(|g| g.as_str()));
        Some(((h * 60 + m) * 60 + s) * 1000 + millis)
    }

    /// 时间段的边角（含正则 `[0-9]{1,2}` 的位数边界、缺 / 多冒号、空小数、非 ASCII 数字）。
    const TIME_PARTS: [&str; 24] = [
        "10:00:00.0000000",
        "9:05:03",
        "23:59:59.9999999",
        "00:00:01.5",
        "1:2:3",
        "9:5:3",
        "123:45:67",
        "12:34",
        "12:34:5",
        "12:34:567",
        "12:34:56.",
        "12:34:56..1",
        "12:34:56.12345678901",
        "::",
        ":00:00",
        "1::00:00",
        ".",
        "",
        "12:34:56.1a",
        "１２:34:56",
        "99:99:99.9",
        "0:00:00",
        "12:3a:56",
        "12:34:56:78",
    ];

    /// 生成的边角行：级别 × 时间段 × 分隔空白 × 正文（含 `\r` / `\u{2028}` / 形似的 `E2 80 xx`）。
    fn edge_lines() -> Vec<String> {
        let levels = ["D", "I", "W", "E", "X", "d", ""];
        let seps = [" ", "", "\t", "  "];
        let gaps = [
            " ",
            "  ",
            "",
            "\t",
            "\u{3000}",
            "\u{a0}",
            "\u{85}",
            "\u{feff}",
            "\r",
            "\u{2028}",
            " \u{2029} ",
        ];
        let bodies = [
            "GameState.DebugPrintPower() - CREATE_GAME",
            "",
            "x\r",
            "a\u{2028}b",
            "tail\u{2029}",
            "中文 ♥",
            "\u{2027}\u{20ac}\u{e2}",
            "trailing   ",
            "PowerTaskList.DebugPrintPower() -     tag=ZONE value=PLAY",
            "\r\n",
        ];
        let mut out = Vec::new();
        for level in levels {
            for sep in seps {
                for time in TIME_PARTS {
                    for gap in gaps {
                        for body in bodies {
                            out.push(format!("{level}{sep}{time}{gap}{body}"));
                        }
                    }
                }
            }
        }
        out.push("\u{feff}D 10:00:00 x".to_string());
        out.push("D".to_string());
        out.push("D ".to_string());
        out.push("D 1".to_string());
        out.push("D 1 ".to_string());
        out
    }

    /// B1-05：手写前缀解析与 [`RE_LOG_LINE`] 逐条等价（任何一处口径漂移都会在这里红）。
    #[test]
    fn split_log_line_matches_the_regex_oracle() {
        let lines = edge_lines();
        assert!(lines.len() > 40_000, "边角覆盖面：{}", lines.len());
        for line in &lines {
            assert_eq!(
                split_log_line(line),
                split_by_regex(line),
                "split_log_line 与正则口径不一致：{line:?}"
            );
            assert_eq!(
                log_time_ticks(line),
                ticks_by_regex(line),
                "log_time_ticks 与正则口径不一致：{line:?}"
            );
            assert_eq!(
                line_time_of_day_ms(line),
                tod_by_regex(split_by_regex(line).map(|(t, _)| t)),
                "line_time_of_day_ms 与正则口径不一致：{line:?}"
            );
        }
    }

    #[test]
    fn time_part_matches_the_regex_oracle() {
        for t in TIME_PARTS {
            assert_eq!(
                log_time_of_day_ms(Some(t)),
                tod_by_regex(Some(t)),
                "时间段 {t:?}"
            );
        }
        assert_eq!(log_time_of_day_ms(None), tod_by_regex(None));
    }

    /// B1-05 计时基准的输入：一半 PowerTaskList 短行、一半带中文实体名的 GameState 长行。
    fn bench_lines() -> Vec<String> {
        (0..4000)
            .map(|i| {
                if i % 2 == 0 {
                    format!(
                        "D 10:{:02}:{:02}.{:07} PowerTaskList.DebugPrintPower() -     tag=ZONE value=PLAY",
                        i % 60,
                        (i / 60) % 60,
                        i
                    )
                } else {
                    format!(
                        "D 10:{:02}:{:02}.{:07} GameState.DebugPrintPower() - TAG_CHANGE Entity=[entityName=中文随从 id={i} zone=PLAY zonePos=1 cardId=CS2_231 player=1] tag=ATK value=3",
                        i % 60,
                        (i / 60) % 60,
                        i
                    )
                }
            })
            .collect()
    }

    /// 基准输入逐行对拍（门禁里只留这一半，IR-A2-11）：手写路径与正则逐字等价。
    #[test]
    fn fast_split_agrees_with_the_regex_on_bench_lines() {
        for l in bench_lines() {
            assert_eq!(log_time_ticks(&l), ticks_by_regex(&l), "{l}");
        }
    }

    /// B1-05 计时回归（相对口径）：同一批真实形态的行，手写路径必须比正则路径快 2 倍以上
    /// （release 实测约 30 倍；调试档工作区代码 opt-level 0、正则库按 `opt-level = 2` 编译，
    /// 2026-09-23 实测约 3 倍）。两边交替测三轮取各自最小值。
    ///
    /// 不进门禁（IR-A2-11）：`cargo test` 默认多线程并行、CI 是 2 核共享 runner，调试档只有
    /// 1.5 倍余量，被抢占时偶发红，与功能无关。按需跑：
    /// `cargo test -p hm-core --lib fast_split_is_several -- --ignored`（最好加 `--release`）。
    #[test]
    #[ignore = "计时基准，门禁并行下会被抢占偶发红（IR-A2-11）；按需 --ignored 跑"]
    fn fast_split_is_several_times_faster_than_the_regex() {
        let lines = bench_lines();
        let run = |f: &dyn Fn(&str) -> Option<i64>| {
            let t = std::time::Instant::now();
            let mut acc = 0_i64;
            for l in &lines {
                acc = acc.wrapping_add(f(l).unwrap_or(0));
            }
            (t.elapsed(), acc)
        };
        let (mut fast, mut slow) = (std::time::Duration::MAX, std::time::Duration::MAX);
        for _ in 0..3 {
            let (d, a) = run(&log_time_ticks);
            let (e, b) = run(&ticks_by_regex);
            assert_eq!(a, b);
            fast = fast.min(d);
            slow = slow.min(e);
        }
        assert!(
            fast * 2 < slow,
            "手写 {fast:?} vs 正则 {slow:?}：快速路径退化（B1-05）"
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
    fn dst_days_use_the_offset_at_each_wall_time() {
        const HOUR: i64 = 3_600_000;
        let spring = civil_day_start_ms(2026, 3, 8);
        let fall = civil_day_start_ms(2026, 11, 1);
        let ny = LocalOffset::from_fn(move |ms| {
            if (spring + 7 * HOUR..fall + 6 * HOUR).contains(&ms) {
                -240
            } else {
                -300
            }
        });
        // 正午已切换时区，但午夜仍沿用切换前的偏移。
        assert_eq!(ny.local_day_start_ms(spring + 16 * HOUR), spring + 5 * HOUR);
        assert_eq!(ny.local_day_start_ms(fall + 17 * HOUR), fall + 4 * HOUR);
        // 一次延迟输入在切换后锚定凌晨日志，不能借用锚点的偏移。
        assert_eq!(
            anchored_log_time_ms(HOUR, spring + 8 * HOUR, &ny),
            Some(spring + 6 * HOUR)
        );
        assert_eq!(
            anchored_log_time_ms(3 * HOUR, spring + 8 * HOUR, &ny),
            Some(spring + 7 * HOUR)
        );
        // 次日凌晨回卷到切换日的 23 点，按墙钟减一天（不是 24h epoch）。
        assert_eq!(
            anchored_log_time_ms(23 * HOUR, fall + DAY_MS + 5 * HOUR, &ny),
            Some(fall + 28 * HOUR)
        );
    }

    /// NET-05：西半球午夜春跳（智利 2026-09-06 00:00 直接跳到 01:00）当天本地没有 00:00，
    /// 本地日从跳变那一刻开始，不是前一天 23:00；午夜回拨日照常按回拨后的偏移。
    #[test]
    fn midnight_spring_forward_day_starts_at_the_jump() {
        const HOUR: i64 = 3_600_000;
        let spring = civil_day_start_ms(2026, 9, 6);
        let fall = civil_day_start_ms(2026, 4, 5);
        let jump = spring + 4 * HOUR;
        let back = fall + 3 * HOUR;
        let santiago = LocalOffset::from_fn(move |ms| {
            if (back..jump).contains(&ms) {
                -240
            } else {
                -180
            }
        });
        assert_eq!(santiago.local_day_start_ms(jump + 8 * HOUR), jump);
        assert_eq!(santiago.local_day_start_ms(jump), jump);
        assert_eq!(
            santiago.local_day_start_ms(jump - 1),
            spring - DAY_MS + 4 * HOUR
        );
        assert_eq!(
            santiago.local_day_start_ms(back + 6 * HOUR),
            fall + 4 * HOUR
        );
        assert_eq!(
            santiago.local_day_start_ms(back - 1),
            fall - DAY_MS + 3 * HOUR
        );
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

//! `archive/electron-ts:src/main/hs/logWatcher.ts` 的**纯算法**部分：跨文件按日志时间归并、反向 / 正向标记扫描、
//! 分块追赶计划、BOM / CRLF / 超长行处理。
//!
//! fs 轮询、目录扫描、fd 生命周期、自适应 tick 留给 `hm-app::watcher`（规格 §3「IO 与算法分离」）。
//! 本模块全部以 `&str` / `&[u8]` / `impl Read + Seek` 为入参，不 `use std::fs`。

use std::borrow::Cow;
use std::io::{self, Read, Seek, SeekFrom};

use super::time::{
    day_start_ms, log_time_ticks, DAY_MS, DAY_ROLLBACK_MS, MIDNIGHT_ROLLBACK_WINDOW_MS,
};

/// 分块读取大小（Power.log 反向扫描 / 行首回溯 / 追赶重放共用）。
pub const CATCHUP_CHUNK: u64 = 64 * 1024;
/// 反向定位的最大窗口；更老上下文按「不可信 catchup」保守处理。
pub const MAX_REVERSE_SCAN_BYTES: u64 = 64 * 1024 * 1024;
/// 一次追赶最多补记的对局数（L1）。窗口内 CREATE_GAME 更多时丢弃最早的若干局：
/// 重放窗口必须有界，而最近的对局对用户最有价值。
pub const MAX_CATCHUP_CREATE_GAMES: usize = 200;
/// 防止损坏 / 稀疏文件中无换行的超长「行」让流式缓存无界增长（UTF-16 码元数，与 TS 同口径）。
pub const MAX_CATCHUP_LINE_CHARS: usize = 1024 * 1024;
/// Decks/LoadingScreen/Arena 整读上限；超限只追赶尾部（与 Power.log 64 MB 反扫同哲学）。
pub const MAX_WHOLE_CATCHUP_BYTES: u64 = 8 * 1024 * 1024;
/// 单个日志文件的追赶失败预算。
pub const CATCHUP_MAX_FAILURES: u32 = 5;
pub const CATCHUP_FAIL_BUDGET_MS: i64 = 8000;

/// 对局开始标记。
pub const CREATE_GAME_MARK: &str = "GameState.DebugPrintPower() - CREATE_GAME";
/// 重连恢复锚点：`GameEntity` 定义行只出现在每局实体快照头部（无 CREATE_GAME 的续写日志）。
pub const GAME_ENTITY_MARK: &str = "GameEntity EntityID=";
/// GameState 路径的 Power 行前缀（解析器不在对局中时只认这一路）。
pub const GAMESTATE_POWER_MARK: &str = "GameState.DebugPrintPower()";
/// 观战标记（独立行，无 GameState 前缀；见 [`super::power`] 的观战识别）。
///
/// 按 HearthSim hslog 的 token 表（B1-02）：`Begin Spectating 1st/2nd player` 与
/// `Start Spectator Game` 进入观战；`End Spectator Mode` 退出；`End Spectator Game`
/// 只表示**单局**结束（连看同一好友的下一局前还会再打 `Start Spectator Game`），
/// 不清会话级观战标志，所以不在标记表里。
pub const SPECTATE_BEGIN_MARK: &str = "==== Begin Spectat";
pub const SPECTATE_START_MARK: &str = "==== Start Spectator";
pub const SPECTATE_END_MARK: &str = "==== End Spectator Mode";
/// 冷启动反扫观战状态时认的全部标记（最近的一个决定追赶起点处的观战状态）。
pub const SPECTATE_MARKS: [&str; 3] = [SPECTATE_BEGIN_MARK, SPECTATE_START_MARK, SPECTATE_END_MARK];

/// [`DAY_MS`] 的 ticks 口径（100 ns）。
const DAY_TICKS: i64 = DAY_MS * 10_000;
/// [`DAY_ROLLBACK_MS`] 的 ticks 口径。
const DAY_ROLLBACK_TICKS: i64 = DAY_ROLLBACK_MS * 10_000;

/// 分块读取失败。
#[derive(Debug, thiserror::Error)]
pub enum TailError {
    #[error("读日志分块失败：{0}")]
    Io(#[from] io::Error),
}

/* ------------------------------------------------------------ 文本层 */

/// 解码出口统一剥 BOM：Power.log 首行否则会被行首锚定的正则丢掉（L-13）。
#[must_use]
pub fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// 超限整读从尾部窗口开始（行首对齐见 [`whole_catchup_line_start`]）。
#[must_use]
fn whole_catchup_start(size: u64, max_bytes: u64) -> u64 {
    if size == 0 || size <= max_bytes {
        return 0;
    }
    size - max_bytes
}

/// JS `string.length`（UTF-16 码元数）。阈值是按码元数定的，中文与字节数差 3 倍。
fn utf16_len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// 整段文本一次切行，与增量 Tail 同口径：丢空行、NUL、超长行（按 UTF-16 码元）。
///
/// 只给测试把整段日志切成行（hm-data / hm-app 的用例经 `test-support` 用到）；
/// 生产的冷启动追赶与增量 tail 都走 [`CatchupLineSplitter`]。
#[cfg(any(test, feature = "test-support"))]
#[must_use]
pub fn split_catchup_log_lines(text: &str, max_chars: usize) -> Vec<String> {
    let mut out = Vec::new();
    for raw in strip_bom(text).split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if line.is_empty() || line.contains('\0') || utf16_len(line) > max_chars {
            continue;
        }
        out.push(line.to_owned());
    }
    out
}

/// `AppState.hs.logIngestError` 的合成：LogWatcher 追赶降级文案 + powerLog 本局解析异常摘要。
#[must_use]
pub fn log_ingest_error_text(
    watcher_error: Option<&str>,
    parse_errors: Option<&super::power::ParseErrorReport>,
) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    if let Some(w) = watcher_error {
        parts.push(w.to_owned());
    }
    if let Some(p) = parse_errors {
        let last: String = p.last.chars().take(120).collect();
        parts.push(format!(
            "Power.log: {} parse errors this game ({last})",
            p.count
        ));
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("; "))
    }
}

/// 进入 GAMEPLAY 后多久还一个 Power 事件都没有就告警（B1-13）。
pub const POWER_SILENCE_ALERT_MS: i64 = 60_000;
/// 同期至少读到多少行 Power 日志才算「有行无事件」：文件根本没在写是另一类问题
/// （log.config / 读失败，各有自己的告警），不在这里报。
pub const POWER_SILENCE_MIN_LINES: u64 = 50;

/// 「GAMEPLAY 中 Power 有行无事件」监视（B1-13 的第二个信号）。
///
/// 客户端改版把行前缀整个改掉时，结构前缀计数（`PowerLogParser` 的无法识别行）也数不到——
/// 行进了解析器却一条都认不出。LoadingScreen 说在对局里、Power.log 在涨、解析器零事件
/// 持续 [`POWER_SILENCE_ALERT_MS`]，就是「记牌器不动了」。时间一律由调用方传入。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PowerSilenceMonitor {
    gameplay_since: Option<i64>,
    lines: u64,
    events: u64,
}

impl PowerSilenceMonitor {
    /// 场景变化（LoadingScreen）。进入 GAMEPLAY 开始计时，离开即清零。
    pub fn on_scene(&mut self, scene: Option<&str>, now: i64) {
        if scene == Some("GAMEPLAY") {
            if self.gameplay_since.is_none() {
                *self = Self {
                    gameplay_since: Some(now),
                    ..Self::default()
                };
            }
        } else {
            *self = Self::default();
        }
    }

    /// 一批 Power 行过完解析器：行数与产出的事件数。
    pub fn on_power(&mut self, lines: usize, events: usize) {
        if self.gameplay_since.is_some() {
            self.lines = self.lines.saturating_add(lines as u64);
            self.events = self.events.saturating_add(events as u64);
        }
    }

    /// 需要告警时返回同期读到的行数。
    #[must_use]
    pub fn alert(&self, now: i64) -> Option<u64> {
        let since = self.gameplay_since?;
        (now - since >= POWER_SILENCE_ALERT_MS
            && self.events == 0
            && self.lines >= POWER_SILENCE_MIN_LINES)
            .then_some(self.lines)
    }
}

/// [`PowerSilenceMonitor::alert`] 的文案（与 [`log_ingest_error_text`] 同为英文诊断串，
/// 状态页 / 悬浮层各自套本地化外壳）。
#[must_use]
pub fn power_silence_text(lines: u64) -> String {
    format!("Power.log: {lines} lines in GAMEPLAY produced no events (log format changed?)")
}

/* ------------------------------------------------------------ 时间归并 */

/// 日内 ticks + 锚点 → 绝对毫秒（可含小数：ticks 是 100ns）。
#[must_use]
pub fn anchored_ticks(ticks: Option<i64>, anchor_ms: i64) -> Option<f64> {
    let ticks = ticks?;
    if anchor_ms <= 0 {
        return None;
    }
    let mut value = day_start_ms(anchor_ms) as f64 + ticks as f64 / 10_000.0;
    if value > (anchor_ms + MIDNIGHT_ROLLBACK_WINDOW_MS) as f64 {
        value -= DAY_MS as f64;
    }
    Some(value)
}

/// 完整日志按文件内顺序展开日期；无时间行继承邻行，跨多日时不全部挤到 mtime 当天。
#[must_use]
pub fn unfolded_anchored_log_times(lines: &[String], anchor_ms: i64) -> Vec<Option<f64>> {
    let mut ticks: Vec<Option<i64>> = lines.iter().map(|l| log_time_ticks(l)).collect();
    let mut previous: Option<i64> = None;
    for t in &mut ticks {
        if t.is_none() && previous.is_some() {
            *t = previous;
        } else if t.is_some() {
            previous = *t;
        }
    }
    let mut next: Option<i64> = None;
    for t in ticks.iter_mut().rev() {
        if t.is_none() && next.is_some() {
            *t = next;
        } else if t.is_some() {
            next = *t;
        }
    }
    let mut out: Vec<Option<f64>> = vec![None; ticks.len()];
    let mut next_absolute: Option<f64> = None;
    for i in (0..ticks.len()).rev() {
        let Some(tick) = ticks[i] else { continue };
        let Some(na) = next_absolute else {
            next_absolute = anchored_ticks(Some(tick), anchor_ms);
            out[i] = next_absolute;
            continue;
        };
        let mut value = day_start_ms(na.floor() as i64) as f64 + tick as f64 / 10_000.0;
        while value > na {
            value -= DAY_MS as f64;
        }
        out[i] = Some(value);
        next_absolute = Some(value);
    }
    out
}

/// 归并出的一批同源行（TS 的 `{ kind, lines }`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineBatch {
    pub kind: LogKind,
    pub lines: Vec<String>,
}

/// 行的来源通道（TS 的 `'power-lines' | 'loading-lines' | 'decks-lines'`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogKind {
    Power,
    Loading,
    Decks,
}

fn same_time_priority(kind: LogKind, line: &str) -> i32 {
    if kind == LogKind::Loading {
        if let Some(caps) = RE_LOADING_TRANSITION.captures(line) {
            let prev = caps.get(1).map_or("", |m| m.as_str());
            let curr = caps.get(2).map_or("", |m| m.as_str());
            if prev == "GAMEPLAY" && curr != "GAMEPLAY" {
                return 20;
            }
            if curr == "GAMEPLAY" && prev != "GAMEPLAY" {
                return 30;
            }
        }
        return 25;
    }
    if line.contains("tag=STATE value=COMPLETE") {
        return 10;
    }
    if line.contains("CREATE_GAME") {
        return 40;
    }
    15
}

static RE_LOADING_TRANSITION: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(
            r"LoadingScreen\.OnSceneLoaded\(\)\s+-\s+prevMode=([0-9A-Za-z_]+)\s+currMode=([0-9A-Za-z_]+)",
        )
        .expect("RE_LOADING_TRANSITION")
});

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TimeSource {
    Raw,
    Previous,
    Next,
    None,
}

#[derive(Debug, Clone)]
struct TimedLine {
    kind: LogKind,
    line: String,
    /// 行自身的时间；`None` 表示 ticks 仅由同文件邻行回填。
    raw_ticks: Option<i64>,
    ticks: Option<i64>,
    time_source: TimeSource,
    absolute_ms: Option<f64>,
}

/// 无时间戳的续行继承同文件邻近时间，并保留继承方向供跨文件排序。
fn timed_lines(kind: LogKind, lines: &[String], anchor_ms: i64) -> Vec<TimedLine> {
    let mut out: Vec<TimedLine> = lines
        .iter()
        .map(|line| {
            let raw_ticks = log_time_ticks(line);
            TimedLine {
                kind,
                line: line.clone(),
                raw_ticks,
                ticks: raw_ticks,
                time_source: if raw_ticks.is_none() {
                    TimeSource::None
                } else {
                    TimeSource::Raw
                },
                absolute_ms: None,
            }
        })
        .collect();
    let mut previous: Option<i64> = None;
    for item in &mut out {
        if item.ticks.is_none() && previous.is_some() {
            item.ticks = previous;
            item.time_source = TimeSource::Previous;
        } else {
            previous = item.ticks;
        }
    }
    let mut next: Option<i64> = None;
    for item in out.iter_mut().rev() {
        if item.ticks.is_none() && next.is_some() {
            item.ticks = next;
            item.time_source = TimeSource::Next;
        } else {
            next = item.ticks;
        }
    }
    for item in &mut out {
        item.absolute_ms = anchored_ticks(item.ticks, anchor_ms);
    }
    out
}

/// Power/Loading 来自独立文件；同一 poll 必须按日志时间稳定交错，避免旧离场清掉新局。
///
/// TS：`mergePowerLoadingLines`。
#[must_use]
pub fn merge_lines_by_time(
    power_lines: &[String],
    loading_lines: &[String],
    power_anchor_ms: i64,
    loading_anchor_ms: i64,
) -> Vec<LineBatch> {
    if power_lines.is_empty() {
        return if loading_lines.is_empty() {
            Vec::new()
        } else {
            vec![LineBatch {
                kind: LogKind::Loading,
                lines: loading_lines.to_vec(),
            }]
        };
    }
    if loading_lines.is_empty() {
        return vec![LineBatch {
            kind: LogKind::Power,
            lines: power_lines.to_vec(),
        }];
    }
    let use_absolute = power_anchor_ms > 0 && loading_anchor_ms > 0;
    let power = timed_lines(
        LogKind::Power,
        power_lines,
        if use_absolute { power_anchor_ms } else { 0 },
    );
    let loading = timed_lines(
        LogKind::Loading,
        loading_lines,
        if use_absolute { loading_anchor_ms } else { 0 },
    );
    let mut stream_wrap = false;
    for group in [&power, &loading] {
        let mut previous_raw: Option<i64> = None;
        for item in group {
            let Some(raw) = item.raw_ticks else { continue };
            if let Some(prev) = previous_raw {
                if prev > DAY_TICKS * 3 / 4 && raw < DAY_TICKS / 4 {
                    stream_wrap = true;
                }
            }
            previous_raw = Some(raw);
        }
    }
    // 没有文件日期锚点时只信同一文件内实际观察到的深夜→凌晨回绕；
    // 事件类型优先级只能打破同刻平局，不能用于猜日期。
    let crosses_midnight = !use_absolute && stream_wrap;
    let ordered_ticks = |ticks: Option<i64>| -> f64 {
        match ticks {
            None => f64::INFINITY,
            Some(t) => {
                if crosses_midnight && t < DAY_TICKS / 2 {
                    (t + DAY_TICKS) as f64
                } else {
                    t as f64
                }
            }
        }
    };
    let mut items: Vec<&TimedLine> = Vec::with_capacity(power.len() + loading.len());
    let (mut pi, mut li) = (0usize, 0usize);
    while pi < power.len() || li < loading.len() {
        let p = power.get(pi);
        let l = loading.get(li);
        let (Some(p), Some(l)) = (p, l) else {
            if let Some(p) = p {
                items.push(p);
                pi += 1;
            } else if let Some(l) = l {
                items.push(l);
                li += 1;
            }
            continue;
        };
        let raw_p_order = if use_absolute {
            p.absolute_ms
        } else {
            Some(ordered_ticks(p.ticks))
        };
        let raw_l_order = if use_absolute {
            l.absolute_ms
        } else {
            Some(ordered_ticks(l.ticks))
        };
        // 仅「前缀无时间、向后继承」或整批无锚点的行借用对侧当前时间；
        // 已从前行继承的续行必须保留同文件顺序。
        let p_order = if matches!(p.time_source, TimeSource::Next | TimeSource::None) {
            raw_l_order
        } else {
            raw_p_order
        };
        let l_order = if matches!(l.time_source, TimeSource::Next | TimeSource::None) {
            raw_p_order
        } else {
            raw_l_order
        };
        let p_value = p_order.unwrap_or(f64::INFINITY);
        let l_value = l_order.unwrap_or(f64::INFINITY);
        let diff = p_value - l_value;
        // JS：`pValue - lValue || 优先级差`。`0` 与 `NaN`（两侧同为 ±Infinity）都落到优先级。
        let cmp = if diff == 0.0 || diff.is_nan() {
            f64::from(same_time_priority(p.kind, &p.line) - same_time_priority(l.kind, &l.line))
        } else {
            diff
        };
        if cmp <= 0.0 {
            items.push(p);
            pi += 1;
        } else {
            items.push(l);
            li += 1;
        }
    }
    let mut batches: Vec<LineBatch> = Vec::new();
    for item in items {
        match batches.last_mut() {
            Some(last) if last.kind == item.kind => last.lines.push(item.line.clone()),
            _ => batches.push(LineBatch {
                kind: item.kind,
                lines: vec![item.line.clone()],
            }),
        }
    }
    batches
}

/// Decks 行是否应在该事件时刻之前发出。
/// 与 catchup 交错同口径：无时间的事件不提前带时间的 Decks；同时刻 Decks 在前。
#[must_use]
pub fn deck_line_due_at(deck_at: Option<f64>, event_at: Option<f64>) -> bool {
    match event_at {
        None => deck_at.is_none(),
        Some(at) => deck_at.is_none_or(|d| d <= at),
    }
}

/// 把 Decks 行按日志时间插入 Power/Loading 批次（实时 tick 与 catchup 共用）。
/// 无 Decks 时原样返回；无 Power/Loading 时整批 Decks 一次发出。
#[must_use]
pub fn interleave_decks_into_batches(
    batches: &[LineBatch],
    decks_lines: &[String],
    decks_anchor_ms: i64,
    power_anchor_ms: i64,
    loading_anchor_ms: i64,
) -> Vec<LineBatch> {
    if decks_lines.is_empty() {
        return batches.to_vec();
    }
    if batches.is_empty() {
        return vec![LineBatch {
            kind: LogKind::Decks,
            lines: decks_lines.to_vec(),
        }];
    }
    let deck_times = unfolded_anchored_log_times(decks_lines, decks_anchor_ms);
    let mut deck_index = 0usize;
    let mut out: Vec<LineBatch> = Vec::new();

    fn push(out: &mut Vec<LineBatch>, kind: LogKind, lines: &[String]) {
        if lines.is_empty() {
            return;
        }
        match out.last_mut() {
            Some(last) if last.kind == kind => last.lines.extend_from_slice(lines),
            _ => out.push(LineBatch {
                kind,
                lines: lines.to_vec(),
            }),
        }
    }

    for batch in batches {
        let anchor = if batch.kind == LogKind::Loading {
            loading_anchor_ms
        } else {
            power_anchor_ms
        };
        let mut pending: Vec<String> = Vec::new();
        for line in &batch.lines {
            // Decks 已发完就不再逐行算时间（正则 + 两个 Date 是 catchup 主线程的大头，L-06）
            if deck_index < decks_lines.len() {
                let at = anchored_ticks(log_time_ticks(line), anchor);
                if deck_line_due_at(deck_times[deck_index], at) {
                    push(&mut out, batch.kind, &pending);
                    pending.clear();
                    let mut due: Vec<String> = Vec::new();
                    while deck_index < decks_lines.len()
                        && deck_line_due_at(deck_times[deck_index], at)
                    {
                        due.push(decks_lines[deck_index].clone());
                        deck_index += 1;
                    }
                    push(&mut out, LogKind::Decks, &due);
                }
            }
            pending.push(line.clone());
        }
        push(&mut out, batch.kind, &pending);
    }
    if deck_index < decks_lines.len() {
        let rest: Vec<String> = decks_lines[deck_index..].to_vec();
        push(&mut out, LogKind::Decks, &rest);
    }
    out
}

/* ------------------------------------------------------------ 追赶期 Decks 交错 */

/// 冷启动追赶时把存量 Decks 行按日志时间插进 Power 回放（TS `streamCatchupPower` 的内层）。
///
/// 逐块喂 Power 行（[`CatchupDeckInterleave::interleave`]），返回插好 Decks 的批次；
/// Decks 全部发完后不再逐行算时间（L-06）。
///
/// 锚点（`*_anchor_ms`）必须已换进**墙钟帧**（`LocalOffset::anchor_to_wall`）：
/// 行内时刻是本地时间，拿 epoch 锚折日在非 UTC 时区会整体错位（CR-03）。
#[derive(Debug, Clone)]
pub struct CatchupDeckInterleave {
    decks: Vec<String>,
    times: Vec<Option<f64>>,
    index: usize,
    power: PowerClock,
}

/// Power 行的绝对时刻来源。
#[derive(Debug, Clone)]
enum PowerClock {
    /// 未预扫：锚点所在日单次午夜回卷（只对 ≤18 h 的会话成立）。
    Anchored(i64),
    /// 预扫过回退次数：与 Decks 同一套前向展开（CR-03）。
    Forward(ForwardDayUnfold),
}

impl CatchupDeckInterleave {
    /// `power_scan`：回放区间内 Power 行的日内时刻回退统计（[`TickRollbackCounter`]）；
    /// `None` = 未预扫。
    #[must_use]
    pub fn new(
        decks: Vec<String>,
        decks_anchor_ms: i64,
        power_anchor_ms: i64,
        power_scan: Option<&TickRollbackCounter>,
    ) -> Self {
        // Decks 与 Power 同一套「文件尾锚定 + 前向展开」（CR-03）
        let times = unfolded_forward_log_times(&decks, decks_anchor_ms);
        let power = match power_scan.and_then(|c| c.start_day_ms(power_anchor_ms)) {
            Some(day) => PowerClock::Forward(ForwardDayUnfold::new(day)),
            None => PowerClock::Anchored(power_anchor_ms),
        };
        Self {
            decks,
            times,
            index: 0,
            power,
        }
    }

    /// 还有没发出的 Decks 行。
    #[must_use]
    pub fn has_pending(&self) -> bool {
        self.index < self.decks.len()
    }

    /// 一块 Power 行 → 插好 Decks 的批次（按到期先后）。
    pub fn interleave(&mut self, lines: Vec<String>) -> Vec<LineBatch> {
        let mut out: Vec<LineBatch> = Vec::new();
        let mut pending_power: Vec<String> = Vec::new();
        for line in lines {
            if self.has_pending() {
                let ticks = log_time_ticks(&line);
                let event_at = match &mut self.power {
                    PowerClock::Anchored(anchor) => anchored_ticks(ticks, *anchor),
                    PowerClock::Forward(unfold) => unfold.resolve(ticks),
                };
                let mut due: Vec<String> = Vec::new();
                while self.has_pending() && deck_line_due_at(self.times[self.index], event_at) {
                    due.push(self.decks[self.index].clone());
                    self.index += 1;
                }
                if !due.is_empty() {
                    if !pending_power.is_empty() {
                        out.push(LineBatch {
                            kind: LogKind::Power,
                            lines: std::mem::take(&mut pending_power),
                        });
                    }
                    out.push(LineBatch {
                        kind: LogKind::Decks,
                        lines: due,
                    });
                }
            }
            pending_power.push(line);
        }
        if !pending_power.is_empty() {
            out.push(LineBatch {
                kind: LogKind::Power,
                lines: pending_power,
            });
        }
        out
    }

    /// 取走剩余未发的 Decks 行（回放收尾一次补发）。
    pub fn take_rest(&mut self) -> Vec<String> {
        let rest = self.decks[self.index..].to_vec();
        self.index = self.decks.len();
        rest
    }

    /// 全部 Decks 行（含已发出的）：回放失败重试时整份放回（CR-07）。
    #[must_use]
    pub fn into_decks(self) -> Vec<String> {
        self.decks
    }
}

/// 一串日志行的「日内时刻回退 > 1 h」次数与末行时刻（CR-03）。
///
/// 判据与 [`super::time::LogDayCursor`]、竞技场的 `scan_catchup_day_rollbacks` 相同：
/// 回退超过 [`super::time::DAY_ROLLBACK_MS`] 才算跨日（PowerTaskList 落后 GameState 几秒不算）。
/// 预扫一遍回放区间，就能把文件尾（mtime）锚死到最后一行，再**前向**展开整段。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TickRollbackCounter {
    rollbacks: i64,
    first: Option<i64>,
    last: Option<i64>,
}

impl TickRollbackCounter {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 喂一行的日内 ticks（无时间的行传 `None`，不参与判定）。
    pub fn push(&mut self, ticks: Option<i64>) {
        let Some(t) = ticks else { return };
        if self.first.is_none() {
            self.first = Some(t);
        }
        if let Some(prev) = self.last {
            if prev - t > DAY_ROLLBACK_TICKS {
                self.rollbacks += 1;
            }
        }
        self.last = Some(t);
    }

    /// 以文件尾锚（墙钟帧 mtime）反推首行所在日的 00:00；没有带时间的行或锚不可用返回 `None`。
    #[must_use]
    pub fn start_day_ms(&self, anchor_ms: i64) -> Option<i64> {
        let last_at = anchored_ticks(self.last, anchor_ms)?;
        Some(day_start_ms(last_at.floor() as i64) - self.rollbacks * DAY_MS)
    }

    /// 交给 Tracker 的追赶起始日（B1-08 / A1-01 ②）：`anchor_ms` 是**墙钟帧**的 mtime。
    #[must_use]
    pub fn day_hint(&self, anchor_ms: i64) -> Option<super::time::CatchupDayHint> {
        let day_ms = self.start_day_ms(anchor_ms)?;
        let first = self.first?;
        Some(super::time::CatchupDayHint {
            day_ms,
            first_tod_ms: first / 10_000,
        })
    }
}

/// 前向日期展开（CR-03）：从 `start_day_ms` 起，日内时刻回退 > 1 h 即进一天。
/// 无时间的行继承上一行的绝对时刻。
#[derive(Debug, Clone)]
pub struct ForwardDayUnfold {
    day_ms: i64,
    last_ticks: Option<i64>,
    last_value: Option<f64>,
}

impl ForwardDayUnfold {
    #[must_use]
    pub fn new(start_day_ms: i64) -> Self {
        Self {
            day_ms: start_day_ms,
            last_ticks: None,
            last_value: None,
        }
    }

    /// 日内 ticks → 绝对毫秒（墙钟帧）。
    pub fn resolve(&mut self, ticks: Option<i64>) -> Option<f64> {
        let Some(t) = ticks else {
            return self.last_value;
        };
        if let Some(prev) = self.last_ticks {
            if prev - t > DAY_ROLLBACK_TICKS {
                self.day_ms += DAY_MS;
            }
        }
        self.last_ticks = Some(t);
        let value = self.day_ms as f64 + t as f64 / 10_000.0;
        self.last_value = Some(value);
        Some(value)
    }
}

/// 整段日志行的前向展开：先数回退、以文件尾锚定首日，再逐行前向推进（与 Power 回放同一套）。
/// 锚不可用时退回 [`unfolded_anchored_log_times`]。
#[must_use]
pub fn unfolded_forward_log_times(lines: &[String], anchor_ms: i64) -> Vec<Option<f64>> {
    let ticks: Vec<Option<i64>> = lines.iter().map(|l| log_time_ticks(l)).collect();
    let mut counter = TickRollbackCounter::new();
    for t in &ticks {
        counter.push(*t);
    }
    let Some(start) = counter.start_day_ms(anchor_ms) else {
        return unfolded_anchored_log_times(lines, anchor_ms);
    };
    let mut unfold = ForwardDayUnfold::new(start);
    let mut out: Vec<Option<f64>> = ticks.iter().map(|t| unfold.resolve(*t)).collect();
    // 开头无时间的行向后继承（与 unfolded_anchored_log_times 同口径）
    let first = out.iter().find_map(|v| *v);
    for v in &mut out {
        if v.is_some() {
            break;
        }
        *v = first;
    }
    out
}

/* ------------------------------------------------------------ 字节扫描 */

/// 读取 `[start, end)` 字节区间（`end` 之后的新写入不会被读到）。返回可能短于请求长度。
fn read_range<R: Read + Seek>(reader: &mut R, start: u64, end: u64) -> Result<Vec<u8>, TailError> {
    let len = end.saturating_sub(start);
    let len = usize::try_from(len).unwrap_or(usize::MAX);
    let mut buf = vec![0u8; len];
    reader.seek(SeekFrom::Start(start))?;
    let mut off = 0usize;
    while off < len {
        let n = reader.read(&mut buf[off..])?;
        if n == 0 {
            break;
        }
        off += n;
    }
    buf.truncate(off);
    Ok(buf)
}

/// `needle` 在 `haystack` 里最后一次出现的位置（B1-05：`memchr::memmem`，
/// 原先逐字节比较；空 `needle` 仍按「找不到」处理，与旧口径一致）。
fn last_index_of(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    match needle {
        [] => None,
        [b] => memchr::memrchr(*b, haystack),
        _ => memchr::memmem::rfind(haystack, needle),
    }
}

/// `needle` 在 `haystack[from..]` 里第一次出现的位置（返回的是 `haystack` 上的绝对下标）。
fn index_of(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || from >= haystack.len() {
        return None;
    }
    let tail = &haystack[from..];
    match needle {
        [b] => memchr::memchr(*b, tail),
        _ => memchr::memmem::find(tail, needle),
    }
    .map(|i| from + i)
}

/// 从文件末尾向前分块扫描 marker（ASCII），返回其最后一次出现的字节偏移；不存在返回 `None`。
///
/// 相邻窗口重叠 `marker.len()-1` 字节，覆盖跨块边界的匹配，同时保证单次读取不超过分块上限。
/// `min_pos` 限定扫描下界（含），用于给回溯扫描设上限，避免超大文件全量反扫。
pub fn scan_last_marker<R: Read + Seek>(
    reader: &mut R,
    size: u64,
    marker: &str,
    min_pos: u64,
) -> Result<Option<u64>, TailError> {
    let mark = marker.as_bytes();
    if size.saturating_sub(min_pos) < mark.len() as u64 {
        return Ok(None);
    }
    let overlap = (mark.len() - 1) as u64;
    let mut end = size;
    while end > min_pos {
        let start = min_pos.max(end.saturating_sub(CATCHUP_CHUNK));
        let buf = read_range(reader, start, end)?;
        if let Some(idx) = last_index_of(&buf, mark) {
            return Ok(Some(start + idx as u64));
        }
        if start == min_pos {
            break;
        }
        end = start + overlap;
    }
    Ok(None)
}

/// 正向分块扫描窗口内**全部** marker 偏移：应用启动前同会话已打完的对局
/// 也要补记，因此追赶起点取窗口内最早的一局而不是最后一局。
/// 超过 `max_games` 时丢弃最早的若干局，保证重放窗口有界。
///
/// 每扫完一块回调一次「这一块新推进的字节数」：各块之和 = `size - min_pos`（窗口重叠的那几个
/// 字节不重复计）。宿主据此逐块推进扫描进度、在块间让出，64 MiB 窗口的定位不是一段不可见、
/// 不可让出的整块。
pub fn scan_marker_offsets_with<R: Read + Seek>(
    reader: &mut R,
    size: u64,
    marker: &str,
    min_pos: u64,
    max_games: usize,
    on_chunk: &mut dyn FnMut(u64),
) -> Result<Vec<u64>, TailError> {
    let mark = marker.as_bytes();
    let mut out: Vec<u64> = Vec::new();
    if size.saturating_sub(min_pos) < mark.len() as u64 {
        on_chunk(size.saturating_sub(min_pos));
        return Ok(out);
    }
    let overlap = (mark.len() - 1) as u64;
    // 搜索器只建一次（B1-05）；逐个命中后从下一字节续搜，保留「可重叠命中」的旧口径
    let finder = memchr::memmem::Finder::new(mark);
    let mut pos = min_pos;
    let mut frontier = min_pos;
    while pos < size {
        let end = size.min(pos + CATCHUP_CHUNK);
        let buf = read_range(reader, pos, end)?;
        let mut at = finder.find(&buf);
        while let Some(i) = at {
            let absolute = pos + i as u64;
            // 重叠窗口会把跨界匹配报两次；偏移单调递增，重复直接跳过
            if out.last().is_none_or(|last| absolute > *last) {
                out.push(absolute);
            }
            at = buf
                .get(i + 1..)
                .and_then(|rest| finder.find(rest))
                .map(|j| i + 1 + j);
        }
        while out.len() > max_games {
            out.remove(0);
        }
        on_chunk(end - frontier);
        frontier = end;
        if end >= size {
            break;
        }
        pos = end - overlap;
    }
    Ok(out)
}

/// [`scan_marker_offsets_with`] 的固定口径封装（不回调）：正向收集窗口内**全部** `CREATE_GAME`
/// 偏移，上限 [`MAX_CATCHUP_CREATE_GAMES`]。追赶起点取结果里最早的一个。
///
/// 仅测试可达：生产冷启动走 [`locate_power_catchup_start_with`]（按块回调），
/// 这个不回调的包装只剩单测在护，留成 `cfg(test)` 以免「单测护副本」。
#[cfg(test)]
pub fn scan_create_game_offsets<R: Read + Seek>(
    reader: &mut R,
    size: u64,
    min_pos: u64,
) -> Result<Vec<u64>, TailError> {
    scan_marker_offsets_with(
        reader,
        size,
        CREATE_GAME_MARK,
        min_pos,
        MAX_CATCHUP_CREATE_GAMES,
        &mut |_| {},
    )
}

/// 一次反扫同时找最近的任一 marker，避免观战 Begin/End 各扫描一遍。
pub fn scan_last_any_marker<R: Read + Seek>(
    reader: &mut R,
    size: u64,
    markers: &[&str],
    min_pos: u64,
) -> Result<Option<(String, u64)>, TailError> {
    let longest = markers.iter().map(|m| m.len()).max().unwrap_or(0);
    if longest == 0 {
        return Ok(None);
    }
    let overlap = (longest - 1) as u64;
    let mut end = size;
    while end > min_pos {
        let start = min_pos.max(end.saturating_sub(CATCHUP_CHUNK));
        let buf = read_range(reader, start, end)?;
        let mut best: Option<(String, u64)> = None;
        for marker in markers {
            if let Some(idx) = last_index_of(&buf, marker.as_bytes()) {
                let pos = start + idx as u64;
                if best.as_ref().is_none_or(|(_, bp)| pos > *bp) {
                    best = Some(((*marker).to_owned(), pos));
                }
            }
        }
        if best.is_some() {
            return Ok(best);
        }
        if start == min_pos {
            break;
        }
        end = start + overlap;
    }
    Ok(None)
}

/// 整读追赶（Decks / LoadingScreen / Arena）的起点：文件不超过 [`MAX_WHOLE_CATCHUP_BYTES`]
/// 时从 0；超限时从尾部窗口起点（`size - MAX_WHOLE_CATCHUP_BYTES`）所在行的行首。行首按
/// [`find_line_start`] 回溯，下界是窗口起点之前一个 [`CATCHUP_CHUNK`]（它再补看一个分块）；
/// 范围内找不到换行就从窗口起点。冷启动追赶与 Arena 跨日预扫共用，两边喂入的首行必须相同。
pub fn whole_catchup_line_start<R: Read + Seek>(
    reader: &mut R,
    size: u64,
) -> Result<u64, TailError> {
    let hinted = whole_catchup_start(size, MAX_WHOLE_CATCHUP_BYTES);
    if hinted == 0 {
        return Ok(0);
    }
    Ok(find_line_start(reader, hinted, hinted.saturating_sub(CATCHUP_CHUNK))?.unwrap_or(hinted))
}

/// `pos` 所在行的行首字节偏移；有界扫描下界可额外回看一个分块以补全跨界行首。
pub fn find_line_start<R: Read + Seek>(
    reader: &mut R,
    pos: u64,
    min_pos: u64,
) -> Result<Option<u64>, TailError> {
    let line_min = if min_pos > 0 {
        min_pos.saturating_sub(CATCHUP_CHUNK)
    } else {
        0
    };
    let mut end = pos;
    while end > line_min {
        let start = line_min.max(end.saturating_sub(CATCHUP_CHUNK));
        let buf = read_range(reader, start, end)?;
        if let Some(nl) = last_index_of(&buf, b"\n") {
            return Ok(Some(start + nl as u64 + 1));
        }
        end = start;
    }
    Ok(if line_min == 0 { Some(0) } else { None })
}

/// 最后一个 **GameState** 路径上的 `GameEntity EntityID=` 定义行（CR-05）。
///
/// 同一个快照 PowerTaskList 会原样回显一遍（真实日志第 3 行 GameState、第 506 行回显），
/// 反扫先撞上的是回显；而解析器不在对局中时只认 GameState 路径，从回显起放会整局丢失。
/// 所以命中后看所在行是不是 GameState，不是就从该行首继续往前扫。
pub fn scan_last_gamestate_game_entity<R: Read + Seek>(
    reader: &mut R,
    size: u64,
    min_pos: u64,
) -> Result<Option<u64>, TailError> {
    let mut end = size;
    while let Some(pos) = scan_last_marker(reader, end, GAME_ENTITY_MARK, min_pos)? {
        let Some(line_start) = find_line_start(reader, pos, min_pos)? else {
            return Ok(None);
        };
        let head = read_range(reader, line_start, pos)?;
        if index_of(&head, GAMESTATE_POWER_MARK.as_bytes(), 0).is_some() {
            return Ok(Some(pos));
        }
        if line_start <= min_pos {
            return Ok(None);
        }
        end = line_start;
    }
    Ok(None)
}

/// 冷启动 Power 追赶的起点（[`locate_power_catchup_start_with`] 的结果）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PowerCatchupStart {
    /// 回放起点（行首字节偏移）。
    pub line_start: u64,
    /// 窗口内找到的 `CREATE_GAME` 局数（0 = 走了 `GameEntity` 回退）。
    pub create_games: usize,
}

/// 同 [`locate_power_catchup_start_with`]，不回调扫描进度。
///
/// 仅测试可达（IR-A2-11）：生产入口是带回调的 `_with`（C1-07），这个包装只剩单测在护。
#[cfg(test)]
pub fn locate_power_catchup_start<R: Read + Seek>(
    reader: &mut R,
    size: u64,
    scan_min: u64,
) -> Result<Option<PowerCatchupStart>, TailError> {
    locate_power_catchup_start_with(reader, size, scan_min, &mut |_| {})
}

/// 定位冷启动 Power 追赶的回放起点（TS `catchupPowerLog` 的定位那一半）：
///
/// 1. 正扫窗口内**全部** `CREATE_GAME`，取最早一局（L1）；
/// 2. 一个都没有时回退到最后一个 **GameState** `GameEntity EntityID=` 定义行
///    （续写日志的重连快照；PowerTaskList 的回显不算，见 [`scan_last_gamestate_game_entity`]）；
/// 3. 都没有 / 行首超出有界窗口 → `None`（调用方跳到文件尾）。
///
/// `scan_min` 是有界反扫的下界（`size - MAX_REVERSE_SCAN_BYTES`）。正扫 `CREATE_GAME` 时每扫完
/// 一块回调一次推进的字节数（C1-07，见 [`scan_marker_offsets_with`]；各块之和 = `size - scan_min`）。
pub fn locate_power_catchup_start_with<R: Read + Seek>(
    reader: &mut R,
    size: u64,
    scan_min: u64,
    on_chunk: &mut dyn FnMut(u64),
) -> Result<Option<PowerCatchupStart>, TailError> {
    let create_games = scan_marker_offsets_with(
        reader,
        size,
        CREATE_GAME_MARK,
        scan_min,
        MAX_CATCHUP_CREATE_GAMES,
        on_chunk,
    )?;
    let mark_pos = match create_games.first() {
        Some(p) => Some(*p),
        None => scan_last_gamestate_game_entity(reader, size, scan_min)?,
    };
    let Some(mark_pos) = mark_pos else {
        return Ok(None);
    };
    let Some(line_start) = find_line_start(reader, mark_pos, scan_min)? else {
        return Ok(None);
    };
    Ok(Some(PowerCatchupStart {
        line_start,
        create_games: create_games.len(),
    }))
}

/// 追赶起点处的观战状态（[`plan_catchup_spectate`] 的结论）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatchupSpectate {
    /// 窗口内最近的是退出标记，或窗口已覆盖到文件头仍无标记：照常记战绩。
    Clear,
    /// 窗口内无标记且窗口没覆盖到文件头：更老的观战状态无法确认，本次追赶不记战绩。
    Guard,
    /// 最近的是进入标记：把这一行作为追赶的**开头**重放（解析器据此进入观战）。
    Replay(String),
}

/// 观战标记反扫的下界（B1-01）：以**回放起点**往前 `window` 字节（TS `markPos - 64 MiB`）。
///
/// 移植时（`dc1846e`）改成了以文件尾为准的 `size - 64 MiB`：Power.log 64–128 MiB 时
/// 窗口被收窄到 `[size-64MiB, line_start)`，找不到窗口外的 `End Spectator Mode` 就挂守卫，
/// 追赶补记的对局一律不记（TS 照常记）。返回 `(下界, 无标记时是否挂守卫)`。
#[must_use]
pub fn catchup_spectate_window(line_start: u64, window: u64) -> (u64, bool) {
    let min = line_start.saturating_sub(window);
    (min, min > 0)
}

/// 冷启动追赶前反扫 `[line_start - window, line_start)` 里最近的观战标记（TS `replaySpectateMarker`）。
///
/// # Errors
/// 分块读失败。
pub fn plan_catchup_spectate<R: Read + Seek>(
    reader: &mut R,
    line_start: u64,
    window: u64,
) -> Result<CatchupSpectate, TailError> {
    let (min, guard_if_absent) = catchup_spectate_window(line_start, window);
    let Some((marker, pos)) = scan_last_any_marker(reader, line_start, &SPECTATE_MARKS, min)?
    else {
        return Ok(if guard_if_absent {
            CatchupSpectate::Guard
        } else {
            CatchupSpectate::Clear
        });
    };
    if marker == SPECTATE_END_MARK {
        return Ok(CatchupSpectate::Clear);
    }
    let Some(start) = find_line_start(reader, pos, min)? else {
        return Ok(CatchupSpectate::Guard);
    };
    let buf = read_range(reader, start, pos + 256)?;
    let text = String::from_utf8_lossy(&buf);
    Ok(text
        .split('\n')
        .next()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.is_empty())
        .map_or(CatchupSpectate::Clear, |l| {
            CatchupSpectate::Replay(l.to_owned())
        }))
}

/* ------------------------------------------------------------ 分块计划 */

/// 一个 64 KiB 追赶窗口。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkPlan {
    pub start: u64,
    pub end: u64,
}

impl ChunkPlan {
    #[must_use]
    pub fn len(&self) -> u64 {
        self.end.saturating_sub(self.start)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.end <= self.start
    }
}

/// `[start, end)` 的正向 64 KiB 分块计划（追赶泵逐块让出的单位）。
#[must_use]
pub fn plan_chunks(start: u64, end: u64) -> Vec<ChunkPlan> {
    let mut out = Vec::new();
    if end <= start {
        return out;
    }
    let mut pos = start;
    while pos < end {
        let stop = end.min(pos + CATCHUP_CHUNK);
        out.push(ChunkPlan {
            start: pos,
            end: stop,
        });
        pos = stop;
    }
    out
}

/// 增量 tail 的单行上限（UTF-8 字节，TS `logWatcher.ts` 的 `MAX_TAIL_LINE_BYTES`）。
pub const MAX_TAIL_LINE_BYTES: usize = 1024 * 1024;

/// 超长行的判据：追赶按 UTF-16 码元（TS `splitCatchupLogLines` 的 `line.length`），
/// 增量 tail 按 UTF-8 字节（TS `Tail.read` 的 `lineExceedsBytes`）。两种都按解码后的文本计长。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineLimit {
    Utf16Units(usize),
    Bytes(usize),
}

/// 流式「字节块 → 日志行」：跨块的不完整 UTF-8 序列、CRLF、BOM、NUL 与超长行
/// 全部在这里收口（TS 的 `StringDecoder` + `pumpCatchupRange` 内层循环）。
#[derive(Debug, Clone)]
pub struct CatchupLineSplitter {
    carry: Vec<u8>,
    /// 跨块未完的半行。
    pending: String,
    /// `pending` 按 [`LineLimit`] 口径的长度（码元数或字节数）。
    pending_len: usize,
    dropping_oversized: bool,
    first_chunk: bool,
    from_file_head: bool,
    limit: LineLimit,
    line_boundary: u64,
}

impl CatchupLineSplitter {
    /// `start` 是本次追赶的起始字节偏移（为 0 时首块要剥 BOM）；超长按 UTF-16 码元数判。
    #[must_use]
    pub fn new(start: u64, max_chars: usize) -> Self {
        Self::with_limit(start, LineLimit::Utf16Units(max_chars))
    }

    /// 增量 tail 用：超长按 UTF-8 字节数判（TS `Tail.read`）。
    #[must_use]
    pub fn with_byte_limit(start: u64, max_bytes: usize) -> Self {
        Self::with_limit(start, LineLimit::Bytes(max_bytes))
    }

    fn with_limit(start: u64, limit: LineLimit) -> Self {
        Self {
            carry: Vec::new(),
            pending: String::new(),
            pending_len: 0,
            dropping_oversized: false,
            first_chunk: true,
            from_file_head: start == 0,
            limit,
            line_boundary: start,
        }
    }

    /// 把 `segment` 接到当前半行之后的长度（按 [`LineLimit`] 的口径）；超过上限返回 `None`。
    fn grown_len(&self, segment: &str) -> Option<usize> {
        let (added, max) = match self.limit {
            LineLimit::Utf16Units(max) => (utf16_len(segment), max),
            LineLimit::Bytes(max) => (segment.len(), max),
        };
        self.pending_len
            .checked_add(added)
            .filter(|len| *len <= max)
    }

    /// 已完整消费到的行边界（下次追赶的安全续读点）。
    #[must_use]
    pub fn line_boundary(&self) -> u64 {
        self.line_boundary
    }

    /// 喂一块字节（`pos` 是该块在文件中的起始偏移），返回其中完整的日志行。
    pub fn push(&mut self, pos: u64, chunk: &[u8]) -> Vec<String> {
        if let Some(nl) = last_index_of(chunk, b"\n") {
            self.line_boundary = pos + nl as u64 + 1;
        }
        let decoded = decode_incremental(&mut self.carry, chunk);
        let mut rest: &str = &decoded;
        if self.first_chunk && self.from_file_head {
            rest = strip_bom(rest);
        }
        self.first_chunk = false;

        let mut lines = Vec::new();
        while !rest.is_empty() {
            let (segment, terminated) = match rest.find('\n') {
                Some(i) => {
                    let segment = &rest[..i];
                    rest = &rest[i + 1..];
                    (segment, true)
                }
                None => (std::mem::take(&mut rest), false),
            };
            if self.dropping_oversized {
                self.dropping_oversized = !terminated;
                continue;
            }
            let grown = if segment.contains('\0') {
                None
            } else {
                self.grown_len(segment)
            };
            let Some(len) = grown else {
                // 正常 Power.log 不含 NUL，单行也远小于 1 MiB；损坏行整行丢弃而不拆成伪行。
                self.pending.clear();
                self.pending_len = 0;
                self.dropping_oversized = !terminated;
                continue;
            };
            if !terminated {
                self.pending.push_str(segment);
                self.pending_len = len;
                continue;
            }
            // 没有跨块半行（常态）时直接从解码出的文本切出整行，不经 `pending` 中转
            let line = if self.pending.is_empty() {
                segment
            } else {
                self.pending.push_str(segment);
                self.pending.as_str()
            };
            let line = line.strip_suffix('\r').unwrap_or(line);
            if !line.is_empty() {
                lines.push(line.to_owned());
            }
            self.pending.clear();
            self.pending_len = 0;
        }
        lines
    }
}

/// 增量 UTF-8 解码：块尾的不完整序列留到下一块（对应 `node:string_decoder`）。
/// 非法字节按 U+FFFD 替换（与 `StringDecoder` 同口径），不 panic。
/// 没有上一块的残尾、块内也没有非法序列（常态）时直接借用 `chunk`，不复制。
fn decode_incremental<'a>(carry: &mut Vec<u8>, chunk: &'a [u8]) -> Cow<'a, str> {
    if carry.is_empty() {
        match std::str::from_utf8(chunk) {
            Ok(text) => return Cow::Borrowed(text),
            Err(e) if e.error_len().is_none() => {
                // 只有块尾截断：合法前缀照借，残尾留到下一块
                let (text, tail) = chunk.split_at(e.valid_up_to());
                carry.extend_from_slice(tail);
                return Cow::Borrowed(std::str::from_utf8(text).unwrap_or(""));
            }
            Err(_) => {}
        }
    }
    let mut buf: Vec<u8> = std::mem::take(carry);
    buf.extend_from_slice(chunk);
    let mut out = String::with_capacity(buf.len());
    let mut rest: &[u8] = &buf;
    loop {
        match std::str::from_utf8(rest) {
            Ok(s) => {
                out.push_str(s);
                break;
            }
            Err(e) => {
                let valid = e.valid_up_to();
                out.push_str(std::str::from_utf8(&rest[..valid]).unwrap_or(""));
                match e.error_len() {
                    Some(len) => {
                        out.push('\u{fffd}');
                        rest = &rest[valid + len..];
                    }
                    None => {
                        // 块尾被截断的多字节序列：留到下一块
                        carry.extend_from_slice(&rest[valid..]);
                        break;
                    }
                }
            }
        }
    }
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn lines(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_string()).collect()
    }

    /// C1-07：定位按块推进——正扫窗口时每块回调一次，各块之和恰为扫描窗口，结论与不带回调的
    /// 版本相同（宿主据此逐块推进「扫描」进度、在块间让出）。
    #[test]
    fn locate_reports_progress_chunk_by_chunk() {
        let mut text = String::new();
        let mut i = 0;
        while text.len() < (CATCHUP_CHUNK as usize) * 4 {
            i += 1;
            if i == 700 {
                text.push_str("D 10:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME\n");
            }
            text.push_str(&format!(
                "D 10:00:{:02}.0000000 GameState.DebugPrintPower() - filler {i}\n",
                i % 60
            ));
        }
        let size = text.len() as u64;
        let scan_min = 1000;
        let mut reader = Cursor::new(text.into_bytes());
        let plain = locate_power_catchup_start(&mut reader, size, scan_min).expect("定位");
        let mut chunks: Vec<u64> = Vec::new();
        let chunked =
            locate_power_catchup_start_with(&mut reader, size, scan_min, &mut |n| chunks.push(n))
                .expect("定位");
        assert_eq!(plain, chunked);
        assert!(chunked.is_some_and(|s| s.create_games == 1));
        assert!(chunks.len() >= 4, "逐块回调：{} 次", chunks.len());
        assert_eq!(chunks.iter().sum::<u64>(), size - scan_min);
        assert!(chunks.iter().all(|n| *n <= CATCHUP_CHUNK));
    }

    /// B1-05：`memchr` 版 `index_of` / `last_index_of` 与逐字节比较的旧实现逐一等价
    /// （单字节 / 多字节 needle、自重叠 needle、越界的 `from`、空 needle）。
    #[test]
    fn memchr_scans_match_the_naive_byte_compare() {
        fn naive_last(h: &[u8], n: &[u8]) -> Option<usize> {
            if n.is_empty() || n.len() > h.len() {
                return None;
            }
            (0..=h.len() - n.len())
                .rev()
                .find(|&i| &h[i..i + n.len()] == n)
        }
        fn naive_first(h: &[u8], n: &[u8], from: usize) -> Option<usize> {
            if n.is_empty() || from >= h.len() || n.len() > h.len() - from {
                return None;
            }
            (from..=h.len() - n.len()).find(|&i| &h[i..i + n.len()] == n)
        }
        let hay = b"aaab\naab\nCREATE_GAME x CREATE_GAME\n\xe2\x80\xa8aa";
        let needles: [&[u8]; 7] = [b"\n", b"a", b"aa", b"aab", b"CREATE_GAME", b"zz", b""];
        for n in needles {
            assert_eq!(super::last_index_of(hay, n), naive_last(hay, n), "{n:?}");
            for from in 0..=hay.len() + 1 {
                assert_eq!(
                    super::index_of(hay, n, from),
                    naive_first(hay, n, from),
                    "{n:?} from {from}"
                );
            }
        }
    }

    /// B1-13：GAMEPLAY 里 Power 有行无事件满 60 s 才告警；有事件、离场、行太少都不报。
    #[test]
    fn power_silence_alerts_only_on_lines_without_events() {
        let mut m = PowerSilenceMonitor::default();
        m.on_power(500, 0);
        assert_eq!(m.alert(10_000_000), None, "不在对局里不计");
        m.on_scene(Some("GAMEPLAY"), 1_000);
        m.on_power(300, 0);
        assert_eq!(
            m.alert(1_000 + POWER_SILENCE_ALERT_MS - 1),
            None,
            "未满 60 s"
        );
        assert_eq!(m.alert(1_000 + POWER_SILENCE_ALERT_MS), Some(300));
        assert!(power_silence_text(300).contains("300 lines"));
        // 同场景重复进场不重置计时
        m.on_scene(Some("GAMEPLAY"), 30_000);
        assert_eq!(m.alert(1_000 + POWER_SILENCE_ALERT_MS), Some(300));
        // 有事件：正常
        m.on_power(10, 3);
        assert_eq!(m.alert(1_000 + POWER_SILENCE_ALERT_MS * 2), None);
        // 离场清零；行太少（文件没在写）不归这里报
        m.on_scene(Some("HUB"), 100_000);
        m.on_scene(Some("GAMEPLAY"), 100_000);
        m.on_power(10, 0);
        assert_eq!(m.alert(100_000 + POWER_SILENCE_ALERT_MS), None);
    }

    #[test]
    fn merge_interleaves_by_log_time() {
        let power = lines(&[
            "D 10:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME",
            "D 10:00:05.0000000 GameState.DebugPrintPower() - TAG_CHANGE",
        ]);
        let loading = lines(&[
            "D 10:00:02.0000000 LoadingScreen.OnSceneLoaded() - prevMode=HUB currMode=GAMEPLAY",
        ]);
        let merged = merge_lines_by_time(&power, &loading, 0, 0);
        assert_eq!(merged.len(), 3);
        assert_eq!(merged[0].kind, LogKind::Power);
        assert_eq!(merged[1].kind, LogKind::Loading);
        assert_eq!(merged[2].kind, LogKind::Power);
    }

    #[test]
    fn merge_handles_single_source() {
        assert!(merge_lines_by_time(&[], &[], 0, 0).is_empty());
        let only_power = merge_lines_by_time(&lines(&["D 10:00:00.0 x"]), &[], 0, 0);
        assert_eq!(only_power.len(), 1);
        assert_eq!(only_power[0].kind, LogKind::Power);
    }

    #[test]
    fn scans_all_create_game_offsets_across_chunk_edges() {
        let mut data = Vec::new();
        let mut expected = Vec::new();
        for _ in 0..3 {
            data.extend(std::iter::repeat_n(b'x', 40_000));
            expected.push(data.len() as u64);
            data.extend_from_slice(CREATE_GAME_MARK.as_bytes());
            data.push(b'\n');
        }
        let size = data.len() as u64;
        let mut cur = Cursor::new(data);
        let got = scan_marker_offsets_with(&mut cur, size, CREATE_GAME_MARK, 0, 200, &mut |_| {})
            .expect("扫描失败");
        assert_eq!(got, expected);
        let last = scan_last_marker(&mut cur, size, CREATE_GAME_MARK, 0).expect("反扫失败");
        assert_eq!(last, expected.last().copied());
    }

    #[test]
    fn scan_marker_offsets_caps_window() {
        let mut data = Vec::new();
        for _ in 0..5 {
            data.extend_from_slice(CREATE_GAME_MARK.as_bytes());
            data.push(b'\n');
        }
        let size = data.len() as u64;
        let mut cur = Cursor::new(data);
        let got = scan_marker_offsets_with(&mut cur, size, CREATE_GAME_MARK, 0, 2, &mut |_| {})
            .expect("扫描失败");
        assert_eq!(got.len(), 2);
    }

    #[test]
    fn scan_create_game_offsets_uses_fixed_cap() {
        let mut data = Vec::new();
        for _ in 0..MAX_CATCHUP_CREATE_GAMES + 3 {
            data.extend_from_slice(CREATE_GAME_MARK.as_bytes());
            data.push(b'\n');
        }
        let size = data.len() as u64;
        let mut cur = Cursor::new(data);
        let got = scan_create_game_offsets(&mut cur, size, 0).expect("扫描失败");
        assert_eq!(got.len(), MAX_CATCHUP_CREATE_GAMES, "窗口必须有界");
    }

    #[test]
    fn scan_last_any_marker_picks_latest() {
        let text = format!("a\n{SPECTATE_BEGIN_MARK}ing ====\nb\n{SPECTATE_END_MARK} ====\nc\n");
        let size = text.len() as u64;
        let mut cur = Cursor::new(text.into_bytes());
        let got =
            scan_last_any_marker(&mut cur, size, &[SPECTATE_BEGIN_MARK, SPECTATE_END_MARK], 0)
                .expect("反扫失败");
        assert_eq!(got.map(|(m, _)| m), Some(SPECTATE_END_MARK.to_owned()));
    }

    /// B1-01：反扫下界以回放起点为准（TS `markPos - 64 MiB`），64 / 128 MiB 两个边界。
    #[test]
    fn spectate_window_is_anchored_at_line_start() {
        const MIB: u64 = 1024 * 1024;
        let w = MAX_REVERSE_SCAN_BYTES;
        assert_eq!(
            catchup_spectate_window(64 * MIB, w),
            (0, false),
            "恰好覆盖到文件头：不守卫"
        );
        assert_eq!(catchup_spectate_window(64 * MIB + 1, w), (1, true));
        // 100 MiB 文件、窗口内最早一局在 40 MiB：下界 0（旧口径 size-64MiB = 36 MiB → 守卫）
        assert_eq!(catchup_spectate_window(40 * MIB, w), (0, false));
        assert_eq!(catchup_spectate_window(128 * MIB, w), (64 * MIB, true));
    }

    /// B1-01：小窗口复现「窗口按文件尾算会漏掉回放起点之前的 End」。
    #[test]
    fn spectate_plan_scans_back_from_line_start() {
        let mut text = String::new();
        text.push_str(&"x".repeat(900));
        text.push_str("\nD 10:00:00.0 ================== End Spectator Mode ==================\n");
        let line_start = text.len() as u64 + 400;
        text.push_str(&"y".repeat(400));
        text.push_str(&format!("\nD 11:00:00.0 {CREATE_GAME_MARK}\n"));
        text.push_str(&"z".repeat(3000));
        let mut cur = Cursor::new(text.into_bytes());
        // 窗口 1 KiB：[line_start-1024, line_start) 覆盖到 End
        assert_eq!(
            plan_catchup_spectate(&mut cur, line_start, 1024).expect("反扫"),
            CatchupSpectate::Clear
        );
        // 窗口太窄（只剩 100 字节）：找不到任何标记且没覆盖到文件头 → 守卫
        assert_eq!(
            plan_catchup_spectate(&mut cur, line_start, 100).expect("反扫"),
            CatchupSpectate::Guard
        );
    }

    /// B1-02：`End Spectator Game` 只是单局结束，不算退出观战；`Start Spectator Game` 算进入。
    #[test]
    fn spectate_plan_follows_hslog_tokens() {
        let plan = |body: &str| {
            let text = format!("{body}D 12:00:00.0 {CREATE_GAME_MARK}\n");
            let line_start = text.find("D 12:00").expect("夹具") as u64;
            let mut cur = Cursor::new(text.into_bytes());
            plan_catchup_spectate(&mut cur, line_start, MAX_REVERSE_SCAN_BYTES).expect("反扫")
        };
        let begin =
            "D 10:00:00.0 ================== Begin Spectating 1st player ==================";
        assert_eq!(
            plan(&format!(
                "{begin}\nD 10:30:00.0 ================== End Spectator Game ==================\n"
            )),
            CatchupSpectate::Replay(begin.to_owned()),
            "单局结束之后仍在观战"
        );
        let start = "D 11:00:00.0 ================== Start Spectator Game ==================";
        assert_eq!(
            plan(&format!(
                "D 10:30:00.0 ================== End Spectator Mode ==================\n{start}\n"
            )),
            CatchupSpectate::Replay(start.to_owned())
        );
        assert_eq!(
            plan(&format!(
                "{begin}\nD 10:30:00.0 ================== End Spectator Mode ==================\n"
            )),
            CatchupSpectate::Clear
        );
        assert_eq!(
            plan("D 09:00:00.0 nothing\n"),
            CatchupSpectate::Clear,
            "文件头起无标记"
        );
    }

    #[test]
    fn splitter_handles_bom_crlf_and_split_utf8() {
        let text = "\u{feff}D 10:00:00.0 中文行\r\nD 10:00:01.0 second\r\n";
        let bytes = text.as_bytes();
        let cut = 20; // 刻意切在多字节字符中间
        let mut sp = CatchupLineSplitter::new(0, MAX_CATCHUP_LINE_CHARS);
        let mut all = sp.push(0, &bytes[..cut]);
        all.extend(sp.push(cut as u64, &bytes[cut..]));
        assert_eq!(all, vec!["D 10:00:00.0 中文行", "D 10:00:01.0 second"]);
        assert_eq!(sp.line_boundary(), bytes.len() as u64);
    }

    #[test]
    fn splitter_drops_oversized_and_nul_lines() {
        let mut sp = CatchupLineSplitter::new(0, 8);
        let out = sp.push(0, b"short\nthis-line-is-way-too-long\nok\n");
        assert_eq!(out, vec!["short", "ok"]);
        let mut sp = CatchupLineSplitter::new(0, 1024);
        let out = sp.push(0, b"a\0b\nkeep\n");
        assert_eq!(out, vec!["keep"]);
    }

    /// CR-58：字节档按 UTF-8 字节判超长（跨块续接的半行也算进去），码元档保持按 UTF-16。
    #[test]
    fn splitter_byte_limit_counts_utf8_bytes() {
        // 4 个汉字 = 4 码元 / 12 字节
        let mut units = CatchupLineSplitter::new(0, 10);
        assert_eq!(
            units.push(0, "中中中中\nok\n".as_bytes()),
            vec!["中中中中", "ok"]
        );
        let mut bytes = CatchupLineSplitter::with_byte_limit(0, 10);
        assert_eq!(bytes.push(0, "中中中中\nok\n".as_bytes()), vec!["ok"]);
        // 恰好 10 字节不算超
        let mut edge = CatchupLineSplitter::with_byte_limit(0, 10);
        assert_eq!(edge.push(0, b"0123456789\n"), vec!["0123456789"]);
        // 跨块：前半 6 字节 + 后半 6 字节 = 12 > 10，整行丢弃，不拆伪行
        let mut split = CatchupLineSplitter::with_byte_limit(0, 10);
        let raw = "中中中中\nnext\n".as_bytes();
        let mut out = split.push(0, &raw[..6]);
        out.extend(split.push(6, &raw[6..]));
        assert_eq!(out, vec!["next"]);
    }

    /// 输出与分块位置无关：整块喂与在任一字节处切成两块喂，结果与续读点都相同
    /// （跨块的多字节字符与非法序列、CRLF、空行、NUL 行、超长行、末尾未换行的半行都在内）。
    /// 非法字节换成 U+FFFD 后按解码出的文本计长（字节档一个 U+FFFD 算 3 字节）。
    #[test]
    fn splitter_output_does_not_depend_on_chunk_boundaries() {
        const STREAM: &[u8] = b"ab\r\n\xe4\xb8\xad\xe4\xb8\xad\xe4\xb8\xad\r\n\
            \xe4\xb8\xad\xe4\xb8\xad\xe4\xb8\xad\xe4\xb8\xad\xe4\xb8\xad\n\
            x\xffy\n\xe4\xb8x\n\nnul\0line\n0123456789abc\nkeep\r\ntail";
        fn check(make: fn() -> CatchupLineSplitter, expected: &[&str]) {
            let tail_start = STREAM.len() as u64 - 4;
            let mut whole = make();
            assert_eq!(whole.push(0, STREAM), expected);
            assert_eq!(whole.line_boundary(), tail_start);
            for cut in 1..STREAM.len() {
                let mut sp = make();
                let mut out = sp.push(0, &STREAM[..cut]);
                out.extend(sp.push(cut as u64, &STREAM[cut..]));
                assert_eq!(out, expected, "切在第 {cut} 字节");
                assert_eq!(sp.line_boundary(), tail_start, "切在第 {cut} 字节");
            }
        }
        check(
            || CatchupLineSplitter::with_byte_limit(0, 12),
            &["ab", "中中中", "x\u{fffd}y", "\u{fffd}x", "keep"],
        );
        check(
            || CatchupLineSplitter::new(0, 12),
            &[
                "ab",
                "中中中",
                "中中中中中",
                "x\u{fffd}y",
                "\u{fffd}x",
                "keep",
            ],
        );
    }

    /// 字节档：超长行跨三块也整行丢弃（后续残段不拆成伪行）；没超限的半行跨块拼回一整行。
    #[test]
    fn splitter_byte_limit_drops_a_long_line_across_chunks() {
        let mut sp = CatchupLineSplitter::with_byte_limit(0, 4);
        let mut out = sp.push(0, b"ab");
        out.extend(sp.push(2, b"cdef"));
        out.extend(sp.push(6, b"gh\nok"));
        out.extend(sp.push(11, b"!\n"));
        assert_eq!(out, vec!["ok!"]);
    }

    #[test]
    fn plan_chunks_covers_range() {
        let plan = plan_chunks(0, CATCHUP_CHUNK + 10);
        assert_eq!(plan.len(), 2);
        assert_eq!(plan[0].len(), CATCHUP_CHUNK);
        assert_eq!(plan[1].len(), 10);
        assert!(plan_chunks(5, 5).is_empty());
    }

    #[test]
    fn whole_catchup_start_keeps_the_tail_window() {
        assert_eq!(whole_catchup_start(100, 1000), 0);
        assert_eq!(whole_catchup_start(3000, 1000), 2000);
    }

    /// 超限 `extra` 字节、只在 `newlines` 处有换行的整读文件，连同窗口起点。
    fn oversized(extra: u64, newlines: &[u64]) -> (Cursor<Vec<u8>>, u64, u64) {
        let size = MAX_WHOLE_CATCHUP_BYTES + extra;
        let mut data = vec![b'x'; usize::try_from(size).expect("尺寸")];
        for &at in newlines {
            data[usize::try_from(at).expect("偏移")] = b'\n';
        }
        (Cursor::new(data), size, extra)
    }

    #[test]
    fn whole_catchup_line_start_reads_small_files_from_zero() {
        let mut cur = Cursor::new(b"first\nsecond\n".to_vec());
        assert_eq!(whole_catchup_line_start(&mut cur, 13).expect("定位"), 0);
        let (mut cur, _, _) = oversized(0, &[10]);
        assert_eq!(
            whole_catchup_line_start(&mut cur, MAX_WHOLE_CATCHUP_BYTES).expect("定位"),
            0,
            "恰好等于上限仍整读"
        );
    }

    #[test]
    fn whole_catchup_line_start_backs_up_to_the_line_start() {
        let (mut cur, size, hinted) = oversized(300_000, &[300_000 - 1000]);
        assert_eq!(
            whole_catchup_line_start(&mut cur, size).expect("定位"),
            hinted - 999
        );
        let lowest = hinted - 2 * CATCHUP_CHUNK;
        let (mut cur, size, _) = oversized(300_000, &[lowest]);
        assert_eq!(
            whole_catchup_line_start(&mut cur, size).expect("定位"),
            lowest + 1,
            "回溯下界是窗口起点之前两个分块"
        );
    }

    #[test]
    fn whole_catchup_line_start_falls_back_to_the_window_start() {
        let (mut cur, size, hinted) = oversized(300_000, &[300_000 - 2 * CATCHUP_CHUNK - 1]);
        assert_eq!(
            whole_catchup_line_start(&mut cur, size).expect("定位"),
            hinted,
            "换行在回溯下界之外"
        );
    }

    #[test]
    fn find_line_start_walks_back_to_newline() {
        let data = b"first\nsecond\nthird".to_vec();
        let mut cur = Cursor::new(data);
        assert_eq!(
            find_line_start(&mut cur, 14, 0).expect("定位失败"),
            Some(13)
        );
        assert_eq!(find_line_start(&mut cur, 3, 0).expect("定位失败"), Some(0));
    }

    /// CR-05：没有 `CREATE_GAME` 时回退定位必须落在 **GameState** 的 `GameEntity` 定义行，
    /// 而不是其后 PowerTaskList 的回显（真实日志第 3 行 vs 第 506 行）——
    /// 解析器不在对局中时只认 GameState 路径，从回显行起放会**整局丢失**。
    #[test]
    fn locate_start_falls_back_to_gamestate_game_entity() {
        let text = "D 21:37:31.5476207 GameState.DebugPrintPower() - BLOCK_START junk\n\
                    D 21:37:31.5476207 GameState.DebugPrintPower() -     GameEntity EntityID=1\n\
                    D 21:37:31.5476207 GameState.DebugPrintPower() -         tag=STEP value=MAIN_ACTION\n\
                    D 21:37:31.5476207 PowerTaskList.DebugPrintPower() -         GameEntity EntityID=1\n\
                    D 21:37:31.5476207 PowerTaskList.DebugPrintPower() -             tag=STEP value=MAIN_ACTION\n";
        let expect = text
            .find("D 21:37:31.5476207 GameState.DebugPrintPower() -     GameEntity")
            .expect("夹具") as u64;
        let size = text.len() as u64;
        let mut cur = Cursor::new(text.as_bytes().to_vec());
        let got = locate_power_catchup_start(&mut cur, size, 0).expect("定位失败");
        assert_eq!(
            got,
            Some(PowerCatchupStart {
                line_start: expect,
                create_games: 0
            })
        );
        // 只有回显、没有 GameState 定义行：不能从回显起放
        let echo_only =
            "D 1 x\nD 21:37:31.5 PowerTaskList.DebugPrintPower() -     GameEntity EntityID=1\n";
        let size = echo_only.len() as u64;
        let mut cur = Cursor::new(echo_only.as_bytes().to_vec());
        assert_eq!(
            locate_power_catchup_start(&mut cur, size, 0).expect("定位失败"),
            None
        );
    }

    #[test]
    fn locate_start_prefers_earliest_create_game() {
        let text = format!("x\nD 1 {CREATE_GAME_MARK}\nD 2 {CREATE_GAME_MARK}\n");
        let size = text.len() as u64;
        let mut cur = Cursor::new(text.into_bytes());
        let got = locate_power_catchup_start(&mut cur, size, 0).expect("定位失败");
        assert_eq!(
            got,
            Some(PowerCatchupStart {
                line_start: 2,
                create_games: 2
            })
        );
    }

    /// CR-03：追赶期 Power 与 Decks 必须用同一套单调展开。会话 >18 h 时，Power 行按
    /// 「单日锚定」会把前一天的对局折到锚点当天，于是第二天才排的卡组被提前发出、
    /// 前一局绑到后来排队的卡组。
    #[test]
    fn catchup_interleave_unfolds_power_and_decks_alike() {
        const DAY1: i64 = 1_789_603_200_000; // 2026-09-17 00:00（墙钟帧）
        let hour = 3_600_000;
        let power = lines(&[
            "D 10:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME",
            "D 10:30:00.0000000 A",
            "D 09:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME",
            "D 09:30:00.0000000 B",
        ]);
        let decks = lines(&["I 09:59:00.0000000 X", "I 08:30:00.0000000 Y"]);
        let mut scan = TickRollbackCounter::new();
        for l in &power {
            scan.push(log_time_ticks(l));
        }
        assert_eq!(scan.rollbacks, 1);
        let power_anchor = DAY1 + 24 * hour + 9 * hour + 31 * 60_000;
        let decks_anchor = DAY1 + 24 * hour + 9 * hour;
        let mut il = CatchupDeckInterleave::new(decks, decks_anchor, power_anchor, Some(&scan));
        let out = il.interleave(power);
        let shape: Vec<(LogKind, Vec<String>)> =
            out.into_iter().map(|b| (b.kind, b.lines)).collect();
        assert_eq!(
            shape,
            vec![
                (LogKind::Decks, lines(&["I 09:59:00.0000000 X"])),
                (
                    LogKind::Power,
                    lines(&[
                        "D 10:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME",
                        "D 10:30:00.0000000 A"
                    ])
                ),
                (LogKind::Decks, lines(&["I 08:30:00.0000000 Y"])),
                (
                    LogKind::Power,
                    lines(&[
                        "D 09:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME",
                        "D 09:30:00.0000000 B"
                    ])
                ),
            ]
        );
        assert!(!il.has_pending());
    }

    /// CR-03（UTC+8 必现那一半）：mtime 是 epoch、行内时刻是本地时间，锚点不换进墙钟帧时
    /// 单次午夜回卷的 6 h 窗口切在错的位置：本地 20:00 的 Power 行留在当天、21:00 的离场
    /// 被折到前一天，归并顺序颠倒。watcher 一律传 `LocalOffset::anchor_to_wall` 之后的锚。
    #[test]
    fn merge_needs_wall_clock_anchors_off_utc() {
        let tz = crate::log::time::LocalOffset::fixed(480);
        // 本地 2026-09-17 22:31 = 14:31Z
        let mtime = 1_789_603_200_000 + 14 * 3_600_000 + 31 * 60_000;
        let power = lines(&["D 20:00:00.0000000 GameState.DebugPrintPower() - p"]);
        let loading = lines(&[
            "D 21:00:00.0000000 LoadingScreen.OnSceneLoaded() - prevMode=GAMEPLAY currMode=HUB",
        ]);
        let kinds = |pa: i64, la: i64| -> Vec<LogKind> {
            merge_lines_by_time(&power, &loading, pa, la)
                .into_iter()
                .map(|b| b.kind)
                .collect()
        };
        assert_eq!(
            kinds(mtime, mtime),
            vec![LogKind::Loading, LogKind::Power],
            "epoch 锚：顺序颠倒（旧行为）"
        );
        let wall = tz.anchor_to_wall(mtime);
        assert_eq!(kinds(wall, wall), vec![LogKind::Power, LogKind::Loading]);
    }

    #[test]
    fn forward_unfold_tolerates_small_backsteps() {
        let mut u = ForwardDayUnfold::new(0);
        let t = |h: i64, m: i64| Some((h * 60 + m) * 60 * 10_000_000);
        assert_eq!(u.resolve(t(23, 0)), Some(23.0 * 3_600_000.0));
        // PowerTaskList 落后几秒 / 几分钟：不算跨日
        assert_eq!(u.resolve(t(22, 58)), Some((22.0 * 60.0 + 58.0) * 60_000.0));
        // 回退 >1 h：跨日
        assert_eq!(u.resolve(t(0, 5)), Some(86_400_000.0 + 5.0 * 60_000.0));
        assert_eq!(
            u.resolve(None),
            Some(86_400_000.0 + 5.0 * 60_000.0),
            "无时间行继承"
        );
    }

    #[test]
    fn interleave_into_decks_returns_everything_for_retry() {
        let decks = lines(&["I 09:00:00.0000000 X", "I 11:00:00.0000000 Y"]);
        let anchor = 1_789_603_200_000 + 12 * 3_600_000;
        let mut il = CatchupDeckInterleave::new(decks.clone(), anchor, anchor, None);
        let _ = il.interleave(lines(&["D 10:00:00.0000000 p"]));
        assert!(il.has_pending(), "Y 还没到期");
        assert_eq!(il.into_decks(), decks, "失败重试要把已发出的也放回");
    }

    #[test]
    fn decks_interleave_respects_time() {
        let batches = vec![LineBatch {
            kind: LogKind::Power,
            lines: lines(&["D 10:00:05.0000000 p"]),
        }];
        let decks = lines(&["D 10:00:01.0000000 d"]);
        let out = interleave_decks_into_batches(
            &batches,
            &decks,
            1_789_819_200_000,
            1_789_819_200_000,
            0,
        );
        assert_eq!(out[0].kind, LogKind::Decks);
        assert_eq!(out[1].kind, LogKind::Power);
    }
}

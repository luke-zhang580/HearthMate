//! 炉石日志目录轮询与四文件 tail 的 **IO 那一半**（`hs/logWatcher.ts`）。
//!
//! 纯算法（跨文件归并、反扫、分块、行切分）全在 `hm_core::log::tail`；
//! 本模块只负责：
//!
//! - **目录轮询**：找 `Logs/Hearthstone_<时间戳>` 里最新的会话目录（400 ms / 1800 ms 两档）；
//! - **四文件 tail**：`Power.log` / `LoadingScreen.log` / `Decks.log` / `Arena.log`；
//! - **截断检测**：文件变短 = 炉石重开了同名文件，从头再读；
//! - **冷启动追赶**：优先持久化断点；缺失/失效时定位历史窗口，再 64 KiB 分块回放；
//! - **fd 生命周期**：换会话目录时关掉旧句柄。
//!
//! # 与 TS 的语义对齐（逐条）
//!
//! | TS | 这里 |
//! | --- | --- |
//! | `desiredPollMs()` | [`LogWatcher::poll_interval_ms`]：8 s 内有增长 → 400；进程不在 → 1800；任一 tail 正在读失败 → 400 |
//! | `latestSessionDir()` | [`find_newest_session_dir`]：只收完整时间戳命名，按目录**创建时间**取最新、名字作平局裁决（B1-10；mtime 会被杀软改掉） |
//! | `initSession(dir)` | `LogWatcher::init_session`：新建四个 tail、作废在途追赶、`resetSession(dir)`、四个 slot 置 pending |
//! | `runInitialCatchup()` | `LogWatcher::run_catchup`：**顺序**decks（只读不发）→ loading → arena → power；loading 的场景切换行另留一份，Power 回放时按日志时间插进去、只喂观战兜底（IR-A-02-r1，TS 无此步） |
//! | `catchupPowerLog()` | `LogWatcher::catchup_power`：scan `CREATE_GAME`（取窗口内**最早**一局）→ 回退 `GameEntity` → 都没有就跳到文件尾 |
//! | `streamCatchupPower()` | `LogWatcher::replay_power`：`plan_chunks` 64 KiB，每块 `yield_now`，Decks 行按日志时间交错插入 |
//! | `replaySpectateMarker()` | `LogWatcher::replay_spectate_marker`：回放前一次反扫 Begin/End，`finally` 无条件配对（L-08）；交回场景交错的时间边界（IR-A-02-r2 / r3，TS 无此步） |
//! | `noteCatchupFailure()` | `Slot::note_failure`：5 次或 8 s 用完 → 跳到文件尾、`degraded=true`、只做增量 |
//! | `catchupProgress` | `LogWatcher::publish_progress`：`scan` / `replay` 两相，200 ms 节流 |
//! | `ingestError` | [`LogWatcher::ingest_error`] → `Engine::set_watcher_error` |
//!
//! **`catchupFinal` 恒 `false`**（与 TS 一致：watcher 的三处 catchup emit 都显式传 false）。
//! 追赶收口走独立信号 [`crate::engine::Engine::finish_power_catchup`]。
//!
//! # 开发钩子
//!
//! `HEARTHMATE_LOGS_DIR` 指定 `Logs` 根目录时直接用它（Linux 开发宿主 / `--replay` 没有
//! 炉石安装目录可探测）。生产路径仍走 [`crate::hs_path::resolve_hs_logs_dir`]。

use crate::engine::CheckpointGame;
use crate::engine_host::{Ingested, LogInput};
use crate::hs_path::{arena_session_anchor, find_newest_session_dir, mtime_ms, sibling_log};
use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};

use hm_core::log::tail::{
    self, CatchupLineSplitter, LineBatch, CATCHUP_FAIL_BUDGET_MS, CATCHUP_MAX_FAILURES,
    MAX_CATCHUP_LINE_CHARS, MAX_REVERSE_SCAN_BYTES, MAX_TAIL_LINE_BYTES, MAX_WHOLE_CATCHUP_BYTES,
};
use hm_core::log::time::LocalOffset;
use hm_core::types::{CatchupPhase, CatchupVM};
use tauri::{AppHandle, Manager as _, Runtime};

use crate::context::AppContext;

mod checkpoint;

/// 炉石在跑时的轮询节拍。
pub const POLL_ACTIVE_MS: u64 = 400;
/// 炉石没在跑时的轮询节拍。
pub const POLL_IDLE_MS: u64 = 1800;
/// 静默多久后降到 [`POLL_IDLE_MS`]（TS `IDLE_AFTER_MS`）。
pub const IDLE_AFTER_MS: i64 = 8_000;
/// 单次增量读上限（TS `MAX_TAIL_READ_BYTES`）：追赶期日志能有几十 MB，一次全读会把内存顶爆。
pub const MAX_TAIL_READ_BYTES: u64 = 4 * 1024 * 1024;
/// 连续几次增量读失败才进 `logIngestError`（TS `INCREMENTAL_READ_ALERT_FAILURES`）。
pub const INCREMENTAL_READ_ALERT_FAILURES: u32 = 3;
/// 追赶进度上报节流（TS `CATCHUP_PROGRESS_MS`）：逐块上报会把广播变成新的抖动源。
pub const CATCHUP_PROGRESS_MS: i64 = 200;
/// 回放区间不超过这么大时整段只读一遍、留在内存里，预扫（跨日回退计数）与回放共用（IR2-H-07）。
///
/// 旧实现对回放区间读两遍（预扫一遍切行算 ticks、回放再按块读一遍）；回放区间最多覆盖 64 MiB 的定位
/// 窗口，更大的区间仍分块读两遍，峰值内存有界。
pub const CATCHUP_SINGLE_READ_MAX: u64 = 32 * 1024 * 1024;

#[cfg(test)]
thread_local! {
    /// 单测覆盖 [`CATCHUP_SINGLE_READ_MAX`]（0 = 强制走分块读两遍的路径，失败读者用例要用）。
    static SINGLE_READ_MAX_OVERRIDE: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

/// 本次回放「整段读一遍」的上限（单测可覆盖）。
fn catchup_single_read_max() -> u64 {
    #[cfg(test)]
    if let Some(max) = SINGLE_READ_MAX_OVERRIDE.with(std::cell::Cell::get) {
        return max;
    }
    CATCHUP_SINGLE_READ_MAX
}

/// 我们关心的四个日志文件。
pub const WATCHED_FILES: [&str; 4] = ["Power.log", "LoadingScreen.log", "Decks.log", "Arena.log"];

/// LoadingScreen 的场景切换行（`hm_core::log::loading` 只认这一种），追赶期留给观战兜底（IR-A-02-r1）。
const SCENE_LINE_MARK: &str = "LoadingScreen.OnSceneLoaded()";

/// 四个文件在 [`WATCHED_FILES`]、`LogWatcher` 的 tail 与追赶槽里的下标（顺序 = TS `initSession` 的建表顺序）。
const POWER: usize = 0;
const LOADING: usize = 1;
const DECKS: usize = 2;
const ARENA: usize = 3;

/// 文件是否被截断（TS `logWatcher` 的同名判定）：当前长度 < 已读偏移。
#[must_use]
pub fn is_truncated(size: u64, offset: u64) -> bool {
    size < offset
}

/* ─────────────────────────────── Tail ─────────────────────────────── */

/// 单个文件的 tail 游标。行切分（BOM / CRLF / NUL / 超长行 / 跨块 UTF-8）全托给
/// `hm_core::log::tail::CatchupLineSplitter` 的字节档（超长按 UTF-8 字节判，
/// 与 TS `Tail.read` 的 `lineExceedsBytes(l, MAX_TAIL_LINE_BYTES)` 同口径，CR-58）。
#[derive(Debug)]
pub struct TailState {
    path: PathBuf,
    offset: u64,
    splitter: CatchupLineSplitter,
    /// 本次 stat 到的 mtime（跨文件归并的日期锚）。
    anchor_ms: i64,
    /// 本轮有没有新增内容。
    grew: bool,
    /// 本次读检测到截断（CR-04）：每次 [`TailState::read_new`] 开头清零，截断分支置位。
    /// 不能用 `offset == 0` 推断——截断后同一次读若读到新内容，offset 已经前进了。
    truncated: bool,
    /// 连续读失败次数（ENOENT 不计）。
    failures: u32,
    last_error: Option<String>,
    /// 本次 [`TailState::read_new`] 读失败（ENOENT 不算）：同拍其它文件的行要暂存（B1-15）。
    read_failed: bool,
    /// 跳到文件尾时读不到长度（WCH-09）：下一次读先重试跳尾，不把历史当新行读。
    seek_end_pending: bool,
}

impl TailState {
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        TailState {
            path,
            offset: 0,
            splitter: CatchupLineSplitter::with_byte_limit(0, MAX_TAIL_LINE_BYTES),
            anchor_ms: 0,
            grew: false,
            truncated: false,
            failures: 0,
            last_error: None,
            read_failed: false,
            seek_end_pending: false,
        }
    }

    /// 当前偏移（诊断 / 测试用）。
    #[must_use]
    pub fn offset(&self) -> u64 {
        self.offset
    }

    /// 本次 stat 到的 mtime（归并锚点）。
    #[must_use]
    pub fn anchor_ms(&self) -> i64 {
        self.anchor_ms
    }

    /// 本轮有没有新增内容。
    #[must_use]
    pub fn grew(&self) -> bool {
        self.grew
    }

    #[must_use]
    pub fn failures(&self) -> u32 {
        self.failures
    }

    /// 本次 [`TailState::read_new`] 是否读失败（ENOENT 不算）。
    #[must_use]
    pub fn read_failed(&self) -> bool {
        self.read_failed
    }

    /// 把增量起点钉到已解析的行边界（TS `Tail.seekTo`）。
    pub fn seek_to(&mut self, offset: u64) {
        self.offset = offset;
        self.seek_end_pending = false;
        self.splitter = CatchupLineSplitter::with_byte_limit(offset, MAX_TAIL_LINE_BYTES);
    }

    /// 跳到文件末尾（追赶降级 / 跳过时用）。文件还没生成时从 0 起（之后写出的都是新行）；其他读失败
    /// 保持原偏移、记一次读失败，跳尾留到下一次读重试（WCH-09）：偏移落到 0 会把整份历史当实时行重放。
    pub fn seek_to_end(&mut self) {
        match std::fs::metadata(&self.path) {
            Ok(meta) => self.seek_to(meta.len()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => self.seek_to(0),
            Err(e) => {
                self.seek_end_pending = true;
                self.note_failure(&e);
            }
        }
    }

    fn note_failure(&mut self, e: &std::io::Error) {
        if e.kind() == std::io::ErrorKind::NotFound {
            // 炉石还没生成这个文件是常态，不算故障
            self.failures = 0;
            self.last_error = None;
            return;
        }
        self.failures = self.failures.saturating_add(1);
        self.last_error = Some(error_label(e));
        self.read_failed = true;
    }

    /// 读出新增的完整行。单次最多读 [`MAX_TAIL_READ_BYTES`]，剩下的下一拍继续。
    pub fn read_new(&mut self) -> Vec<String> {
        self.grew = false;
        self.truncated = false;
        self.read_failed = false;
        if self.seek_end_pending {
            self.seek_to_end();
            if self.seek_end_pending {
                return Vec::new();
            }
        }
        let meta = match std::fs::metadata(&self.path) {
            Ok(m) => m,
            Err(e) => {
                self.note_failure(&e);
                return Vec::new();
            }
        };
        self.anchor_ms = mtime_ms(&meta);
        let size = meta.len();
        if is_truncated(size, self.offset) {
            // 炉石重开了同名文件：从头再读，解析器状态由调用方重置
            tracing::info!("[watcher] {} 被截断，从头重读", self.path.display());
            self.seek_to(0);
            self.grew = true;
            self.truncated = true;
        }
        if size == self.offset {
            self.failures = 0;
            self.last_error = None;
            return Vec::new();
        }
        let want = usize::try_from((size - self.offset).min(MAX_TAIL_READ_BYTES)).unwrap_or(0);
        let mut file = match File::open(&self.path) {
            Ok(f) => f,
            Err(e) => {
                self.note_failure(&e);
                return Vec::new();
            }
        };
        if let Err(e) = file.seek(SeekFrom::Start(self.offset)) {
            self.note_failure(&e);
            return Vec::new();
        }
        let mut buf = vec![0u8; want];
        let read = match file.read(&mut buf) {
            Ok(n) => n,
            Err(e) => {
                self.note_failure(&e);
                return Vec::new();
            }
        };
        self.failures = 0;
        self.last_error = None;
        buf.truncate(read);
        let pos = self.offset;
        self.offset += read as u64;
        self.grew = read > 0;
        self.splitter.push(pos, &buf)
    }
}

/// 错误标签（TS `errorLabel`：优先 errno，否则 message）。
fn error_label(e: &std::io::Error) -> String {
    e.raw_os_error()
        .map_or_else(|| e.to_string(), |c| format!("os error {c}"))
}

/// 冷启动追赶 / 整文件重放的失败原因（TD-12）。
///
/// `Display` 与改造前的错误串逐字相同：它进 `Slot::last_error`，随 `hs.logIngestError`
/// 上屏，也是 `--replay` 冒烟的报错行。
#[derive(Debug, thiserror::Error)]
pub enum CatchupError {
    /// 有更新的会话：中止旧日志回放，不消耗文件读取失败预算。
    #[error("日志会话已切换")]
    Cancelled,
    /// 读文件失败：有 errno 时只给 `os error N`（[`error_label`]，避免把本机路径带上屏）。
    #[error("{}", error_label(.0))]
    Read(std::io::Error),
    /// 行首 / 标记扫描失败（`hm_core::log::tail` 的错误原文）。
    #[error("{0}")]
    Scan(hm_core::log::tail::TailError),
    /// `--replay` 指向的 `Power.log` 不存在。
    #[error("读不到 {}", .0.display())]
    MissingPowerLog(PathBuf),
}

/// 每个重放阶段共用的会话检查；一旦作废就不再恢复旧文件。
struct SessionCancellation {
    logs: Option<PathBuf>,
    session: Option<PathBuf>,
    checked_at: Option<std::time::Instant>,
    cancelled: bool,
}

impl SessionCancellation {
    fn new(logs: Option<PathBuf>, session: Option<PathBuf>) -> Self {
        Self {
            logs,
            session,
            checked_at: None,
            cancelled: false,
        }
    }

    fn check(&mut self, force: bool) -> bool {
        if self.cancelled {
            return true;
        }
        let now = std::time::Instant::now();
        if !force
            && self.checked_at.is_some_and(|last| {
                now.duration_since(last) < std::time::Duration::from_millis(POLL_ACTIVE_MS)
            })
        {
            return false;
        }
        self.checked_at = Some(now);
        self.cancelled = self
            .logs
            .as_deref()
            .and_then(find_newest_session_dir)
            .is_some_and(|latest| Some(latest.as_path()) != self.session.as_deref());
        self.cancelled
    }
}

/// 纯扫描器同步运行时也在 IO 分块边界检查取消；Other 避免 read_exact 重试 Interrupted。
struct CancellableReader<'a, R, F> {
    inner: &'a mut R,
    cancelled: F,
}

impl<R: std::io::Read, F: FnMut() -> bool> std::io::Read for CancellableReader<'_, R, F> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if (self.cancelled)() {
            return Err(std::io::Error::other("log session changed"));
        }
        self.inner.read(buf)
    }
}

impl<R: std::io::Seek, F: FnMut() -> bool> std::io::Seek for CancellableReader<'_, R, F> {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        if (self.cancelled)() {
            return Err(std::io::Error::other("log session changed"));
        }
        self.inner.seek(pos)
    }
}

/* ─────────────────────── 读失败时的跨文件暂存 ─────────────────────── */

/// 某个文件读失败时，同拍其它文件已读出的行最多暂存多久（B1-15）。
///
/// 杀软 / 备份软件独占通常几秒；超时照常放行，免得一个一直读不了的文件把其它文件也卡住。
pub const HOLD_ON_READ_FAILURE_MS: i64 = 8_000;

/// 跨文件归并的暂存区（B1-15）：Power / Loading / Decks 任一本拍读失败时，其余文件已读出的行
/// 偏移已前进、不能丢，先攒着，等失败的那个补读成功后一起归并。
///
/// 场景：结算后 Power.log 被独占数秒，期间 LoadingScreen 写出离场——离场先送达会让
/// Tracker 判「对局未结束就离场」、存重连快照并清掉解析器，下一拍 `STATE=COMPLETE` 被丢弃，
/// 这局不出 GameOver、不记战绩。
#[derive(Debug, Default)]
pub struct HeldLines {
    /// `[Power, Loading, Decks]`。
    lines: [Vec<String>; 3],
    since: Option<i64>,
}

impl HeldLines {
    /// 本拍的三路新行进来；返回这一拍该归并的行（暂存时为空）。
    ///
    /// `truncated[i]` 为真时先丢掉该文件已暂存的旧行（文件已重开，旧行属于上一份内容）。
    pub fn take_or_hold(
        &mut self,
        any_failed: bool,
        now: i64,
        fresh: [Vec<String>; 3],
        truncated: [bool; 3],
    ) -> [Vec<String>; 3] {
        for (i, lines) in fresh.into_iter().enumerate() {
            if truncated[i] {
                self.lines[i].clear();
            }
            self.lines[i].extend(lines);
        }
        if any_failed {
            let since = *self.since.get_or_insert(now);
            if now - since < HOLD_ON_READ_FAILURE_MS {
                return Default::default();
            }
        }
        self.since = None;
        std::mem::take(&mut self.lines)
    }

    /// 还有暂存的行。
    #[must_use]
    pub fn is_holding(&self) -> bool {
        self.lines.iter().any(|l| !l.is_empty())
    }
}

/// 本拍的截断集合 → 重置动作（B1-06）。下标同 [`WATCHED_FILES`]（Power / Loading / Decks / Arena）。
///
/// 按文件分别处理：旧实现任一文件（含 Arena / Decks）截断就把 Power / Decks / Loading
/// 三个解析器全清——Decks.log 被外部工具截断重建时，Power 解析器停在 `running = false`，
/// 本局余下行全被忽略、不记录、悬浮层停住。
#[must_use]
pub fn truncation_resets(truncated: [bool; 4]) -> crate::engine::TruncationResets {
    crate::engine::TruncationResets {
        power: truncated[POWER],
        loading: truncated[LOADING],
        decks: truncated[DECKS],
        arena: truncated[ARENA],
    }
}

/* ─────────────────────────── 追赶槽 ─────────────────────────── */

/// 一个文件的冷启动追赶状态（TS `CatchupSlot`）。
#[derive(Debug, Clone, Default)]
struct Slot {
    pending: bool,
    failures: u32,
    first_failure_at: i64,
    last_error: Option<String>,
    degraded: bool,
}

impl Slot {
    fn reset(&mut self) {
        self.pending = true;
        self.failures = 0;
        self.first_failure_at = 0;
        self.last_error = None;
        self.degraded = false;
    }

    /// 记一次失败；用完预算（5 次或 8 s）返回 `true`，调用方跳到文件尾只做增量。
    fn note_failure(&mut self, error: CatchupError, now: i64) -> bool {
        self.failures = self.failures.saturating_add(1);
        self.last_error = Some(error.to_string());
        if self.first_failure_at == 0 {
            self.first_failure_at = now;
        }
        let over = self.failures >= CATCHUP_MAX_FAILURES
            || now - self.first_failure_at >= CATCHUP_FAIL_BUDGET_MS;
        if over {
            self.pending = false;
            self.degraded = true;
        }
        over
    }
}

/* ─────────────────────────── 断点记账 ─────────────────────────── */

/// 日志线程等持久化屏障的上限（WCH-06）：队列已空时只剩正在执行的那一件，等不到就推迟到下一拍。
const CHECKPOINT_BARRIER_WAIT: std::time::Duration = std::time::Duration::from_millis(200);
/// 推迟的保存多久后再试：持久化队列忙时不每拍都去等屏障。
const CHECKPOINT_RETRY_MS: i64 = 1_000;
/// 断点暂停推进 / 保存失败的告警：同一原因首条立刻记，之后每这么久汇总一条（WCH-03 / WCH-06）。
const CHECKPOINT_LOG_SUMMARY_MS: i64 = 10 * 60 * 1000;

/// 投递记账（WCH-04）：有一次没投进引擎就记下；投进去的带回最新的断点事实。
#[derive(Debug, Default)]
struct Delivery {
    undelivered: bool,
    game: Option<CheckpointGame>,
}

impl Delivery {
    fn note(&mut self, out: Ingested) -> bool {
        if out.delivered {
            self.game = Some(out.game);
        } else {
            self.undelivered = true;
        }
        out.changed
    }
}

/// 上次成功保存断点时的持久化收据、丢局累计（WCH-03）与片段写盘失败累计（STO-5）。
/// 都是进程内累计值，只看增量。
#[derive(Debug, Clone, Copy, Default)]
struct SavedReceipt {
    deliver_panics: u64,
    lost_matches: i64,
    snippet_failures: u64,
}

/// 本次保存走到哪一步停下（[`LogWatcher::save_checkpoint`]）。
enum SaveGate {
    /// 持久化队列还忙：稍后再试，不算一次尝试。
    Defer,
    /// 有未落盘的战绩：本次不推进。
    Blocked(&'static str),
    /// 可以推进；带上这次的收据（屏障收据没有持久化线程时为 `None`），保存成功后作为新基线。
    Ready(SavedReceiptUpdate),
}

/// 一次可以推进的保存取得的收据（[`SaveGate::Ready`]）。
struct SavedReceiptUpdate {
    flush: Option<crate::engine_persist::FlushReport>,
    lost_matches: i64,
    snippet_failures: u64,
}

/// 断点暂停推进与保存失败的告警节流（WCH-03 / WCH-06）：同一原因首条立刻记，之后每
/// [`CHECKPOINT_LOG_SUMMARY_MS`] 汇总一条；恢复推进时记一条。
#[derive(Debug, Default)]
struct SaveLog {
    reason: Option<&'static str>,
    since: i64,
    count: u64,
    reported_at: i64,
}

impl SaveLog {
    fn note(&mut self, reason: &'static str, detail: &str, now: i64) {
        if self.reason != Some(reason) {
            *self = SaveLog {
                reason: Some(reason),
                since: now,
                count: 1,
                reported_at: now,
            };
            tracing::warn!("[watcher] 日志断点本次不推进：{reason}{detail}");
            return;
        }
        self.count += 1;
        if now - self.reported_at >= CHECKPOINT_LOG_SUMMARY_MS {
            self.reported_at = now;
            tracing::warn!(
                "[watcher] 日志断点仍未推进：{reason}（{} 分钟内 {} 次）{detail}",
                (now - self.since) / 60_000,
                self.count
            );
        }
    }

    fn saved(&mut self, now: i64) {
        if let Some(reason) = self.reason.take() {
            tracing::info!(
                "[watcher] 日志断点恢复推进（此前：{reason}，持续 {} 秒、{} 次）",
                (now - self.since) / 1000,
                self.count
            );
        }
    }
}

/* ─────────────────────────── LogWatcher ─────────────────────────── */

/// 四文件的 tail 集合 + 会话目录跟踪（TS `LogWatcher`）。
#[derive(Debug)]
pub struct LogWatcher {
    logs_dir: Option<PathBuf>,
    session_dir: Option<PathBuf>,
    /// 当前会话的四个 tail，下标同 [`WATCHED_FILES`]；没有会话时为 `None`。
    tails: Option<[TailState; 4]>,
    /// 四个文件的冷启动追赶槽，下标同 [`WATCHED_FILES`]。
    slots: [Slot; 4],
    /// 追赶期先读进来、等和 Power 行交错发出的 Decks 行。
    pending_decks: Vec<String>,
    pending_decks_anchor: i64,
    /// 追赶第 2 步整读到的 LoadingScreen 场景切换行（已整批交给 Tracker）：Power 回放时再按日志
    /// 时间插进去，只喂观战兜底（IR-A-02-r1）。
    pending_scenes: Vec<String>,
    pending_scenes_anchor: i64,
    last_growth_at: i64,
    progress: Option<CatchupVM>,
    progress_at: i64,
    /// 本次追赶因无法有界确认观战状态而置了守卫，收口时必须配对撤销（L-08）。
    spectate_guard: bool,
    /// 本地偏移（与 Engine 里 Tracker / 竞技场解析器同源）：tail 归并的 mtime 锚点
    /// 必须先换进墙钟帧再与行内本地时刻折日（CR-03）。
    tz: LocalOffset,
    /// 某文件读失败时暂存的其它文件行（B1-15）。
    held: HeldLines,
    /// 成功落盘的日志断点；对局状态不序列化，重启回读最后一局的上下文。
    checkpoint: Option<checkpoint::Checkpoint>,
    replay_floor: Option<u64>,
    checkpoint_attempt_at: i64,
    /// 有一次强制保存（追赶收口 / 对局刚出结果 / 退出）还没走完：不等节流间隔再试（WCH-02）。
    checkpoint_force: bool,
    /// 推迟的保存最早何时再试（持久化队列忙，WCH-06）。
    checkpoint_retry_at: i64,
    /// 本会话有日志动作没投进引擎（WCH-04）：断点不再越过它们，直到换会话 / Power.log 截断。
    undelivered: bool,
    /// 最近一次投递后引擎给出的断点事实（WCH-01 / WCH-02 / STO-5）。
    game: CheckpointGame,
    /// 已确认在战绩存储里的来源键（STO-5，免得每次保存都去存储里查）。
    verified_store_key: Option<String>,
    saved_receipt: SavedReceipt,
    save_log: SaveLog,
    /// 本会话里 Power.log 在对局进行中被截断的次数（每次丢一局；换会话清零）。
    truncated_games: u32,
    /// 「对局中被截断」的告警还挂着：下一局开局或换会话时撤下，次数不清。
    truncated_alert: bool,
}

impl Default for LogWatcher {
    fn default() -> Self {
        Self::new()
    }
}

impl LogWatcher {
    #[must_use]
    pub fn new() -> Self {
        LogWatcher {
            logs_dir: None,
            session_dir: None,
            tails: None,
            slots: Default::default(),
            pending_decks: Vec::new(),
            pending_decks_anchor: 0,
            pending_scenes: Vec::new(),
            pending_scenes_anchor: 0,
            last_growth_at: 0,
            progress: None,
            progress_at: 0,
            spectate_guard: false,
            tz: hm_data::clock::LocalTz::System.local_offset(),
            held: HeldLines::default(),
            checkpoint: None,
            replay_floor: None,
            checkpoint_attempt_at: 0,
            checkpoint_force: false,
            checkpoint_retry_at: 0,
            undelivered: false,
            game: CheckpointGame::default(),
            verified_store_key: None,
            saved_receipt: SavedReceipt::default(),
            save_log: SaveLog::default(),
            truncated_games: 0,
            truncated_alert: false,
        }
    }

    /// 下一拍的间隔（TS `desiredPollMs`）。
    #[must_use]
    pub fn poll_interval_ms(&self, hs_running: bool, now: i64) -> u64 {
        // 刚有增长：即使进程探测滞后，也保持高频以免漏行
        if self.last_growth_at > 0 && now - self.last_growth_at < IDLE_AFTER_MS {
            return POLL_ACTIVE_MS;
        }
        if !hs_running {
            return POLL_IDLE_MS;
        }
        // P2-14：增量读正在失败时 grew 恒 false，按原逻辑会降到 IDLE 轮询——
        // 表现得像「炉石没在跑」。读失败期间保持高频，恢复后第一时间跟上。
        if self.tails.iter().flatten().any(|t| t.failures > 0) {
            return POLL_ACTIVE_MS;
        }
        if self.last_growth_at > 0 && now - self.last_growth_at >= IDLE_AFTER_MS {
            return POLL_IDLE_MS;
        }
        POLL_ACTIVE_MS
    }

    /// 追赶是否还有槽没收口。
    #[must_use]
    pub fn catchup_pending(&self) -> bool {
        self.slots.iter().any(|s| s.pending)
    }

    /// `hs.logIngestError` 的 watcher 那一半（TS `get ingestError()`）。
    #[must_use]
    pub fn ingest_error(&self) -> Option<String> {
        let mut parts: Vec<String> = Vec::new();
        for (name, s) in WATCHED_FILES.iter().zip(&self.slots) {
            if s.degraded {
                let e = s.last_error.as_deref().unwrap_or("read failed");
                parts.push(format!("{name}: {e} ×{}, catchup skipped", s.failures));
            }
        }
        for (name, t) in WATCHED_FILES.iter().zip(self.tails.iter().flatten()) {
            if t.failures >= INCREMENTAL_READ_ALERT_FAILURES {
                let e = t.last_error.as_deref().unwrap_or("read failed");
                parts.push(format!(
                    "{name}: {e} ×{}, incremental read failing",
                    t.failures
                ));
            }
        }
        if self.truncated_alert {
            parts.push(format!(
                "{}: truncated mid-game ×{}, game not recorded",
                WATCHED_FILES[POWER], self.truncated_games
            ));
        }
        (!parts.is_empty()).then(|| parts.join("; "))
    }

    /// `hs.logIngestIssues` 的 watcher 那一半（IR-E-05）：与 [`LogWatcher::ingest_error`] 同源，
    /// 但不拼句子——渲染层按 i18n 说，读失败原因（`os error N` 等）只进悬停提示。
    #[must_use]
    pub fn ingest_issues(&self) -> Vec<hm_core::types::IngestIssue> {
        use hm_core::types::{IngestIssue, IngestIssueKind};
        let mut out = Vec::new();
        for (name, s) in WATCHED_FILES.iter().zip(&self.slots) {
            if s.degraded {
                out.push(IngestIssue {
                    kind: IngestIssueKind::CatchupSkipped,
                    n: i64::from(s.failures),
                    file: Some((*name).to_string()),
                    detail: s.last_error.clone(),
                });
            }
        }
        for (name, t) in WATCHED_FILES.iter().zip(self.tails.iter().flatten()) {
            if t.failures >= INCREMENTAL_READ_ALERT_FAILURES {
                out.push(IngestIssue {
                    kind: IngestIssueKind::ReadFailing,
                    n: i64::from(t.failures),
                    file: Some((*name).to_string()),
                    detail: t.last_error.clone(),
                });
            }
        }
        if self.truncated_alert {
            out.push(IngestIssue {
                kind: IngestIssueKind::TruncatedMidGame,
                n: i64::from(self.truncated_games),
                file: Some(WATCHED_FILES[POWER].to_string()),
                detail: None,
            });
        }
        out
    }

    fn begin_phase(&mut self, phase: CatchupPhase, total: u64) {
        self.progress = Some(CatchupVM {
            phase,
            bytes_done: 0,
            bytes_total: i64::try_from(total).unwrap_or(i64::MAX),
        });
        self.progress_at = 0;
    }

    fn note_chunk(&mut self, bytes: u64) {
        if let Some(p) = self.progress.as_mut() {
            let add = i64::try_from(bytes).unwrap_or(0);
            p.bytes_done = (p.bytes_done + add).min(p.bytes_total);
        }
    }

    /// 200 ms 节流地把进度写进引擎；`force` 用于首帧与清空。
    fn publish_progress<R: Runtime>(&mut self, app: &AppHandle<R>, force: bool) {
        let now = crate::logging::now_ms();
        if !force && now - self.progress_at < CATCHUP_PROGRESS_MS {
            return;
        }
        self.progress_at = now;
        let p = self.progress.clone();
        self.feed(app, LogInput::Progress(p));
        crate::bus::broadcast(app);
    }

    /// 当前会话里下标为 `idx`（同 [`WATCHED_FILES`]）的 tail；只在建立会话之后调用。
    fn tail(&mut self, idx: usize) -> &mut TailState {
        &mut self.tails.as_mut().expect("会话已建立")[idx]
    }

    /// 当前会话的 Power.log tail；没有会话时为 `None`。
    fn power_tail(&self) -> Option<&TailState> {
        self.tails.as_ref().map(|tails| &tails[POWER])
    }

    /// 投一次日志动作，返回是否需要广播；投递结果记进断点账（WCH-04）。
    fn feed<R: Runtime>(&mut self, app: &AppHandle<R>, input: LogInput) -> bool {
        let mut delivery = Delivery::default();
        let changed = delivery.note(ingest(app, input));
        self.absorb(delivery);
        changed
    }

    fn absorb(&mut self, delivery: Delivery) {
        if let Some(game) = delivery.game {
            self.game = game;
        }
        if delivery.undelivered && !self.undelivered {
            self.undelivered = true;
            tracing::warn!(
                "[watcher] 有日志动作没能交给引擎（未装配或已停止）：本会话的日志断点不再推进"
            );
        }
    }

    /* ────────────────────── 会话 ────────────────────── */

    /// 日志根不可读：解绑（TS `detachSession`）。
    fn detach<R: Runtime>(&mut self, app: &AppHandle<R>) {
        self.logs_dir = None;
        self.pending_decks.clear();
        self.pending_decks_anchor = 0;
        self.pending_scenes.clear();
        self.pending_scenes_anchor = 0;
        self.progress = None;
        if self.session_dir.take().is_none() {
            return;
        }
        self.tails = None;
        for s in &mut self.slots {
            s.pending = false;
        }
        self.feed(app, LogInput::Detach(crate::logging::now_ms()));
        ctx_set_logs_dir(app, None);
        crate::bus::broadcast(app);
    }

    /// 切到新的会话目录（TS `initSession`）。
    fn init_session<R: Runtime>(&mut self, app: &AppHandle<R>, dir: &Path) {
        tracing::info!("[watcher] 切换会话目录：{}", dir.display());
        self.session_dir = Some(dir.to_path_buf());
        self.tails = Some(WATCHED_FILES.map(|n| TailState::new(dir.join(n))));
        // 上一会话的追赶必须先作废，否则旧 fd 的分块还会往新会话里喷行
        self.cancel_catchup(app);
        for s in &mut self.slots {
            s.reset();
        }
        self.pending_decks.clear();
        self.pending_decks_anchor = 0;
        self.pending_scenes.clear();
        self.pending_scenes_anchor = 0;
        self.held = HeldLines::default();
        self.checkpoint = None;
        self.replay_floor = None;
        self.checkpoint_attempt_at = 0;
        self.checkpoint_force = false;
        self.checkpoint_retry_at = 0;
        self.undelivered = false;
        self.game = CheckpointGame::default();
        self.verified_store_key = None;
        self.truncated_games = 0;
        self.truncated_alert = false;
        self.last_growth_at = crate::logging::now_ms();

        let power_anchor = std::fs::metadata(dir.join("Power.log"))
            .map(|m| mtime_ms(&m))
            .unwrap_or(0);
        let arena_anchor = arena_session_anchor(dir);
        let key = dir.to_string_lossy().into_owned();
        // 换会话要先把竞技场 contains 静默窗收掉（在 `Ctx` 锁之外调）
        if let Some(ctx) = app.try_state::<AppContext>() {
            ctx.stores().cancel_arena_contains();
            self.rebase_saved_receipt(app, &ctx);
        }
        if let Some(tz) = app.try_state::<AppContext>().and_then(|ctx| {
            ctx.engine()
                .reset_session(key.clone(), power_anchor, arena_anchor)
        }) {
            // tail 归并 / 追赶交错与 Tracker、竞技场解析器同一份偏移（A1-06 / B1-14）
            self.tz = tz;
        }
        ctx_set_logs_dir(app, Some(key));
        crate::bus::broadcast(app);
    }

    /// 作废在途追赶并配对观战守卫（TS `cancelCatchup` + `catchupPowerLog` 的 finally）。
    fn cancel_catchup<R: Runtime>(&mut self, app: &AppHandle<R>) {
        if self.spectate_guard {
            self.spectate_guard = false;
            self.feed(app, LogInput::SpectateGuard(false));
        }
        self.progress = None;
    }

    /* ────────────────────── 一拍 ────────────────────── */

    /// 轮询一拍。返回是否需要广播。
    pub async fn tick<R: Runtime>(&mut self, app: &AppHandle<R>) {
        let Some(logs) = resolve_logs_dir(app) else {
            self.detach(app);
            return;
        };
        self.logs_dir = Some(logs.clone());
        let Some(latest) = find_newest_session_dir(&logs) else {
            self.detach(app);
            return;
        };
        if self.session_dir.as_deref() != Some(latest.as_path()) {
            self.init_session(app, &latest);
            return; // 本拍不做增量读
        }
        // 追赶未全部收口前不做增量读：每个文件都有失败预算，等待有界
        if self.catchup_pending() {
            self.run_catchup(app).await;
            return;
        }
        self.incremental(app);
    }

    /// 增量读（TS `tickInner` 的后半段）。
    fn incremental<R: Runtime>(&mut self, app: &AppHandle<R>) {
        let was_ended = self.game.ended;
        let Some(tails) = self.tails.as_mut() else {
            return;
        };
        let decks_fresh = tails[DECKS].read_new();
        let loading_fresh = tails[LOADING].read_new();
        let arena_lines = tails[ARENA].read_new();
        let power_fresh = tails[POWER].read_new();
        let resets = truncation_resets([
            tails[POWER].truncated,
            tails[LOADING].truncated,
            tails[DECKS].truncated,
            tails[ARENA].truncated,
        ]);
        // 归并只在「同一拍都读成功」时成立；有文件读失败就先暂存其余两路
        let any_failed = [POWER, LOADING, DECKS]
            .iter()
            .any(|&i| tails[i].read_failed);
        let grew = tails.iter().any(TailState::grew);
        let [pa, la, da] = [POWER, LOADING, DECKS].map(|i| tails[i].anchor_ms);
        let truncated = resets.any();
        // 引擎事实是上一拍投递之后的：本拍的截断还没交给引擎
        let game_running = engine_game_running(app);
        if self.truncated_alert && game_running {
            self.truncated_alert = false;
        }
        if resets.power {
            // 新文件里是这一局的后半段、没有 CREATE_GAME，重置之后这一局接不上
            if game_running {
                self.truncated_games += 1;
                self.truncated_alert = true;
                tracing::warn!(
                    "[watcher] Power.log 在对局进行中被截断：这一局无法记录（本会话第 {} 局）",
                    self.truncated_games
                );
            }
            // 重开的 Power.log 从头读：旧内容的断点、未投递记账与存储确认一并作废
            self.checkpoint = None;
            self.replay_floor = Some(0);
            self.checkpoint_attempt_at = 0;
            self.undelivered = false;
            self.verified_store_key = None;
            if let Some(ctx) = app.try_state::<AppContext>() {
                self.rebase_saved_receipt(app, &ctx);
            }
        }
        let now = crate::logging::now_ms();
        let [power_lines, loading_lines, decks_lines] = self.held.take_or_hold(
            any_failed,
            now,
            [power_fresh, loading_fresh, decks_fresh],
            [resets.power, resets.loading, resets.decks],
        );
        if grew {
            self.last_growth_at = crate::logging::now_ms();
        }
        let watcher_error = self.ingest_error();
        let watcher_issues = self.ingest_issues();

        // `set_log_anchor` 仍给 epoch；归并在墙钟帧里折日（CR-03，见 `merge_poll_batches`）
        let batches = merge_poll_batches(
            &self.tz,
            PollLines {
                power: &power_lines,
                loading: &loading_lines,
                decks: &decks_lines,
            },
            [pa, la, da],
        );
        if batches.is_empty() && arena_lines.is_empty() && !truncated {
            // 无新行：仅在 `hs.logIngestError` 变化时才广播（IR-D-01：与上次交给驱动方的值比，
            // 不只比同一拍前后——解析计数 / GAMEPLAY 无事件告警按时间到点的翻转也要推帧）
            let changed = self.feed(
                app,
                LogInput::IngestStatus {
                    error: watcher_error,
                    issues: watcher_issues,
                    now,
                },
            );
            if changed {
                crate::bus::broadcast(app);
            }
            self.save_checkpoint(app, false);
            return;
        }
        let changed = self.feed(
            app,
            LogInput::Poll {
                resets,
                error: watcher_error,
                issues: watcher_issues,
                anchor: pa,
                arena: arena_lines,
                batches,
                now,
            },
        );
        // 落库链在锁外（战绩 / 竞技场事件 / 开局码都在这一步真正进存储）
        let drained = crate::drain::drain_engine(app);
        if changed || drained {
            crate::bus::broadcast(app);
        }
        // WCH-02：结果从无到有时立即保存，不等节流——离场与结算清场随后就会清掉结果
        if self.game.ended && !was_ended {
            self.checkpoint_force = true;
        }
        self.save_checkpoint(app, false);
    }

    /* ────────────────────── 冷启动追赶 ────────────────────── */

    /// TS `runInitialCatchup`：顺序 decks（只读不发）→ loading → arena → power。
    async fn run_catchup<R: Runtime>(&mut self, app: &AppHandle<R>) {
        let now = crate::logging::now_ms();
        // Loading / Arena 也能改变引擎；从首个历史输入之前就隔离对局快照。
        if self.slots[POWER].pending && self.progress.is_none() {
            self.begin_phase(CatchupPhase::Scan, 0);
            self.publish_progress(app, true);
        }
        // 1. Decks：整读但**不发**，留着和 Power 行交错
        if self.slots[DECKS].pending {
            match self.read_whole(DECKS) {
                Ok(lines) => {
                    self.pending_decks = lines;
                    self.pending_decks_anchor = self.tail(DECKS).anchor_ms;
                    self.slots[DECKS].pending = false;
                }
                Err(e) => {
                    if self.slots[DECKS].note_failure(e, now) {
                        self.tail(DECKS).seek_to_end();
                        self.pending_decks.clear();
                    }
                    return;
                }
            }
        }
        // 2. LoadingScreen：整读并整批发（离场事件须先于对局回放）
        if self.slots[LOADING].pending {
            match self.read_whole(LOADING) {
                Ok(lines) => {
                    if !lines.is_empty() {
                        self.feed(app, LogInput::Loading(lines.clone()));
                    }
                    // 场景切换行留一份：Power 回放时按日志时间插进去，只喂观战兜底（IR-A-02-r1）
                    self.pending_scenes = lines
                        .into_iter()
                        .filter(|l| l.contains(SCENE_LINE_MARK))
                        .collect();
                    self.pending_scenes_anchor = self.tail(LOADING).anchor_ms;
                    self.slots[LOADING].pending = false;
                }
                Err(e) => {
                    if self.slots[LOADING].note_failure(e, now) {
                        self.tail(LOADING).seek_to_end();
                    }
                    return;
                }
            }
        }
        // 3. Arena：与 power/decks/loading 无顺序依赖
        if self.slots[ARENA].pending {
            match self.read_whole(ARENA) {
                Ok(lines) => {
                    if !lines.is_empty() {
                        self.feed(app, LogInput::Arena { lines, now });
                        crate::drain::drain_engine(app);
                    }
                    self.slots[ARENA].pending = false;
                }
                Err(e) => {
                    if self.slots[ARENA].note_failure(e, now) {
                        self.tail(ARENA).seek_to_end();
                    }
                }
            }
        }
        // 4. Power：前两个收口后才开始（离场事件顺序约束）
        if self.slots[POWER].pending && !self.slots[DECKS].pending && !self.slots[LOADING].pending {
            if let Err(e) = self.catchup_power(app).await {
                if matches!(e, CatchupError::Cancelled) {
                    tracing::info!("[watcher] 检测到新会话，已中止旧日志追赶");
                    return;
                }
                if self.slots[POWER].note_failure(e, now) {
                    self.tail(POWER).seek_to_end();
                    self.finish_catchup(app);
                }
            }
        }
    }

    /// 整读一个小文件（TS `readCatchupWholeFile`）：超 8 MiB 只取尾部。
    fn read_whole(&mut self, idx: usize) -> Result<Vec<String>, CatchupError> {
        let path = self.tail(idx).path.clone();
        let meta = match std::fs::metadata(&path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.tail(idx).seek_to(0);
                return Ok(Vec::new());
            }
            Err(e) => return Err(CatchupError::Read(e)),
        };
        self.tail(idx).anchor_ms = mtime_ms(&meta);
        let size = meta.len();
        let mut file = File::open(&path).map_err(CatchupError::Read)?;
        let hinted = tail::whole_catchup_start(size, MAX_WHOLE_CATCHUP_BYTES);
        let start = if hinted == 0 {
            0
        } else {
            tail::find_line_start(&mut file, hinted, hinted.saturating_sub(64 * 1024))
                .map_err(CatchupError::Scan)?
                .unwrap_or(hinted)
        };
        file.seek(SeekFrom::Start(start))
            .map_err(CatchupError::Read)?;
        let mut buf = Vec::new();
        file.read_to_end(&mut buf).map_err(CatchupError::Read)?;
        let mut splitter = CatchupLineSplitter::new(start, MAX_CATCHUP_LINE_CHARS);
        let lines = splitter.push(start, &buf);
        self.tail(idx).seek_to(splitter.line_boundary().max(start));
        Ok(lines)
    }

    /// TS `catchupPowerLog`：定位回放起点，再分块回放。
    async fn catchup_power<R: Runtime>(&mut self, app: &AppHandle<R>) -> Result<(), CatchupError> {
        let path = self.tail(POWER).path.clone();
        let meta = match std::fs::metadata(&path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // 启动时日志尚未创建，后续增量读取也要能够建立断点。
                return self.skip_power(app, 0);
            }
            Err(e) => return Err(CatchupError::Read(e)),
        };
        let size = meta.len();
        let power_anchor = mtime_ms(&meta);
        self.tail(POWER).anchor_ms = power_anchor;
        let mut file = File::open(&path).map_err(CatchupError::Read)?;
        let mut cancellation =
            SessionCancellation::new(self.logs_dir.clone(), self.session_dir.clone());
        let usable = self.usable_checkpoint(app, &mut file, size, &mut cancellation);
        if cancellation.check(true) {
            return Err(CatchupError::Cancelled);
        }
        let (saved, skipped_from) = usable.map_err(CatchupError::Scan)?;
        let resume = saved.as_ref().and_then(checkpoint::Checkpoint::game);
        let located = if let Some(saved) = saved {
            tracing::info!(
                "[watcher] 命中日志断点：已处理 {}，对局恢复起点 {}，回读 {} 字节，新增 {} 字节",
                saved.consumed,
                saved.replay_start,
                saved.consumed - saved.replay_start,
                size - saved.consumed
            );
            let start = saved.replay_start;
            self.checkpoint = Some(saved);
            Ok(Some(tail::PowerCatchupStart {
                line_start: start,
                create_games: 0,
            }))
        } else {
            self.checkpoint = None;
            // 正扫窗口内**全部** CREATE_GAME 取最早一局（L1）；没有就回退 GameState 的
            // `GameEntity` 定义行（powerLog 会合成伪对局，不记战绩）。定位口径见 `tail`（CR-05）。
            // 逐块推进「扫描」进度（C1-07：64 MiB 窗口约 0.5 s，旧实现整段不可见、进度一步跳满）
            let scan_min = size.saturating_sub(MAX_REVERSE_SCAN_BYTES);
            self.begin_phase(CatchupPhase::Scan, size - scan_min);
            self.publish_progress(app, true);
            tail::locate_power_catchup_start_with(
                &mut CancellableReader {
                    inner: &mut file,
                    cancelled: || cancellation.check(false),
                },
                size,
                scan_min,
                &mut |n| {
                    self.note_chunk(n);
                    self.publish_progress(app, false);
                },
            )
        };
        if cancellation.check(true) {
            return Err(CatchupError::Cancelled);
        }
        let located = located.map_err(CatchupError::Scan)?;
        self.publish_progress(app, false);
        tokio::task::yield_now().await;
        let Some(tail::PowerCatchupStart {
            line_start,
            create_games,
        }) = located
        else {
            // 文件末尾可能正在写第一条 CREATE_GAME，保留半行给增量读取完成。
            let boundary = tail::find_line_start(
                &mut file,
                size,
                size.saturating_sub(MAX_TAIL_LINE_BYTES as u64),
            )
            .map_err(CatchupError::Scan)?
            .unwrap_or(size);
            note_skipped_replay(skipped_from, boundary);
            return self.skip_power(app, boundary);
        };
        note_skipped_replay(skipped_from, line_start);
        self.replay_floor = Some(line_start);
        if line_start == size {
            return self.skip_power(app, size);
        }

        // 观战守卫：回放前一次反扫观战标记（L-08：finally 无条件配对）；
        // 交回场景交错的时间边界（IR-A-02-r2 / r3）
        let scene_boundary = self
            .replay_spectate_marker(
                app,
                &mut CancellableReader {
                    inner: &mut file,
                    cancelled: || cancellation.check(false),
                },
                line_start,
            )
            .await;
        if cancellation.check(true) {
            // 观战标记行可能已进解析器：同一会话下一拍重试时要从干净的追赶状态开始（WCH-05）
            self.feed(app, LogInput::RestartCatchup);
            return Err(CatchupError::Cancelled);
        }
        let scene_boundary = scene_boundary?;
        if let Some(identity) = resume {
            // WCH-01：恢复起点若是同一局重打的 CREATE_GAME，回放出的重连开局沿用断线前的来源键
            self.feed(app, LogInput::ResumeGame(identity));
        }

        tracing::info!(
            "[watcher] 冷启动追赶：{} 从 {line_start} 起回放 {} 字节（历史扫描 {} 局，断点增量 {}）",
            path.display(),
            size - line_start,
            create_games,
            self.checkpoint.is_some()
        );
        self.begin_phase(CatchupPhase::Replay, size - line_start);
        self.publish_progress(app, true);
        let boundary = self
            .replay_power(
                app,
                &mut file,
                ReplayRange {
                    start: line_start,
                    end: size,
                },
                power_anchor,
                scene_boundary.as_deref(),
            )
            .await?;
        self.tail(POWER).seek_to(boundary.max(line_start));
        self.finish_catchup(app);
        Ok(())
    }

    /// 读日志断点（R10）并确认它还能用：文件身份与前缀指纹（[`checkpoint::Checkpoint::load`]）、
    /// 战绩存储里还有断点之前落库的最近一局（STO-5：恢复备份 / 清除战绩会把它换掉）、补读量在
    /// 有界窗口之内（WCH-03）。
    ///
    /// 交回能用的断点；补读超出窗口时另交回断点的恢复起点，调用方改走有界历史追赶后记下跳过的一段。
    fn usable_checkpoint<R: Runtime>(
        &mut self,
        app: &AppHandle<R>,
        file: &mut File,
        size: u64,
        cancellation: &mut SessionCancellation,
    ) -> Result<(Option<checkpoint::Checkpoint>, Option<u64>), tail::TailError> {
        let Some((ctx, session)) = app.try_state::<AppContext>().zip(self.session_dir.clone())
        else {
            return Ok((None, None));
        };
        let checkpoint_path = ctx.paths().user_data.join(checkpoint::FILE_NAME);
        let saved = match checkpoint::Checkpoint::load(&checkpoint_path, &session, file) {
            Ok(Some(saved)) => saved,
            Ok(None) => return Ok((None, None)),
            Err(error) => {
                tracing::info!("[watcher] 日志断点不可用，回退有界历史追赶：{error}");
                return Ok((None, None));
            }
        };
        if saved.store_key().is_some_and(|key| {
            ctx.stores()
                .matches()
                .find_record(&format!("source:{key}"))
                .is_none()
        }) {
            tracing::info!(
                "[watcher] 日志断点之前落库的最近一局已不在战绩存储里（恢复过备份或清除过战绩），回退有界历史追赶"
            );
            return Ok((None, None));
        }
        // WCH-03：断点冻结过时，它之后可能积了整个会话的日志；超出历史窗口或局数上限就不整段重放
        let pending = size.saturating_sub(saved.replay_start);
        let over = if pending > MAX_REVERSE_SCAN_BYTES {
            true
        } else {
            self.begin_phase(CatchupPhase::Scan, pending);
            self.publish_progress(app, true);
            let games = tail::scan_marker_offsets_with(
                &mut CancellableReader {
                    inner: &mut *file,
                    cancelled: || cancellation.check(false),
                },
                size,
                tail::CREATE_GAME_MARK,
                saved.replay_start,
                tail::MAX_CATCHUP_CREATE_GAMES + 1,
                &mut |n| {
                    self.note_chunk(n);
                    self.publish_progress(app, false);
                },
            )?;
            games.len() > tail::MAX_CATCHUP_CREATE_GAMES
        };
        if over {
            tracing::warn!(
                "[watcher] 日志断点之后待补读 {pending} 字节，超出有界窗口（{} MiB / {} 局）：改走有界历史追赶",
                MAX_REVERSE_SCAN_BYTES / (1024 * 1024),
                tail::MAX_CATCHUP_CREATE_GAMES
            );
            return Ok((None, Some(saved.replay_start)));
        }
        Ok((Some(saved), None))
    }

    /// 窗口内没有任何对局标记：跳到文件尾，只发存量 Decks（TS `finishSkip`）。
    fn skip_power<R: Runtime>(
        &mut self,
        app: &AppHandle<R>,
        size: u64,
    ) -> Result<(), CatchupError> {
        self.replay_floor = Some(size);
        self.tail(POWER).seek_to(size);
        self.finish_catchup(app);
        Ok(())
    }

    /// TS `streamCatchupPower`：64 KiB 分块回放，Decks 行按日志时间插进去。
    ///
    /// `scene_boundary`：场景交错的时间边界（[`CatchupScenes::boundary`]，IR-A-02-r2 / r3）。
    ///
    /// 失败或会话取消时 Decks 整份放回、作废引擎里的追赶状态，下次从头重放；最后一块之后再强制核对
    /// 一次会话，避免刚换会话就发布旧会话的最终对局。
    async fn replay_power<R: Runtime>(
        &mut self,
        app: &AppHandle<R>,
        file: &mut File,
        range: ReplayRange,
        power_anchor: i64,
        scene_boundary: Option<&str>,
    ) -> Result<u64, CatchupError> {
        // 盘上已有片段的旧局追赶时不开流式压缩（目录在日志线程上列一次，引擎线程不做 IO）
        if let Some(ctx) = app.try_state::<AppContext>() {
            let stems = hm_data::matches::snippet::existing_snippet_stems(
                &hm_data::matches::snippet::snippet_dir(&ctx.stores().paths().user_data),
            );
            self.feed(app, LogInput::SnippetSkips(stems));
            self.rebase_saved_receipt(app, &ctx);
        }
        let mut decks: Vec<String> = std::mem::take(&mut self.pending_decks);
        // 场景行借出来（回调要可变借 self 报进度）；失败重试还要用，回放完原样放回
        let scene_lines: Vec<String> = std::mem::take(&mut self.pending_scenes);
        let scenes = CatchupScenes {
            lines: &scene_lines,
            anchor: self.pending_scenes_anchor,
            boundary: scene_boundary,
        };
        let tz = self.tz.clone();
        let mut cancellation =
            SessionCancellation::new(self.logs_dir.clone(), self.session_dir.clone());
        let mut delivery = Delivery::default();
        let result = replay_power_stream_controlled(
            file,
            range,
            &mut decks,
            scenes,
            ReplayClock {
                tz: &tz,
                decks_anchor: self.pending_decks_anchor,
                power_anchor,
            },
            ReplayCallbacks {
                feed: &mut |out| {
                    delivery.note(ingest(
                        app,
                        match out {
                            ReplayOut::DayHint(hint) => LogInput::DayHint(hint),
                            ReplayOut::Batches(batches) => LogInput::CatchupBatches {
                                anchor: power_anchor,
                                batches,
                            },
                            ReplayOut::RestDecks(rest) => LogInput::Decks(rest),
                        },
                    ));
                },
                on_chunk: &mut |bytes| {
                    self.note_chunk(bytes);
                    self.publish_progress(app, false);
                },
                cancelled: &mut || cancellation.check(false),
            },
        )
        .await;
        self.absorb(delivery);
        self.pending_scenes = scene_lines;
        let result = result.and_then(|boundary| {
            if cancellation.check(true) {
                Err(CatchupError::Cancelled)
            } else {
                Ok(boundary)
            }
        });
        if result.is_err() {
            // CR-07：Decks 整份放回、下次从头重试；A1-02：解析器与 Tracker 的追赶状态
            // （日期游标、在途对局）一起作废，重放才与首轮逐位同构。会话取消同样处理（WCH-05）：
            // 新会话目录可能随即消失，下一拍仍回放这一份日志；只是不计失败预算
            self.pending_decks = decks;
            self.feed(app, LogInput::RestartCatchup);
        }
        result
    }

    /// TS `replaySpectateMarker`：回放起点之前最近的观战标记（口径见 `tail::plan_catchup_spectate`：
    /// B1-01 反扫窗口以回放起点为准、B1-02 按 hslog token 判进出）。
    ///
    /// 返回场景交错的时间边界（[`CatchupScenes::boundary`]，IR-A-02-r2 / r3）：重放了观战标记时是
    /// 那一行；挂守卫时是反扫窗口下界之后的第一行（窗口里确认过没有观战标记，此后从自己排队的界面
    /// 进对局即可撤守卫）；照常补记（`Clear`）时不需要。
    async fn replay_spectate_marker<R: Runtime, F: std::io::Read + std::io::Seek>(
        &mut self,
        app: &AppHandle<R>,
        file: &mut F,
        line_start: u64,
    ) -> Result<Option<String>, CatchupError> {
        let plan = tail::plan_catchup_spectate(file, line_start, MAX_REVERSE_SCAN_BYTES)
            .map_err(CatchupError::Scan)?;
        tokio::task::yield_now().await;
        Ok(match plan {
            tail::CatchupSpectate::Clear => None,
            tail::CatchupSpectate::Guard => {
                // 更老的观战状态无法在有界窗口内确认：禁用本次 catchup 记战绩，直到窗口之内
                // 从自己排队的界面进对局（IR-A-02-r3）
                self.spectate_guard = true;
                self.feed(app, LogInput::SpectateGuard(true));
                let (floor, _) = tail::catchup_spectate_window(line_start, MAX_REVERSE_SCAN_BYTES);
                // 边界读不到只是退回「首批 Power」为界（照旧整次不补记），不值得让追赶失败重来
                let boundary =
                    first_timed_line_after(file, floor, line_start).unwrap_or_else(|e| {
                        tracing::debug!("[watcher] 读反扫窗口下界那一行失败：{}", error_label(&e));
                        None
                    });
                tracing::info!(
                    "[watcher] 冷启动追赶：回放起点之前 {} MiB 内没有观战标记，挂追赶守卫（{}）",
                    MAX_REVERSE_SCAN_BYTES / (1024 * 1024),
                    if boundary.is_some() {
                        "窗口之内自己排队进的对局照常补记"
                    } else {
                        "窗口下界读不到时间，本次追赶不补记"
                    }
                );
                boundary
            }
            tail::CatchupSpectate::Replay(line) => {
                // 真实观战进入行：作为追赶的**开头**重放一行
                self.feed(app, LogInput::Power(vec![line.clone()]));
                Some(line)
            }
        })
    }

    /// 追赶收口（TS `power-catchup-end` + 守卫配对 + 进度清空）。
    ///
    /// 记一行 INFO：L1 的「追赶花了多久 / 停在哪个偏移」在真机排查时是第一手证据。
    ///
    /// FinishCatchup 会清掉已结束对局；断点要的「已结束」是引擎的粘性信号（WCH-02），随回包交回，
    /// 不受清场影响，重启时不再重放最后一场已结束对局。
    fn finish_catchup<R: Runtime>(&mut self, app: &AppHandle<R>) {
        tracing::info!(
            "[watcher] 追赶收口，Power.log 续读偏移 {}",
            self.power_tail().map_or(0, TailState::offset)
        );
        self.slots[POWER].pending = false;
        let guard = std::mem::replace(&mut self.spectate_guard, false);
        let rest: Vec<String> = std::mem::take(&mut self.pending_decks);
        self.pending_decks_anchor = 0;
        self.pending_scenes.clear();
        self.pending_scenes_anchor = 0;
        self.progress = None;
        let error = self.ingest_error();
        let issues = self.ingest_issues();
        self.feed(
            app,
            LogInput::FinishCatchup {
                rest,
                guard,
                error,
                issues,
            },
        );
        // 追赶期攒下的战绩 / 竞技场事件一次投完（`catchup = true`，去重靠 sourceKey）
        crate::drain::drain_engine(app);
        self.save_checkpoint(app, true);
        self.progress_at = 0;
        crate::bus::broadcast(app);
    }

    /// 日志线程看到退出时最后保存一次（WCH-04）。引擎还在收输入时与平时同样过屏障；
    /// 引擎已停（退出流程正在排空）时跳过：这时越过的行不能保证都已落盘。
    pub fn save_on_exit<R: Runtime>(&mut self, app: &AppHandle<R>) {
        self.save_checkpoint(app, true);
    }

    /// 只在已完整消费且战绩已落盘后推进；写失败保留旧断点，最多多重放，不跳过未保存对局。
    ///
    /// `force` 跳过 10 秒节流（追赶收口、对局刚出结果、退出）。持久化队列忙时推迟到稍后再试，
    /// 不在日志线程上等屏障（WCH-06）；推迟的强制保存不等节流间隔。
    fn save_checkpoint<R: Runtime>(&mut self, app: &AppHandle<R>, force: bool) {
        let force = force || self.checkpoint_force;
        if !self.checkpoint_ready() {
            return;
        }
        let Some(consumed) = self.unsaved_boundary() else {
            self.checkpoint_force = false;
            return;
        };
        let now = crate::logging::now_ms();
        if now < self.checkpoint_retry_at
            || (!force
                && now.saturating_sub(self.checkpoint_attempt_at) < checkpoint::SAVE_INTERVAL_MS)
        {
            self.checkpoint_force = force;
            return;
        }
        let Some(ctx) = app.try_state::<AppContext>() else {
            return;
        };
        // 退出时引擎已停：此后的行没有交给引擎（WCH-04）
        if ctx.engine().is_stopped() {
            return;
        }
        let receipt = match self.durable_gate(app, &ctx) {
            SaveGate::Defer => {
                self.checkpoint_force = force;
                self.checkpoint_retry_at = now + CHECKPOINT_RETRY_MS;
                return;
            }
            SaveGate::Blocked(reason) => {
                self.checkpoint_force = false;
                self.checkpoint_attempt_at = now;
                self.save_log.note(reason, "", now);
                return;
            }
            SaveGate::Ready(receipt) => receipt,
        };
        self.checkpoint_force = false;
        self.checkpoint_attempt_at = now;
        match self.write_checkpoint(&ctx, consumed) {
            Ok(saved) => {
                tracing::info!(
                    "[watcher] 日志断点已保存：位置 {}，对局恢复起点 {}",
                    saved.consumed,
                    saved.replay_start
                );
                self.checkpoint = Some(saved);
                self.saved_receipt = SavedReceipt {
                    deliver_panics: receipt
                        .flush
                        .map_or(self.saved_receipt.deliver_panics, |r| r.deliver_panics),
                    lost_matches: receipt.lost_matches,
                    snippet_failures: receipt.snippet_failures,
                };
                self.save_log.saved(now);
            }
            Err(error) => {
                self.save_log
                    .note("断点写入失败，保留旧断点", &format!("：{error}"), now);
            }
        }
    }

    /// 能不能谈断点：追赶已收口、本会话的行都交给了引擎、Power.log 没有降级或读失败、没有暂存行。
    /// 小日志各有有界整读，它们降级不影响 Power 断点（WCH-03）。
    fn checkpoint_ready(&self) -> bool {
        !self.catchup_pending()
            && !self.undelivered
            && !self.slots[POWER].degraded
            && !self.power_tail().is_some_and(TailState::read_failed)
            && !self.held.is_holding()
    }

    /// 还没写进断点的完整行边界；与上一份断点相同（旧局是否结束也已反映）时为 `None`。
    fn unsaved_boundary(&self) -> Option<u64> {
        self.replay_floor?;
        self.session_dir.as_ref()?;
        let consumed = self.power_tail()?.splitter.line_boundary();
        let current = self.checkpoint.as_ref().is_some_and(|p| {
            p.consumed == consumed && (!self.game.ended || p.replay_start == consumed)
        });
        (consumed > 0 && !current).then_some(consumed)
    }

    /// 断点能否越过已消费的行（WCH-03 / WCH-06）：持久化 FIFO 排空并取得收据（队列里还有东西就推迟，
    /// 不在日志线程上等它），且上次成功保存之后没有已消费的对局只留在内存里。
    fn durable_gate<R: Runtime>(&self, app: &AppHandle<R>, ctx: &AppContext) -> SaveGate {
        let receipt = match app.try_state::<crate::drain::DrainPersister>() {
            None => None,
            Some(persister) => {
                let stats = persister.stats();
                if stats.queued_messages > 0 || stats.producer_held_messages > 0 {
                    return SaveGate::Defer;
                }
                match persister.flush_report(CHECKPOINT_BARRIER_WAIT) {
                    Ok(report) => Some(report),
                    Err(crate::engine_persist::FlushError::Disconnected) => {
                        return SaveGate::Blocked("持久化线程已退出");
                    }
                    Err(_) => return SaveGate::Defer,
                }
            }
        };
        // 屏障之后再读存储状态：屏障前那一件若 panic，丢局已由健康回调记账
        let stores = ctx.stores();
        let lost = stores.lost_matches_vm().map_or(0, |l| l.count);
        let snippet_failures = crate::drain::snippet_write_failures(&stores.paths().user_data);
        if snippet_failures > self.saved_receipt.snippet_failures {
            return SaveGate::Blocked("对局片段写盘失败，断点停在原地，重启后重放补写");
        }
        match unsaved_matches(
            receipt,
            self.saved_receipt,
            lost,
            stores.pending_match_writes_vm().as_ref(),
        ) {
            Some(reason) => SaveGate::Blocked(reason),
            None => SaveGate::Ready(SavedReceiptUpdate {
                flush: receipt,
                lost_matches: lost,
                snippet_failures,
            }),
        }
    }

    /// 闸门只拦「断点停在原地、重启重放能补回」的丢失，累计却是进程级的，所以凡是旧丢失再也补不回
    /// 的起点都要把基线重设到当前累计（WCH-03 / STO-5）：
    /// - 回放从恢复起点重来：此前丢掉的对局与片段都会重投 / 补写（日志线程 panic 重建后基线归零，
    ///   也靠这里）；
    /// - 换会话：断点只认当前会话，旧会话的丢失拦住新会话的断点也补不回；
    /// - Power.log 截断：旧内容已不在文件里。
    ///
    /// 屏障先排空已入队的投递，再读累计；取不到收据时投递 panic 的基线不动：宁可多停，不放过新的丢局。
    fn rebase_saved_receipt<R: Runtime>(&mut self, app: &AppHandle<R>, ctx: &AppContext) {
        if let Some(persister) = app.try_state::<crate::drain::DrainPersister>() {
            match persister.flush_report(CHECKPOINT_BARRIER_WAIT) {
                Ok(report) => self.saved_receipt.deliver_panics = report.deliver_panics,
                Err(error) => tracing::warn!(
                    "[watcher] 重设断点闸门基线时未取得持久化屏障收据（{error:?}），投递 panic 沿用旧基线"
                ),
            }
        }
        let stores = ctx.stores();
        self.saved_receipt.lost_matches = stores.lost_matches_vm().map_or(0, |l| l.count);
        self.saved_receipt.snippet_failures =
            crate::drain::snippet_write_failures(&stores.paths().user_data);
    }

    /// 捕获并原子写入断点：带上恢复起点那一局的身份（WCH-01）与战绩存储里最近一局的来源键（STO-5）。
    fn write_checkpoint(
        &mut self,
        ctx: &AppContext,
        consumed: u64,
    ) -> std::io::Result<checkpoint::Checkpoint> {
        let store_key = self.persisted_store_key(ctx);
        let (Some(floor), Some(session), Some(power)) = (
            self.replay_floor,
            self.session_dir.as_deref(),
            self.power_tail(),
        ) else {
            return Err(std::io::Error::other("no Power.log session"));
        };
        let mut cancellation =
            SessionCancellation::new(self.logs_dir.clone(), self.session_dir.clone());
        let mut file = File::open(&power.path)?;
        let meta = file.metadata()?;
        let saved = checkpoint::Checkpoint::capture(
            session,
            &mut CancellableReader {
                inner: &mut file,
                cancelled: || cancellation.check(false),
            },
            &meta,
            consumed,
            floor,
            self.checkpoint.as_ref(),
        )?;
        // in_game=false 也可能是断线离场，仍要保留重连上下文；只有确认旧局已结束才跳过它（WCH-02）
        let saved = if self.game.ended {
            saved.without_game_context()
        } else {
            saved.with_game(self.game.identity.clone())
        }
        .with_store_key(store_key);
        if cancellation.check(true) {
            return Err(std::io::Error::other("session changed before checkpoint"));
        }
        saved
            .save(&ctx.paths().user_data.join(checkpoint::FILE_NAME))
            .map_err(std::io::Error::other)?;
        Ok(saved)
    }

    /// 断点里记的战绩来源键（STO-5）：引擎报的本会话最近一局已在存储里就用它；还在待写队列里
    /// （或判了永久失败）时沿用上一份断点的那一个，它在保存 / 加载时都确认过。
    fn persisted_store_key(&mut self, ctx: &AppContext) -> Option<String> {
        if let Some(key) = self.game.recorded_key.clone() {
            if self.verified_store_key.as_deref() == Some(key.as_str())
                || ctx
                    .stores()
                    .matches()
                    .find_record(&format!("source:{key}"))
                    .is_some()
            {
                self.verified_store_key = Some(key.clone());
                return Some(key);
            }
        }
        self.checkpoint
            .as_ref()
            .and_then(|c| c.store_key().map(str::to_owned))
    }
}

/// 已消费的对局是否还有只留在内存里的（WCH-03）；有就交回原因，断点停在原地，重启后重放补回。
///
/// - 收据与丢局数都是进程内累计值，只看上次成功保存之后的增量。after / 杂务 panic、只含内存帧的
///   投递 panic 不丢日志里的对局；投递 panic 丢掉的对局由健康回调记进丢局数，两者都增长才算。
///   判了永久失败（invalid）的对局同样记进丢局数，但重放也写不进去，单独出现时不阻断。
/// - 待写队列已写进待重投文件时重启会重投，不必重放日志；写那份文件失败、又有要重试的对局时，
///   它们只在内存里。
fn unsaved_matches(
    receipt: Option<crate::engine_persist::FlushReport>,
    saved: SavedReceipt,
    lost_matches: i64,
    pending: Option<&hm_core::types::PendingMatchWritesVM>,
) -> Option<&'static str> {
    if receipt.is_some_and(|r| r.deliver_panics > saved.deliver_panics)
        && lost_matches > saved.lost_matches
    {
        return Some("投递 panic 丢掉了战绩，断点停在丢失之前，重启后重放补回");
    }
    if pending.is_some_and(|p| p.spill_error.is_some() && p.retrying > 0) {
        return Some("待重试的战绩没能写进待重投文件，只在内存里");
    }
    None
}

/// 断点补读超出有界窗口、改走有界历史追赶后跳过的那一段（WCH-03）：这里面尚未落库的对局不会补记。
fn note_skipped_replay(from: Option<u64>, start: u64) {
    if let Some(from) = from.filter(|from| *from < start) {
        tracing::warn!(
            "[watcher] 有界历史追赶从 {start} 起回放：跳过断点恢复起点之后的 [{from}, {start})，共 {} 字节，其中尚未落库的对局不会补记",
            start - from
        );
    }
}

/// [`replay_power_stream`] 的出口：预扫得出的追赶起始日（最先发出、只发一次）、
/// 一块插好 Decks 的批次，或收尾补发的剩余 Decks 行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplayOut {
    /// 文件尾锚定的首行日期（B1-08 / A1-01 ②），交给 `Engine::set_catchup_day_hint`。
    DayHint(Option<hm_core::log::time::CatchupDayHint>),
    Batches(Vec<LineBatch>),
    RestDecks(Vec<String>),
}

/// [`replay_power_stream`] 的字节区间 `[start, end)`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplayRange {
    pub start: u64,
    pub end: u64,
}

/// [`replay_power_stream`] 的时钟：本地偏移 + 两个 **epoch** 锚点（Decks.log / Power.log 的 mtime）。
#[derive(Debug, Clone, Copy)]
pub struct ReplayClock<'a> {
    pub tz: &'a LocalOffset,
    pub decks_anchor: i64,
    pub power_anchor: i64,
}

/// 追赶期交错回放的 LoadingScreen 场景行（IR-A-02-r1）：只喂观战兜底，不重放场景。
#[derive(Debug, Clone, Copy)]
pub struct CatchupScenes<'a> {
    /// `LoadingScreen.OnSceneLoaded` 行（追赶第 2 步整读得到、已整批交给 Tracker 的那一份）
    pub lines: &'a [String],
    /// LoadingScreen.log 的 mtime（**epoch**；按 [`ReplayClock::tz`] 换进墙钟帧）
    pub anchor: i64,
    /// 回放起点之前「观战状态已确认」的起点那一行（IR-A-02-r2 / r3）：反扫重放的观战标记行，或挂
    /// 追赶守卫时反扫窗口下界之后的第一行。按日志时间排在它之前的场景切换先发、随后一个**空**
    /// Power 批次作信号（[`crate::engine::Engine::feed_catchup_batches`] 此后才喂观战兜底），其余
    /// 照常插进回放。r1 一律以回放区间第一行 Power 为界：观战标记与「自己排队 → 对局」都早于回放
    /// 起点时，窗口内第一局照样被拦。
    ///
    /// 只作时间边界，**不喂解析器**（观战标记行由 `replay_spectate_marker` 另行重放）；不带时间的行
    /// 不采用，没有场景行时也用不上。`None` 退回「首批 Power」为界。
    pub boundary: Option<&'a str>,
}

/// 一拍读出的三路行（Arena 不参与归并）。
#[derive(Debug, Clone, Copy)]
pub struct PollLines<'a> {
    pub power: &'a [String],
    pub loading: &'a [String],
    pub decks: &'a [String],
}

/// 一拍的跨文件归并（实时轮询与 `--replay` 共用）：Power × Loading 按日志时间归并，
/// 再把 Decks 行按时间插进去。
///
/// `anchors` 是 `[Power, Loading, Decks]` 的 **epoch** mtime；行内时刻是本地墙钟，所以这里先按
/// `tz` 换进墙钟帧再折日（CR-03）。换帧收在本函数里（B1-14）：以前三处调用点各自换，
/// `LogWatcher` / `replay_log_file` 的时区又不可注入，删掉换帧全套测试照绿。
#[must_use]
pub fn merge_poll_batches(
    tz: &LocalOffset,
    lines: PollLines<'_>,
    anchors: [i64; 3],
) -> Vec<LineBatch> {
    let [pw, lw, dw] = anchors.map(|a| tz.anchor_to_wall(a));
    tail::interleave_decks_into_batches(
        &tail::merge_lines_by_time(lines.power, lines.loading, pw, lw),
        lines.decks,
        dw,
        pw,
        lw,
    )
}

/// 追赶回放的 IO 驱动（与 `AppHandle` 解耦，便于用失败读者测试）：`[start, end)` 按 64 KiB
/// 分块读、切行、插 Decks，每块经 `feed` 交出并让出一次（L1）。
///
/// `decks` 进来是整份存量 Decks 行；成功返回时已全部发出（清空），**读失败时整份放回**，
/// 调用方重置解析器后从头重试（CR-07）。
///
/// 先预扫一遍 `[start, end)` 数 Power 行的跨日回退（CR-03）：Decks 交错与 Tracker 的追赶
/// 起始日（[`ReplayOut::DayHint`]，B1-08）走同一套「文件尾锚定 + 前向展开」——以前只在
/// 有 Decks 时才预扫，Tracker 从目录名日期起算，跨多日 / 中途起放时整体早 1–N 天（A1-01）。
/// 两个锚点传 **epoch**（mtime），这里按 `clock.tz` 换进墙钟帧（CR-03 / B1-14：换帧收在
/// 本函数里，`Fixed(480)` 的用例才守得住它）。
pub async fn replay_power_stream<R: std::io::Read + std::io::Seek>(
    reader: &mut R,
    range: ReplayRange,
    decks: &mut Vec<String>,
    clock: ReplayClock<'_>,
    feed: &mut (dyn FnMut(ReplayOut) + Send),
    on_chunk: &mut (dyn FnMut(u64) + Send),
) -> Result<u64, CatchupError> {
    let scenes = CatchupScenes {
        lines: &[],
        anchor: 0,
        boundary: None,
    };
    replay_power_stream_with_scenes(reader, range, decks, scenes, clock, feed, on_chunk).await
}

/// 同 [`replay_power_stream`]，外加把 LoadingScreen 的场景切换按日志时间插进 Power 回放
/// （IR-A-02-r1：追赶窗口内「陈旧观战 → 自己排队」的观战兜底）。插进来的是 `LogKind::Loading`
/// 批次，只交给 [`crate::engine::Engine::feed_catchup_batches`] 的观战兜底，不重放场景。
///
/// 场景行与 Decks 走同一套「文件尾锚定 + 前向展开」（复用 [`tail::CatchupDeckInterleave`]，
/// 交出的批次改标 `Loading`）；最后一行 Power 之后的场景切换在收尾一次补发。
///
/// 有时间边界（[`CatchupScenes::boundary`]）时，第一块之前先发排在边界之前的场景切换与一个空
/// Power 批次（IR-A-02-r2 / r3）。边界行排在回放区间之前、可能隔着午夜：场景交错的前向展开把它
/// 算进回退计数，从它所在的那一天起算（Decks 交错与起始日提示不受影响）。
pub async fn replay_power_stream_with_scenes<R: std::io::Read + std::io::Seek>(
    reader: &mut R,
    range: ReplayRange,
    decks: &mut Vec<String>,
    scenes: CatchupScenes<'_>,
    clock: ReplayClock<'_>,
    feed: &mut (dyn FnMut(ReplayOut) + Send),
    on_chunk: &mut (dyn FnMut(u64) + Send),
) -> Result<u64, CatchupError> {
    let result = replay_power_stream_controlled(
        reader,
        range,
        decks,
        scenes,
        clock,
        ReplayCallbacks {
            feed,
            on_chunk,
            cancelled: &mut || false,
        },
    )
    .await;
    if result.is_ok() {
        decks.clear();
    }
    result
}

struct ReplayCallbacks<'a> {
    feed: &'a mut (dyn FnMut(ReplayOut) + Send),
    on_chunk: &'a mut (dyn FnMut(u64) + Send),
    cancelled: &'a mut (dyn FnMut() -> bool + Send),
}

async fn replay_power_stream_controlled<R: std::io::Read + std::io::Seek>(
    reader: &mut R,
    range: ReplayRange,
    decks: &mut Vec<String>,
    scenes: CatchupScenes<'_>,
    clock: ReplayClock<'_>,
    callbacks: ReplayCallbacks<'_>,
) -> Result<u64, CatchupError> {
    let ReplayCallbacks {
        feed,
        on_chunk,
        cancelled,
    } = callbacks;
    if cancelled() {
        return Err(CatchupError::Cancelled);
    }
    let ReplayRange { start, end } = range;
    let decks_anchor = clock.tz.anchor_to_wall(clock.decks_anchor);
    let power_anchor = clock.tz.anchor_to_wall(clock.power_anchor);
    let boundary = scenes
        .boundary
        .filter(|b| !scenes.lines.is_empty() && hm_core::log::time::log_time_ticks(b).is_some());
    // 区间不大时整段只读一遍（IR2-H-07）：预扫与回放都从这份内存里切块。读失败发生在取走 Decks 之前，
    // 与旧实现预扫失败同口径（Decks 原样留在调用方）
    let cached: Option<Vec<u8>> = if end.saturating_sub(start) <= catchup_single_read_max() {
        Some(read_range(reader, start, end, cancelled).await?)
    } else {
        None
    };
    let (power_scan, scene_scan) =
        scan_power_rollbacks(reader, start, end, boundary, cached.as_deref(), cancelled).await?;
    if cancelled() {
        return Err(CatchupError::Cancelled);
    }
    feed(ReplayOut::DayHint(power_scan.day_hint(power_anchor)));
    let mut interleave = tail::CatchupDeckInterleave::new(
        std::mem::take(decks),
        decks_anchor,
        power_anchor,
        Some(&power_scan),
    );
    let mut scene_interleave = (!scenes.lines.is_empty()).then(|| {
        tail::CatchupDeckInterleave::new(
            scenes.lines.to_vec(),
            clock.tz.anchor_to_wall(scenes.anchor),
            power_anchor,
            Some(&scene_scan),
        )
    });
    if let (Some(line), Some(s)) = (boundary, scene_interleave.as_mut()) {
        feed(ReplayOut::Batches(boundary_batches(s, line)));
    }
    let mut splitter = CatchupLineSplitter::new(start, MAX_CATCHUP_LINE_CHARS);
    for plan in tail::plan_chunks(start, end) {
        if cancelled() {
            *decks = interleave.into_decks();
            return Err(CatchupError::Cancelled);
        }
        let len = usize::try_from(plan.len()).unwrap_or(0);
        let buf = match chunk_bytes(cached.as_deref(), start, reader, plan) {
            Ok(b) => b,
            Err(e) => {
                *decks = interleave.into_decks();
                return Err(CatchupError::Read(e));
            }
        };
        let read = buf.len();
        let lines = splitter.push(plan.start, &buf);
        if !lines.is_empty() {
            feed(ReplayOut::Batches(interleave_chunk(
                &mut interleave,
                scene_interleave.as_mut(),
                lines,
            )));
        }
        on_chunk(read as u64);
        // 每块让出一次：追赶期间单次占用 = 一个 64 KiB 块的解析（L1）
        tokio::task::yield_now().await;
        if read < len {
            break;
        }
    }
    if cancelled() {
        *decks = interleave.into_decks();
        return Err(CatchupError::Cancelled);
    }
    // 最后一行 Power 之后的场景切换（例如刚排进一局、Power 还没写行）同样交给观战兜底
    if let Some(rest) = scene_interleave
        .as_mut()
        .filter(|s| s.has_pending())
        .map(tail::CatchupDeckInterleave::take_rest)
    {
        feed(ReplayOut::Batches(vec![LineBatch {
            kind: tail::LogKind::Loading,
            lines: rest,
        }]));
    }
    // 剩余 Decks 末尾一次补发
    if interleave.has_pending() {
        feed(ReplayOut::RestDecks(interleave.take_rest()));
    }
    // 整份交回：调用方收尾核对会话时若发现已取消，仍要整份放回、从头重放（WCH-05）
    *decks = interleave.into_decks();
    Ok(splitter.line_boundary())
}

/// 一块 Power 行 → 插好场景切换与 Decks 的批次（IR-A-02-r1）：场景切换先按时间插（批次改标
/// `Loading`），再在每段 Power 行里插 Decks。两个交错器各自按原顺序看到全部 Power 行，
/// 各自的前向展开状态互不干扰。没有场景行时与只插 Decks 完全相同。
fn interleave_chunk(
    decks: &mut tail::CatchupDeckInterleave,
    scenes: Option<&mut tail::CatchupDeckInterleave>,
    lines: Vec<String>,
) -> Vec<LineBatch> {
    let Some(scenes) = scenes else {
        return decks.interleave(lines);
    };
    let mut out = Vec::new();
    for batch in scenes.interleave(lines) {
        if batch.kind == tail::LogKind::Power {
            out.extend(decks.interleave(batch.lines));
        } else {
            out.push(LineBatch {
                kind: tail::LogKind::Loading,
                lines: batch.lines,
            });
        }
    }
    out
}

/// 场景交错的时间边界（IR-A-02-r2 / r3，[`CatchupScenes::boundary`]）→ 按日志时间排在它之前的场景
/// 切换（批次改标 `Loading`）+ 一个**空的** Power 批次。边界行只推进场景交错器的时钟，不交出去：
/// 空 Power 批次只告诉 [`crate::engine::Engine::feed_catchup_batches`]「Power 的时间已走到边界」。
fn boundary_batches(scenes: &mut tail::CatchupDeckInterleave, boundary: &str) -> Vec<LineBatch> {
    let mut out: Vec<LineBatch> = scenes
        .interleave(vec![boundary.to_owned()])
        .into_iter()
        .filter(|b| b.kind != tail::LogKind::Power)
        .map(|b| LineBatch {
            kind: tail::LogKind::Loading,
            lines: b.lines,
        })
        .collect();
    out.push(LineBatch {
        kind: tail::LogKind::Power,
        lines: Vec::new(),
    });
    out
}

/// 挂追赶守卫时场景交错的时间边界（IR-A-02-r3）：反扫窗口下界 `floor` 之后第一整行带时间的行。
///
/// `floor` 落在行中时那半行不算（恰在行首时也跳过一行：边界晚一点只会更保守）；只探一个
/// [`tail::CATCHUP_CHUNK`]、不越过 `end`（回放起点），末尾没读到换行的半行不要。探不到返回 `None`。
///
/// 那半行若是观战标记（`plan_catchup_spectate` 因标记的行首出了窗口而挂守卫）也返回 `None`：
/// 标记紧挨着边界，边界之后的第一次切换可能正是进入被观战的对局，不能据此撤守卫。
fn first_timed_line_after<R: std::io::Read + std::io::Seek>(
    reader: &mut R,
    floor: u64,
    end: u64,
) -> std::io::Result<Option<String>> {
    let stop = end.min(floor.saturating_add(tail::CATCHUP_CHUNK));
    if stop <= floor {
        return Ok(None);
    }
    let buf = read_chunk(
        reader,
        tail::ChunkPlan {
            start: floor,
            end: stop,
        },
    )?;
    let text = String::from_utf8_lossy(&buf);
    let mut parts: Vec<&str> = text.split('\n').collect();
    parts.pop();
    if parts
        .first()
        .is_some_and(|half| tail::SPECTATE_MARKS.iter().any(|m| half.contains(*m)))
    {
        return Ok(None);
    }
    Ok(parts
        .into_iter()
        .skip(1)
        .map(|l| l.trim_end_matches('\r'))
        .find(|l| hm_core::log::time::log_time_ticks(l).is_some())
        .map(str::to_owned))
}

/// 整段读回放区间（IR2-H-07）：逐块读满、每块让出一次；读到 EOF 就停（返回可能短于区间）。
async fn read_range<R: std::io::Read + std::io::Seek>(
    reader: &mut R,
    start: u64,
    end: u64,
    cancelled: &mut (dyn FnMut() -> bool + Send),
) -> Result<Vec<u8>, CatchupError> {
    let mut out = Vec::with_capacity(usize::try_from(end.saturating_sub(start)).unwrap_or(0));
    for plan in tail::plan_chunks(start, end) {
        if cancelled() {
            return Err(CatchupError::Cancelled);
        }
        let len = usize::try_from(plan.len()).unwrap_or(0);
        let buf = read_chunk(reader, plan).map_err(CatchupError::Read)?;
        let read = buf.len();
        out.extend_from_slice(&buf);
        tokio::task::yield_now().await;
        if read < len {
            break;
        }
    }
    Ok(out)
}

/// 一个追赶分块的字节：整段已在内存里（`cached`，起点 `base`）就切片借出，否则现读（IR2-H-07）。
/// 内存里那份比区间短（读到了 EOF）时，越过末尾的分块是空的——调用方按「读不满 = EOF」收口。
fn chunk_bytes<'a, R: std::io::Read + std::io::Seek>(
    cached: Option<&'a [u8]>,
    base: u64,
    reader: &mut R,
    plan: tail::ChunkPlan,
) -> std::io::Result<std::borrow::Cow<'a, [u8]>> {
    match cached {
        Some(bytes) => {
            let at = |pos: u64| {
                usize::try_from(pos.saturating_sub(base))
                    .unwrap_or(usize::MAX)
                    .min(bytes.len())
            };
            Ok(std::borrow::Cow::Borrowed(
                &bytes[at(plan.start)..at(plan.end)],
            ))
        }
        None => read_chunk(reader, plan).map(std::borrow::Cow::Owned),
    }
}

/// 读满一个追赶分块（B1-11）：一次 `read` 读不满不代表 EOF（网络盘 / 杀软扫描常见短读），
/// 读到 0 字节才算到头（TS `logWatcher` 同口径）。返回可能短于分块长度——那才是真 EOF。
fn read_chunk<R: std::io::Read + std::io::Seek>(
    reader: &mut R,
    plan: tail::ChunkPlan,
) -> std::io::Result<Vec<u8>> {
    let len = usize::try_from(plan.len()).unwrap_or(0);
    let mut buf = vec![0u8; len];
    reader.seek(SeekFrom::Start(plan.start))?;
    let mut filled = 0usize;
    while filled < len {
        match reader.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    buf.truncate(filled);
    Ok(buf)
}

/// 预扫回放区间里 Power 行的日内时刻回退（与回放同一个切行器，行序逐一对应）。
///
/// 交回两份计数：第一份只数回放区间（Decks 交错与起始日提示用）；第二份在最前面多数一行 `lead`
/// （场景交错的时间边界，IR-A-02-r2 / r3），供场景交错从边界所在的那一天起算。没有 `lead` 时两份相同。
async fn scan_power_rollbacks<R: std::io::Read + std::io::Seek>(
    reader: &mut R,
    start: u64,
    end: u64,
    lead: Option<&str>,
    cached: Option<&[u8]>,
    cancelled: &mut (dyn FnMut() -> bool + Send),
) -> Result<(tail::TickRollbackCounter, tail::TickRollbackCounter), CatchupError> {
    let mut counter = tail::TickRollbackCounter::new();
    let mut led = tail::TickRollbackCounter::new();
    if let Some(line) = lead {
        led.push(hm_core::log::time::log_time_ticks(line));
    }
    let mut splitter = CatchupLineSplitter::new(start, MAX_CATCHUP_LINE_CHARS);
    for plan in tail::plan_chunks(start, end) {
        if cancelled() {
            return Err(CatchupError::Cancelled);
        }
        let len = usize::try_from(plan.len()).unwrap_or(0);
        let buf = chunk_bytes(cached, start, reader, plan).map_err(CatchupError::Read)?;
        let read = buf.len();
        for line in splitter.push(plan.start, &buf) {
            let ticks = hm_core::log::time::log_time_ticks(&line);
            counter.push(ticks);
            led.push(ticks);
        }
        tokio::task::yield_now().await;
        if read < len {
            break;
        }
    }
    Ok((counter, led))
}

/* ─────────────────────────── 驱动 ─────────────────────────── */

/// 在专用线程执行完整日志动作。panic 会回到 watcher 的既有监督边界，保留毒行计数与重建。
/// 没有上下文时按「没投进引擎」交回（WCH-04）。
fn ingest<R: Runtime>(app: &AppHandle<R>, input: LogInput) -> Ingested {
    app.try_state::<AppContext>()
        .map_or_else(Ingested::default, |ctx| ctx.engine().ingest(input))
}

/// 引擎发布的事实里有一局在进行、还没有结果（未装配时为否）。
fn engine_game_running<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.try_state::<AppContext>().is_some_and(|ctx| {
        let facts = ctx.engine().facts();
        facts.in_game && !facts.game_has_result
    })
}

fn ctx_set_logs_dir<R: Runtime>(app: &AppHandle<R>, dir: Option<String>) {
    if let Some(ctx) = app.try_state::<AppContext>() {
        ctx.with(|c| c.watcher_logs_dir = dir);
    }
}

/// `Logs` 根目录。`HEARTHMATE_LOGS_DIR` 优先（开发 / 回放用），否则走安装目录探测。
#[must_use]
pub fn resolve_logs_dir<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
    if let Ok(dev) = std::env::var("HEARTHMATE_LOGS_DIR") {
        let p = PathBuf::from(dev);
        if p.is_dir() {
            return Some(p);
        }
    }
    let ctx = app.try_state::<AppContext>()?;
    let install = ctx.with(|c| c.hs_install_dir.clone());
    // 会话目录由本线程定位：这里只要安装目录下的 `Logs` 根，不传已定位的会话目录
    let logs = crate::hs_path::resolve_hs_logs_dir(None, &install, |p| Path::new(p).is_dir());
    (!logs.is_empty()).then(|| PathBuf::from(logs))
}

/* ─────────────────────── --replay（开发自检） ─────────────────────── */

/// 把一份 `Power.log`（及同目录的 `Decks.log` / `LoadingScreen.log` / `Arena.log`）
/// 整份喂进引擎，走**与实时轮询完全相同的那条路**：`TailState` 读行 →
/// `merge_lines_by_time` → `interleave_decks_into_batches` → `Engine::feed_batches`。
///
/// 给两处用：`--replay <Power.log>` 开发参数，以及 `tests/replay_e2e.rs`
/// （所以它不碰 `AppHandle`，纯同步）。**落库不在这里**：重放完由调用方走
/// [`crate::drain::drain_engine`]，测试里则直接 `take_*` 断言。
///
/// **按实时行喂**（`catchup = false`）而不是追赶：追赶末尾的 `finish_power_catchup`
/// 会把刚重放出的已结束对局清掉，状态页就看不到那一局了。
///
/// # Errors
///
/// 读不到 `Power.log` 时返回 [`CatchupError::MissingPowerLog`]；其余三个文件缺失按空处理（炉石不一定生成）。
pub fn replay_log_file(
    engine: &mut crate::engine::Engine,
    power_log: &Path,
) -> Result<(), CatchupError> {
    if !power_log.is_file() {
        return Err(CatchupError::MissingPowerLog(power_log.to_path_buf()));
    }
    let dir = power_log.parent().unwrap_or(Path::new("."));
    let drain = |path: PathBuf| -> (Vec<String>, i64) {
        let mut tail = TailState::new(path);
        let mut lines = Vec::new();
        // 单次读有 4 MiB 上限，真实 Power.log 可能更大：读到不再增长为止
        loop {
            let chunk = tail.read_new();
            if chunk.is_empty() {
                break;
            }
            lines.extend(chunk);
        }
        (lines, tail.anchor_ms())
    };
    let (power_lines, pa) = drain(power_log.to_path_buf());
    let (loading_lines, la) = drain(sibling_log(dir, "LoadingScreen.log", "loading.log"));
    let (decks_lines, da) = drain(sibling_log(dir, "Decks.log", "decks.log"));
    let (arena_lines, _) = drain(sibling_log(dir, "Arena.log", "arena.log"));

    let key = dir.to_string_lossy().into_owned();
    engine.reset_session(&key, pa, arena_session_anchor(dir));
    engine.set_log_anchor(pa);
    if !arena_lines.is_empty() {
        engine.feed_arena(&arena_lines, true, crate::logging::now_ms());
    }
    // 与实时轮询同一口径（CR-03）；偏移取引擎那一份，与 Tracker 同源（B1-14）
    let tz = engine.local_offset().clone();
    let batches = merge_poll_batches(
        &tz,
        PollLines {
            power: &power_lines,
            loading: &loading_lines,
            decks: &decks_lines,
        },
        [pa, la, da],
    );
    engine.feed_batches(&batches, false);
    tracing::info!(
        "[replay] {} 行 Power / {} 行 Decks / {} 行 Arena 已重放",
        power_lines.len(),
        decks_lines.len(),
        arena_lines.len()
    );
    Ok(())
}

/// 起日志轮询线程（TS `watcher.start()`）。
///
/// **专用 OS 线程**（C1-07，同 hm-memory 的口径）：一拍里全是同步文件 IO——`read_dir` /
/// `metadata` / 增量读、追赶期整读 ≤8 MiB、定位反扫 ≤64 MiB（约 0.5 s）、逐块回放——
/// 以前作为 tokio 任务跑在工作线程上（数量 = 核数），追赶期间独占一个工作线程，穿透 / 广播 /
/// 跟窗在同一运行时里排队。现在一拍用 `tauri::async_runtime::block_on` 就地驱动在本线程上
/// （tokio 的 `block_on` 在调用线程上 poll，不占工作线程；拍内的 `yield_now` / 计时照常可用）。
///
/// 每拍经 [`crate::supervise::Supervisor::tick_async`] 隔离 panic（AR-05，登记为
/// [`crate::supervise::LoopId::LogWatcher`]）：panic 后按退避等一会儿、**换一个全新的
/// [`LogWatcher`]**（旧的可能停在追赶半途）再继续——下一拍按「会话目录变了」重新
/// `init_session`，与冷启动同一条路。重建之前先给 panic 所在的那一行记账（外审 C5，
/// [`crate::line_guard`]）：同一行连续 3 次即判毒行，重放时跳过。
pub fn spawn_log_watcher(app: &AppHandle) {
    let (exit_tx, exit_rx) = std::sync::mpsc::channel();
    app.manage(WatcherExit(exit_tx));
    let handle = app.clone();
    let spawned = std::thread::Builder::new()
        .name("hm-log-watcher".to_string())
        .spawn(move || run_log_watcher(&handle, &exit_rx));
    if let Err(e) = spawned {
        tracing::error!("[watcher] 起日志轮询线程失败：{e}");
    }
}

/// 退出流程请日志线程最后保存一次断点的通道（WCH-04）：日志线程平时在它上面等下一拍，请求随到随醒；
/// 请求里带回执。
#[derive(Debug)]
pub struct WatcherExit(std::sync::mpsc::Sender<std::sync::mpsc::Sender<()>>);

/// 退出流程在停引擎之前调用：请日志线程最后保存一次断点（与平时同样过持久化屏障），至多等 `timeout`。
/// 日志线程不在、已退出或正卡在一拍长追赶里时到点即返回，不拖住退出。
pub fn checkpoint_before_exit<R: Runtime>(app: &AppHandle<R>, timeout: std::time::Duration) {
    let Some(exit) = app.try_state::<WatcherExit>() else {
        return;
    };
    let (ack, done) = std::sync::mpsc::channel();
    if exit.0.send(ack).is_ok() {
        let _ = done.recv_timeout(timeout);
    }
}

/// 日志轮询线程的主循环（[`spawn_log_watcher`]）。
fn run_log_watcher(
    handle: &AppHandle,
    exit: &std::sync::mpsc::Receiver<std::sync::mpsc::Sender<()>>,
) {
    use crate::supervise::{LoopId, Tick};
    use std::sync::mpsc::RecvTimeoutError;
    let sleep = |ms: u64| std::thread::sleep(std::time::Duration::from_millis(ms));
    let mut w = LogWatcher::new();
    loop {
        let Some(ctx) = handle.try_state::<AppContext>() else {
            sleep(POLL_IDLE_MS);
            continue;
        };
        let (quitting, running) = ctx.with(|c| (c.is_quitting, c.hs_process_running));
        if quitting {
            w.save_on_exit(handle);
            while let Ok(ack) = exit.try_recv() {
                let _ = ack.send(());
            }
            return;
        }
        let wait = w.poll_interval_ms(running, crate::logging::now_ms());
        match exit.recv_timeout(std::time::Duration::from_millis(wait)) {
            Ok(ack) => {
                w.save_on_exit(handle);
                let _ = ack.send(());
                continue;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => sleep(wait),
        }
        if ctx.with(|c| c.is_quitting) {
            w.save_on_exit(handle);
            return;
        }
        let tick = tauri::async_runtime::block_on(ctx.supervisor().tick_async(
            LoopId::LogWatcher,
            crate::logging::now_ms,
            w.tick(handle),
        ));
        if let Tick::Panicked { backoff_ms } = tick {
            // C5：panic 落在某一行的处理里就给它记一次（引擎槽不随本循环重建）；同一行连续 3 次判为
            // 毒行，下面重建后的冷追赶重放到它时跳过、从它之后继续——不再无限次整段重放
            if let Some(src) = ctx.engine().note_line_panic() {
                tracing::error!(
                    "[watcher] {} 的同一行连续 {} 次让解析器 panic，判为毒行：此后跳过这一行",
                    src.file(),
                    crate::line_guard::POISON_STRIKES
                );
            }
            sleep(backoff_ms);
            w = LogWatcher::new();
            crate::bus::broadcast(handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        error_label, find_newest_session_dir, is_truncated, LogWatcher, TailState, WATCHED_FILES,
    };
    use crate::hs_path::newest_session_dir;
    use std::io::Write as _;

    fn dir(name: &str, created_ms: Option<i64>) -> crate::hs_path::SessionDirEntry {
        crate::hs_path::SessionDirEntry {
            name: name.to_string(),
            created_ms,
        }
    }

    #[test]
    fn session_dir_picks_the_latest_timestamp() {
        let dirs = vec![
            dir("Hearthstone_2026_09_18_10_00_00", None),
            dir("Hearthstone_2026_09_19_08_30_00", None),
            dir("Hearthstone_2026_09_19_08_29_59", None),
            dir("NotASession", None),
        ];
        assert_eq!(
            newest_session_dir(&dirs).as_deref(),
            Some("Hearthstone_2026_09_19_08_30_00")
        );
        assert!(newest_session_dir(&[dir("Other", None)]).is_none());
        assert!(newest_session_dir(&[]).is_none());
    }

    /// B1-10 ①：只收完整时间戳；残留的 `Hearthstone_backup` 不得按字典序恒胜。
    #[test]
    fn session_dir_ignores_non_timestamp_names() {
        let dirs = vec![
            dir("Hearthstone_backup", None),
            dir("Hearthstone_2026_09_19_08_30_00_old", None),
            dir("Hearthstone_2026_9_19_08_30_00", None),
            dir("Hearthstone_2026_09_19_08_30_00", None),
        ];
        assert_eq!(
            newest_session_dir(&dirs).as_deref(),
            Some("Hearthstone_2026_09_19_08_30_00")
        );
        assert!(crate::hs_path::is_session_dir_name(
            "Hearthstone_2026_11_01_01_10_00"
        ));
        assert!(!crate::hs_path::is_session_dir_name(
            "Hearthstone_2026_11_01_01_10_0x"
        ));
    }

    /// B1-10 ②：秋季回拨后 01:10 重开的新会话名字比 01:45 那个小，按创建时间取最新。
    #[test]
    fn session_dir_prefers_creation_time_over_name() {
        let dirs = vec![
            dir("Hearthstone_2026_11_01_01_45_00", Some(1_000)),
            dir("Hearthstone_2026_11_01_01_10_00", Some(2_000)),
        ];
        assert_eq!(
            newest_session_dir(&dirs).as_deref(),
            Some("Hearthstone_2026_11_01_01_10_00")
        );
        // 创建时间相同：名字裁决
        let tie = vec![
            dir("Hearthstone_2026_11_01_01_45_00", Some(1_000)),
            dir("Hearthstone_2026_11_01_01_10_00", Some(1_000)),
        ];
        assert_eq!(
            newest_session_dir(&tie).as_deref(),
            Some("Hearthstone_2026_11_01_01_45_00")
        );
        // 有候选拿不到创建时间：整体退回字典序
        let partial = vec![
            dir("Hearthstone_2026_11_01_01_45_00", None),
            dir("Hearthstone_2026_11_01_01_10_00", Some(2_000)),
        ];
        assert_eq!(
            newest_session_dir(&partial).as_deref(),
            Some("Hearthstone_2026_11_01_01_45_00")
        );
    }

    /// CR-58：增量 tail 的超长行按 **UTF-8 字节**判（TS `Tail.read` → `lineExceedsBytes`，
    /// `MAX_TAIL_LINE_BYTES` = 1 MiB）。旧实现按 UTF-16 码元：40 万个汉字（1.2 MB）的一行照收不误。
    #[test]
    fn tail_drops_line_over_byte_budget_even_if_utf16_short() {
        let dir = tempfile::tempdir().expect("临时目录");
        let path = dir.path().join("Power.log");
        let cjk = "中".repeat(400_000);
        std::fs::write(&path, format!("before\n{cjk}\nafter\n")).expect("写夹具");
        let mut tail = TailState::new(path);
        assert_eq!(
            tail.read_new(),
            vec!["before".to_string(), "after".to_string()]
        );
    }

    #[test]
    fn truncation_detection() {
        assert!(is_truncated(10, 20));
        assert!(!is_truncated(20, 20));
        assert!(!is_truncated(30, 20));
    }

    #[test]
    fn tail_reads_appended_lines_only() {
        let dir = tempfile::tempdir().expect("临时目录");
        let path = dir.path().join("Power.log");
        std::fs::write(&path, "old line\n").expect("写夹具");
        let mut tail = TailState::new(path.clone());
        tail.seek_to_end();
        assert!(tail.read_new().is_empty(), "从末尾开始跟，不回放历史");

        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .expect("打开");
        writeln!(f, "new one").expect("追加");
        writeln!(f, "new two").expect("追加");
        drop(f);
        assert_eq!(tail.read_new(), vec!["new one", "new two"]);
        assert!(tail.read_new().is_empty(), "没有新内容时是空块");
    }

    #[test]
    fn tail_keeps_partial_lines_and_strips_cr() {
        let dir = tempfile::tempdir().expect("临时目录");
        let path = dir.path().join("Power.log");
        std::fs::write(&path, "a\r\nb\nhalf").expect("写夹具");
        let mut tail = TailState::new(path.clone());
        assert_eq!(tail.read_new(), vec!["a", "b"]);
        std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .expect("打开")
            .write_all(b"-rest\n")
            .expect("追加");
        assert_eq!(tail.read_new(), vec!["half-rest"], "半行留在缓冲里");
    }

    #[test]
    fn tail_detects_truncation_and_rereads() {
        let dir = tempfile::tempdir().expect("临时目录");
        let path = dir.path().join("Power.log");
        std::fs::write(&path, "one\ntwo\nthree\n").expect("写夹具");
        let mut tail = TailState::new(path.clone());
        assert_eq!(tail.read_new().len(), 3);
        // 炉石重开了同名文件（内容变短）
        std::fs::write(&path, "fresh\n").expect("重写");
        assert_eq!(tail.read_new(), vec!["fresh"]);
        assert_eq!(tail.offset(), 6);
    }

    /// CR-04：截断后**同一次**读就读到了新内容（offset 已前进），也必须报告截断，
    /// 否则调用方不重置解析器、沿用旧实体表。
    #[test]
    fn truncation_with_fresh_content_is_reported() {
        let dir = tempfile::tempdir().expect("临时目录");
        let path = dir.path().join("Power.log");
        std::fs::write(&path, "one\ntwo\nthree\n").expect("写夹具");
        let mut tail = TailState::new(path.clone());
        assert_eq!(tail.read_new().len(), 3);
        assert!(!tail.truncated, "首读不是截断");
        std::fs::write(&path, "fresh\n").expect("重写");
        assert_eq!(tail.read_new(), vec!["fresh"]);
        assert!(tail.truncated, "截断后读到新内容也要置位");
        // 下一次读开头清零
        assert!(tail.read_new().is_empty());
        assert!(!tail.truncated, "标志只活一次读");
    }

    #[test]
    fn missing_file_is_not_a_failure() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut tail = TailState::new(dir.path().join("Arena.log"));
        assert!(tail.read_new().is_empty());
        assert_eq!(tail.offset(), 0);
        assert_eq!(tail.failures(), 0, "ENOENT 不计失败");
    }

    #[test]
    fn missing_logs_dir_yields_no_session() {
        assert!(find_newest_session_dir(std::path::Path::new("/definitely/missing")).is_none());
    }

    #[test]
    fn poll_cadence_follows_hs_process_and_growth() {
        let mut w = LogWatcher::new();
        // 从未增长过 → 高频
        assert_eq!(w.poll_interval_ms(true, 10_000), 400);
        // 炉石不在 → 低频
        assert_eq!(w.poll_interval_ms(false, 10_000), 1800);
        // 刚有增长 → 即使进程探测说没在跑也保持高频
        w.last_growth_at = 10_000;
        assert_eq!(w.poll_interval_ms(false, 12_000), 400);
        // 静默 8 s 后降频
        assert_eq!(
            w.poll_interval_ms(true, 10_000 + super::IDLE_AFTER_MS),
            1800
        );
    }

    #[test]
    fn ingest_error_reports_degraded_and_failing_tails() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut w = LogWatcher::new();
        assert!(w.ingest_error().is_none());
        w.slots[super::POWER].degraded = true;
        w.slots[super::POWER].failures = 5;
        w.slots[super::POWER].last_error = Some("os error 13".to_string());
        let text = w.ingest_error().expect("有文案");
        assert!(text.contains("Power.log"), "{text}");
        assert!(text.contains("catchup skipped"), "{text}");
        // 增量读连续失败也要出现
        let mut tails = WATCHED_FILES.map(|n| TailState::new(dir.path().join(n)));
        tails[super::POWER].failures = 3;
        tails[super::POWER].last_error = Some("os error 5".to_string());
        w.tails = Some(tails);
        let text = w.ingest_error().expect("有文案");
        assert!(text.contains("incremental read failing"), "{text}");
        assert!(text.contains("; "), "两段用分号连接：{text}");
        // IR-E-05：同一组问题的结构化形态（渲染层按 i18n 拼句，读失败原因只进悬停）
        use hm_core::types::IngestIssueKind;
        let issues = w.ingest_issues();
        assert_eq!(issues.len(), 2);
        assert_eq!(issues[0].kind, IngestIssueKind::CatchupSkipped);
        assert_eq!(issues[0].n, 5);
        assert_eq!(issues[0].file.as_deref(), Some("Power.log"));
        assert_eq!(issues[0].detail.as_deref(), Some("os error 13"));
        assert_eq!(issues[1].kind, IngestIssueKind::ReadFailing);
        assert_eq!(issues[1].n, 3);
        assert_eq!(issues[1].detail.as_deref(), Some("os error 5"));
    }

    #[test]
    fn catchup_slot_budget_degrades_after_five_failures() {
        let mut s = super::Slot::default();
        s.reset();
        for i in 1..5 {
            assert!(
                !s.note_failure(
                    super::CatchupError::Read(std::io::Error::other("boom")),
                    1000 + i
                ),
                "第 {i} 次不该降级"
            );
        }
        assert!(
            s.note_failure(
                super::CatchupError::Read(std::io::Error::other("boom")),
                1005
            ),
            "第 5 次用完预算"
        );
        assert!(s.degraded && !s.pending);
        // 时间预算：一次失败但超过 8 s 也降级
        let mut s2 = super::Slot::default();
        s2.reset();
        assert!(!s2.note_failure(
            super::CatchupError::Read(std::io::Error::other("boom")),
            1_000
        ));
        assert!(s2.note_failure(
            super::CatchupError::Read(std::io::Error::other("boom")),
            1_000 + super::CATCHUP_FAIL_BUDGET_MS
        ));
    }

    #[test]
    fn whole_file_read_takes_the_tail_window() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s1 = dir.path().join("Hearthstone_2026_09_19_08_00_00");
        std::fs::create_dir_all(&s1).expect("建会话目录");
        for name in WATCHED_FILES {
            std::fs::write(s1.join(name), "D 10:00:00.0 header\n").expect("写夹具");
        }
        let mut w = LogWatcher::new();
        w.tails = Some(WATCHED_FILES.map(|n| TailState::new(s1.join(n))));
        let lines = w.read_whole(super::DECKS).expect("整读");
        assert_eq!(lines, vec!["D 10:00:00.0 header"]);
        assert_eq!(w.tail(super::DECKS).offset(), 20);
    }

    /// 第 `fail_on` 次（从 0 数）起读就报错的读者（模拟追赶中途被杀软锁文件 / 句柄失效）。
    struct FlakyReader {
        inner: std::io::Cursor<Vec<u8>>,
        reads: usize,
        fail_on: usize,
    }

    impl std::io::Read for FlakyReader {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.reads;
            self.reads += 1;
            if n >= self.fail_on {
                return Err(std::io::Error::other("flaky"));
            }
            std::io::Read::read(&mut self.inner, buf)
        }
    }

    impl std::io::Seek for FlakyReader {
        fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
            self.inner.seek(pos)
        }
    }

    /// CR-07：Power 追赶中途读失败时，已取走的 Decks 行必须整份放回（重试从头回放），
    /// 否则已发出的那部分永久丢失、重试时前面的对局绑不上卡组。
    ///
    /// 只有「分块读两遍」的路径（区间大于 [`super::CATCHUP_SINGLE_READ_MAX`]）会在回放中途读盘：
    /// 这里把上限压到 0 强制走那条路（IR2-H-07 之后小区间整段只读一遍，读失败只会发生在取走 Decks 之前）。
    #[tokio::test]
    async fn replay_failure_puts_decks_back() {
        super::SINGLE_READ_MAX_OVERRIDE.with(|c| c.set(Some(0)));
        let mut text = String::new();
        let mut t = 0;
        while text.len() < (hm_core::log::tail::CATCHUP_CHUNK as usize) * 2 {
            t += 1;
            text.push_str(&format!(
                "D 10:{:02}:{:02}.0000000 GameState.DebugPrintPower() - filler {t}\n",
                (t / 60) % 60,
                t % 60
            ));
        }
        let size = text.len() as u64;
        // 预扫（每块一次读）全部成功，回放的第二块失败
        let chunks = hm_core::log::tail::plan_chunks(0, size).len();
        let mut reader = FlakyReader {
            inner: std::io::Cursor::new(text.into_bytes()),
            reads: 0,
            fail_on: chunks + 1,
        };
        let original = vec![
            "I 09:00:00.0000000 early".to_string(),
            "I 23:00:00.0000000 late".to_string(),
        ];
        let mut decks = original.clone();
        let anchor = 1_789_603_200_000 + 23 * 3_600_000;
        let mut fed: Vec<super::ReplayOut> = Vec::new();
        let utc = super::LocalOffset::utc();
        let result = super::replay_power_stream(
            &mut reader,
            super::ReplayRange {
                start: 0,
                end: size,
            },
            &mut decks,
            super::ReplayClock {
                tz: &utc,
                decks_anchor: anchor,
                power_anchor: anchor,
            },
            &mut |out| fed.push(out),
            &mut |_| {},
        )
        .await;
        super::SINGLE_READ_MAX_OVERRIDE.with(|c| c.set(None));
        assert!(result.is_err(), "第二块读失败");
        assert!(
            fed.iter().any(|o| matches!(o, super::ReplayOut::Batches(b)
                if b.iter().any(|x| x.kind == hm_core::log::tail::LogKind::Decks))),
            "失败前已发出过 early"
        );
        assert_eq!(decks, original, "失败后整份 Decks 放回，等重试从头回放");
    }

    /// 数一共读了多少字节的读者（IR2-H-07）。
    struct CountingReader {
        inner: std::io::Cursor<Vec<u8>>,
        bytes: usize,
    }

    impl std::io::Read for CountingReader {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = std::io::Read::read(&mut self.inner, buf)?;
            self.bytes += n;
            Ok(n)
        }
    }

    impl std::io::Seek for CountingReader {
        fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
            self.inner.seek(pos)
        }
    }

    #[test]
    fn catchup_marker_scan_can_be_cancelled_before_reading_the_whole_file() {
        let bytes = format!(
            "{}\n{}",
            hm_core::log::tail::CREATE_GAME_MARK,
            "x\n".repeat(200_000)
        )
        .into_bytes();
        let size = bytes.len() as u64;
        let mut reader = CountingReader {
            inner: std::io::Cursor::new(bytes),
            bytes: 0,
        };
        let mut checks = 0;
        let result = hm_core::log::tail::locate_power_catchup_start_with(
            &mut super::CancellableReader {
                inner: &mut reader,
                cancelled: || {
                    checks += 1;
                    checks >= 3
                },
            },
            size,
            0,
            &mut |_| {},
        );
        assert!(result.is_err());
        assert!(
            reader.bytes > 0 && reader.bytes < size as usize,
            "扫描应在下个 IO 分块中止，不能读完旧文件才发现取消"
        );
    }

    #[tokio::test]
    async fn catchup_cancels_during_cache_read_and_prescan_without_feeding_history() {
        let bytes = (0..4000)
            .map(|i| format!("D 10:00:00.0000000 GameState.DebugPrintPower() - line {i}\n"))
            .collect::<String>()
            .into_bytes();
        let size = bytes.len() as u64;
        for cache in [true, false] {
            super::SINGLE_READ_MAX_OVERRIDE
                .with(|limit| limit.set(Some(if cache { size } else { 0 })));
            let mut reader = CountingReader {
                inner: std::io::Cursor::new(bytes.clone()),
                bytes: 0,
            };
            let original = vec!["D 09:59:00.0000000 old deck".to_owned()];
            let mut decks = original.clone();
            let mut checks = 0;
            let mut fed = Vec::new();
            let result = super::replay_power_stream_controlled(
                &mut reader,
                super::ReplayRange {
                    start: 0,
                    end: size,
                },
                &mut decks,
                super::CatchupScenes {
                    lines: &[],
                    anchor: 0,
                    boundary: None,
                },
                super::ReplayClock {
                    tz: &super::LocalOffset::utc(),
                    decks_anchor: 0,
                    power_anchor: 0,
                },
                super::ReplayCallbacks {
                    feed: &mut |out| fed.push(out),
                    on_chunk: &mut |_| {},
                    cancelled: &mut || {
                        checks += 1;
                        checks >= 3
                    },
                },
            )
            .await;
            super::SINGLE_READ_MAX_OVERRIDE.with(|limit| limit.set(None));
            assert!(matches!(result, Err(super::CatchupError::Cancelled)));
            assert!(
                reader.bytes > 0 && reader.bytes < size as usize,
                "cache={cache}"
            );
            assert!(fed.is_empty(), "准备阶段取消后不能向引擎投递任何旧输入");
            assert_eq!(decks, original);
        }
    }

    #[test]
    fn catchup_completion_forces_a_session_check_and_cancellation_stays_set() {
        let logs = tempfile::tempdir().unwrap();
        let old = logs.path().join("Hearthstone_2026_11_01_15_36_15");
        let new = logs.path().join("Hearthstone_2026_11_02_20_53_00");
        std::fs::create_dir(&old).unwrap();
        let mut cancellation = super::SessionCancellation::new(Some(logs.path().into()), Some(old));
        assert!(!cancellation.check(true));
        std::fs::create_dir(&new).unwrap();
        assert!(cancellation.check(true), "收口检查不能被 400 ms 节流跳过");
        // 路径是 tempfile 根下显式创建的新会话空目录。
        std::fs::remove_dir(&new).unwrap();
        assert!(cancellation.check(false), "旧回放一旦取消就不能再继续");
    }

    #[tokio::test]
    async fn catchup_stops_between_chunks_when_a_new_session_appears() {
        let logs = tempfile::tempdir().expect("日志根");
        let old_session = logs.path().join("Hearthstone_2026_11_01_15_36_15");
        let new_session = logs.path().join("Hearthstone_2026_11_02_20_52_55");
        std::fs::create_dir(&old_session).unwrap();
        let text = (0..4000)
            .map(|i| format!("D 10:00:00.0000000 GameState.DebugPrintPower() - line {i}\n"))
            .collect::<String>();
        let size = text.len() as u64;
        assert!(size > 3 * hm_core::log::tail::CATCHUP_CHUNK);
        let mut reader = std::io::Cursor::new(text.into_bytes());
        let original_decks = vec!["D 09:59:00.0000000 old deck".to_owned()];
        let mut decks = original_decks.clone();
        let mut fed_lines = 0;
        let result = super::replay_power_stream_controlled(
            &mut reader,
            super::ReplayRange {
                start: 0,
                end: size,
            },
            &mut decks,
            super::CatchupScenes {
                lines: &[],
                anchor: 0,
                boundary: None,
            },
            super::ReplayClock {
                tz: &super::LocalOffset::utc(),
                decks_anchor: 0,
                power_anchor: 0,
            },
            super::ReplayCallbacks {
                feed: &mut |out| {
                    if let super::ReplayOut::Batches(batches) = out {
                        fed_lines += batches
                            .iter()
                            .filter(|b| b.kind == hm_core::log::tail::LogKind::Power)
                            .map(|b| b.lines.len())
                            .sum::<usize>();
                        if !new_session.exists() {
                            std::fs::create_dir(&new_session).unwrap();
                        }
                    }
                },
                on_chunk: &mut |_| {},
                cancelled: &mut || {
                    super::find_newest_session_dir(logs.path())
                        .is_some_and(|latest| latest != old_session)
                },
            },
        )
        .await;
        assert!(matches!(result, Err(super::CatchupError::Cancelled)));
        assert!(
            fed_lines > 0 && fed_lines < 4000,
            "换会话后不能继续回放旧局"
        );
        assert_eq!(decks, original_decks, "取消不能丢失调用方持有的 Decks 行");
    }

    /// IR2-H-07 ①：回放区间只读一遍——跨日回退预扫与回放共用同一份字节（旧实现先预扫读一遍、
    /// 回放再按块读一遍 ≈ 2 × 区间）。读取字节总和 ≤ 1.05 × 区间，且每一行照常回放；
    /// 强制走分块两遍的路径时逐行结果相同。
    #[tokio::test]
    async fn catchup_replay_reads_the_range_once() {
        let mut text = String::new();
        for i in 0..4000 {
            text.push_str(&format!(
                "D 10:{:02}:{:02}.0000000 GameState.DebugPrintPower() - line {i}\n",
                (i / 60) % 60,
                i % 60
            ));
        }
        let size = text.len() as u64;
        assert!(size > 3 * hm_core::log::tail::CATCHUP_CHUNK, "至少跨四块");
        let bytes = text.into_bytes();
        let run = |bytes: Vec<u8>| async move {
            let mut reader = CountingReader {
                inner: std::io::Cursor::new(bytes),
                bytes: 0,
            };
            let mut decks: Vec<String> = Vec::new();
            let mut lines: Vec<String> = Vec::new();
            let utc = super::LocalOffset::utc();
            let boundary = super::replay_power_stream(
                &mut reader,
                super::ReplayRange {
                    start: 0,
                    end: size,
                },
                &mut decks,
                super::ReplayClock {
                    tz: &utc,
                    decks_anchor: 0,
                    power_anchor: 1_789_603_200_000 + 12 * 3_600_000,
                },
                &mut |out| {
                    if let super::ReplayOut::Batches(b) = out {
                        lines.extend(b.into_iter().flat_map(|x| x.lines));
                    }
                },
                &mut |_| {},
            )
            .await
            .expect("回放");
            (reader.bytes, lines, boundary)
        };
        let (read, lines, boundary) = run(bytes.clone()).await;
        assert_eq!(lines.len(), 4000, "每一行都在追赶里回放");
        assert_eq!(boundary, size);
        assert!(
            read as f64 <= 1.05 * size as f64,
            "回放区间读了 {read} 字节（区间 {size}）：应只读一遍"
        );
        // 对照：强制分块读两遍，逐行结果相同（读的字节约是两倍）
        super::SINGLE_READ_MAX_OVERRIDE.with(|c| c.set(Some(0)));
        let (read_twice, lines_twice, _) = run(bytes).await;
        super::SINGLE_READ_MAX_OVERRIDE.with(|c| c.set(None));
        assert_eq!(lines_twice, lines);
        assert!(
            read_twice as f64 >= 1.9 * size as f64,
            "对照路径读两遍：{read_twice}"
        );
    }

    /// B1-08：没有 Decks 也要预扫回放区间，把文件尾锚定的首行日期**最先**交给 Tracker。
    #[tokio::test]
    async fn replay_emits_tail_day_hint_first_even_without_decks() {
        const DAY1: i64 = 1_789_603_200_000; // 2026-09-17 00:00（墙钟帧）
        let text = "D 23:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME\n\
                    D 23:30:00.0000000 GameState.DebugPrintPower() - A\n\
                    D 21:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME\n";
        let size = text.len() as u64;
        let mut reader = std::io::Cursor::new(text.as_bytes().to_vec());
        let mut decks: Vec<String> = Vec::new();
        let mut fed: Vec<super::ReplayOut> = Vec::new();
        // mtime：次日 21:05（墙钟帧）锚死末行；23:30 → 21:00 是一次 >1 h 的回退 → 首行在前一天
        let anchor = DAY1 + 24 * 3_600_000 + 21 * 3_600_000 + 5 * 60_000;
        let utc = super::LocalOffset::utc();
        super::replay_power_stream(
            &mut reader,
            super::ReplayRange {
                start: 0,
                end: size,
            },
            &mut decks,
            super::ReplayClock {
                tz: &utc,
                decks_anchor: 0,
                power_anchor: anchor,
            },
            &mut |out| fed.push(out),
            &mut |_| {},
        )
        .await
        .expect("回放");
        assert_eq!(
            fed.first(),
            Some(&super::ReplayOut::DayHint(Some(
                hm_core::log::time::CatchupDayHint {
                    day_ms: DAY1,
                    first_tod_ms: 23 * 3_600_000,
                }
            ))),
            "首个出口必须是起始日"
        );
        assert!(fed[1..]
            .iter()
            .all(|o| !matches!(o, super::ReplayOut::DayHint(_))));
    }

    /// 回放起点之前的观战判定（`tail::plan_catchup_spectate` 的三种结论），驱动里直接给出。
    #[derive(Debug, Clone, Copy)]
    enum Head<'a> {
        /// 窗口内最近的是退出标记，或窗口已到文件头：照常补记
        Clear,
        /// 反扫命中的「进入观战」行：作为追赶的开头重放
        Replay(&'a str),
        /// 窗口内没有观战标记：挂追赶守卫。`floor` 是反扫窗口下界之后的第一行（读不到为 `None`）
        Guard { floor: Option<&'a str> },
    }

    /// IR-A-02-r1 用例的驱动（`marker` = 反扫重放的观战标记，没有即 `Head::Clear`）。
    async fn catchup_matches(power_text: &str, loading: &[String], marker: Option<&str>) -> usize {
        catchup_matches_with(
            power_text,
            loading,
            marker.map_or(Head::Clear, Head::Replay),
        )
        .await
    }

    /// 照 `LogWatcher::run_catchup` 的顺序跑一遍冷启动追赶——LoadingScreen 整批交给 Tracker（第 2 步）
    /// → 回放起点之前的观战判定（`replay_spectate_marker`：重放标记行 / 挂守卫）→ Power 分块回放
    /// （场景行按日志时间插进去）→ 撤守卫、收口（`finish_catchup`）。返回追赶补记的战绩数。
    async fn catchup_matches_with(power_text: &str, loading: &[String], head: Head<'_>) -> usize {
        // 2026-09-10 21:45（UTC，引擎按 UTC 折日：epoch 与墙钟同值）
        const MTIME: i64 = 1_789_076_700_000;
        let dir = tempfile::tempdir().expect("临时目录");
        let db = hm_data::cards::CardsDb::new(
            dir.path().join("cards"),
            hm_data::cards::db::CardsDbOptions::default(),
        );
        let rules = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules");
        let mut e = crate::engine::Engine::with_local_tz(
            std::sync::Arc::new(db),
            "zhCN",
            &rules,
            hm_data::clock::LocalTz::Fixed(0),
        );
        // 会话目录（炉石启动时刻）早于所有用例里的日志行
        e.reset_session(
            "Logs/Hearthstone_2026_09_10_18_00_00",
            MTIME,
            hm_core::log::arena::SessionAnchor::default(),
        );
        e.feed_loading(loading);
        // `replay_spectate_marker`：重放标记行 / 挂守卫，交回场景交错的时间边界（IR-A-02-r2 / r3）
        let (guarded, boundary) = match head {
            Head::Clear => (false, None),
            Head::Replay(line) => {
                e.feed_power(&[line.to_string()], true);
                (false, Some(line))
            }
            Head::Guard { floor } => {
                e.set_spectate_guard(true);
                (true, floor)
            }
        };
        let tz = e.local_offset().clone();
        let size = power_text.len() as u64;
        let mut reader = std::io::Cursor::new(power_text.as_bytes().to_vec());
        let mut decks: Vec<String> = Vec::new();
        super::replay_power_stream_with_scenes(
            &mut reader,
            super::ReplayRange {
                start: 0,
                end: size,
            },
            &mut decks,
            super::CatchupScenes {
                lines: loading,
                anchor: MTIME,
                boundary,
            },
            super::ReplayClock {
                tz: &tz,
                decks_anchor: 0,
                power_anchor: MTIME,
            },
            &mut |out| match out {
                super::ReplayOut::DayHint(hint) => e.set_catchup_day_hint(hint),
                super::ReplayOut::Batches(batches) => {
                    e.set_log_anchor(MTIME);
                    e.feed_catchup_batches(&batches);
                }
                super::ReplayOut::RestDecks(rest) => e.feed_decks(&rest),
            },
            &mut |_| {},
        )
        .await
        .expect("回放");
        if guarded {
            e.set_spectate_guard(false);
        }
        e.finish_power_catchup();
        e.take_matches().len()
    }

    /// 真实竞技场对局（21:37:31 起，自己排队进的那一局）。
    fn own_arena_game() -> String {
        std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/golden/power/real-arena-underground-2026-09-10/input.log"),
        )
        .expect("读真实 Power.log 夹具")
    }

    fn scene(at: &str, prev: &str, curr: &str) -> String {
        format!("D {at}.0000000 LoadingScreen.OnSceneLoaded() - prevMode={prev} currMode={curr}")
    }

    fn mark(at: &str, token: &str) -> String {
        format!("D {at}.0000000 ================== {token} ==================")
    }

    /// IR-A-02-r1：IR-A-02 只兜住实时路径——冷启动追赶时 LoadingScreen 先于 Power 整段回放、不与
    /// Power 交错，场景兜底在观战标记被回放出来之前就跑完了。追赶窗口内「观战一局 → 只打
    /// End Spectator Game → 回主界面 → 竞技场 → 自己排队」的那一局仍按观战拦下，重启 HearthMate
    /// 后追赶补记不出来。修后场景切换按日志时间插进 Power 回放，只喂观战兜底：这一局照常补记。
    /// 对照：连看同一好友、在竞技场界面点开好友观战、回放起点之前的旧场景切换，三种都不得被误伤。
    #[tokio::test]
    async fn catchup_clears_stale_spectating_when_queueing_an_own_game() {
        let game = own_arena_game();
        // 夹具：没有观战时这一局在追赶里照常补记
        let plain = catchup_matches(
            &game,
            &[
                scene("21:30:00", "HUB", "DRAFT"),
                scene("21:37:30", "DRAFT", "GAMEPLAY"),
            ],
            None,
        )
        .await;
        assert_eq!(plain, 1, "夹具：无观战时追赶补记 1 局");

        // 陈旧观战：观战标记在回放区间里
        let stale = format!(
            "{}\n{}\n{game}",
            mark("21:00:00", "Begin Spectating 1st player"),
            mark("21:20:00", "End Spectator Game"),
        );
        let loading = [
            scene("20:59:58", "HUB", "GAMEPLAY"),
            scene("21:20:05", "GAMEPLAY", "HUB"),
            scene("21:30:00", "HUB", "DRAFT"),
            scene("21:37:30", "DRAFT", "GAMEPLAY"),
        ];
        assert_eq!(
            catchup_matches(&stale, &loading, None).await,
            1,
            "追赶窗口里自己排队进的对局不是观战，必须补记"
        );
        // 陈旧观战：观战标记在回放起点之前（反扫命中、作为追赶开头重放）
        let after_marker = format!("{}\n{game}", mark("21:20:00", "End Spectator Game"));
        assert_eq!(
            catchup_matches(
                &after_marker,
                &loading,
                Some(&mark("21:00:00", "Begin Spectating 1st player")),
            )
            .await,
            1,
            "反扫重放的旧观战标记之后自己排队的对局也要补记"
        );

        // 对照 1：连看同一好友——局间回主界面、Start Spectator Game 把人拉进下一局
        let rewatch = format!(
            "{}\n{}\n{}\n{game}",
            mark("21:00:00", "Begin Spectating 1st player"),
            mark("21:20:00", "End Spectator Game"),
            mark("21:37:00", "Start Spectator Game"),
        );
        let rewatch_loading = [
            scene("20:59:58", "HUB", "GAMEPLAY"),
            scene("21:20:05", "GAMEPLAY", "HUB"),
            scene("21:37:30", "HUB", "GAMEPLAY"),
        ];
        assert_eq!(
            catchup_matches(&rewatch, &rewatch_loading, None).await,
            0,
            "连看好友仍是观战"
        );

        // 对照 2：在竞技场界面点开好友观战（观战标记先于进入 GAMEPLAY）
        let from_draft = format!(
            "{}\n{game}",
            mark("21:37:29", "Begin Spectating 2nd player")
        );
        let draft_loading = [
            scene("21:30:00", "HUB", "DRAFT"),
            scene("21:37:30", "DRAFT", "GAMEPLAY"),
        ];
        assert_eq!(
            catchup_matches(&from_draft, &draft_loading, None).await,
            0,
            "刚点开的观战不得被兜底清掉"
        );

        // 对照 3：回放起点之前的旧场景切换（早于反扫重放的观战标记）不得触发兜底——
        // 观战标记是提前单独重放的，时间上更早的「对战模式 → 对局」若按回放顺序喂兜底，
        // 会把真实的观战当成陈旧的清掉，被观战的那一局落成自己的战绩
        let old_loading = [
            scene("19:00:00", "HUB", "TOURNAMENT"),
            scene("20:00:00", "TOURNAMENT", "GAMEPLAY"),
            scene("20:30:00", "GAMEPLAY", "HUB"),
            scene("21:37:30", "HUB", "GAMEPLAY"),
        ];
        assert_eq!(
            catchup_matches(
                &game,
                &old_loading,
                Some(&mark("21:37:00", "Begin Spectating 1st player"))
            )
            .await,
            0,
            "被观战的那一局不得因更早的场景切换被当成自己的对局"
        );
    }

    /// IR-A-02-r2：观战那一局整段早于回放起点（它的 CREATE_GAME 不在 64 MiB 窗口里，窗口内最早的一局
    /// 就是自己排队的这一局）时，反扫只重放 `Begin Spectating`，其后「回主界面 → 竞技场 → 自己排队」的
    /// 场景切换也全都早于回放起点。r1 以「回放区间第一批 Power 行」为界，这些切换一律只推进场景状态、
    /// 不喂兜底，窗口内第一局仍按观战拦下。修后按日志时间、以重放的观战标记为界：晚于标记的切换照常喂兜底。
    /// 对照：在竞技场界面点开好友观战、标记同样早于回放起点——标记之后的第一次切换看到的是「新」标记，
    /// 不得清（只按时间判「活」、却把标记之前的切换也记成「见过标记」的写法会在这里把观战落成战绩）。
    #[tokio::test]
    async fn catchup_first_own_game_after_pre_replay_spectating_is_recorded() {
        let game = own_arena_game();
        let loading = [
            scene("20:59:58", "HUB", "GAMEPLAY"),
            scene("21:20:05", "GAMEPLAY", "HUB"),
            scene("21:30:00", "HUB", "DRAFT"),
            scene("21:37:30", "DRAFT", "GAMEPLAY"),
        ];
        assert_eq!(
            catchup_matches(
                &game,
                &loading,
                Some(&mark("21:00:00", "Begin Spectating 1st player")),
            )
            .await,
            1,
            "观战标记与自己排队的场景切换都早于回放起点：窗口内第一局是自己的，必须补记"
        );

        // 对照 4：竞技场界面点开好友观战，标记与两次切换都早于回放起点（被观战的那局即窗口内第一局）
        let draft_loading = [
            scene("21:30:00", "HUB", "DRAFT"),
            scene("21:37:30", "DRAFT", "GAMEPLAY"),
        ];
        assert_eq!(
            catchup_matches(
                &game,
                &draft_loading,
                Some(&mark("21:37:29", "Begin Spectating 2nd player")),
            )
            .await,
            0,
            "回放起点之前刚点开的观战不得被兜底清掉"
        );
    }

    /// IR-A-02-r3：回放起点之前 64 MiB 内找不到任何观战标记（窗口又没到文件头）时挂追赶守卫，整次追赶
    /// 一律不补记——自己排队进的对局也拦。守卫是「无法确认」，比「确知在观战」更弱：反扫窗口之内（按日志
    /// 时间晚于窗口下界那一行）从自己排队的界面进对局、其间没有观战标记，此后的对局就是自己的，撤守卫照常补记。
    /// 对照：早于窗口下界的「自己排队 → 对局」不能撤（它与窗口下界之间可能有没扫到的观战标记）；
    /// 读不到窗口下界那一行时退回「首批 Power」为界，照旧不补记。
    #[tokio::test]
    async fn catchup_guard_is_released_by_a_self_queued_game_inside_the_scanned_window() {
        let game = own_arena_game();
        let floor = "D 21:00:00.0000000 PowerTaskList.DebugPrintPower() - BLOCK_END";
        let queued = [
            scene("21:30:00", "HUB", "DRAFT"),
            scene("21:37:30", "DRAFT", "GAMEPLAY"),
        ];
        assert_eq!(
            catchup_matches_with(&game, &queued, Head::Guard { floor: Some(floor) }).await,
            1,
            "反扫窗口之内自己排队进的对局不是观战，必须补记"
        );

        // 对照 5：「自己排队 → 对局」早于窗口下界（21:35），此后从主界面被拉进对局
        let late_floor = "D 21:35:00.0000000 PowerTaskList.DebugPrintPower() - BLOCK_END";
        let old_queue = [
            scene("21:00:00", "HUB", "DRAFT"),
            scene("21:30:00", "DRAFT", "GAMEPLAY"),
            scene("21:36:00", "GAMEPLAY", "HUB"),
            scene("21:37:30", "HUB", "GAMEPLAY"),
        ];
        assert_eq!(
            catchup_matches_with(
                &game,
                &old_queue,
                Head::Guard {
                    floor: Some(late_floor)
                },
            )
            .await,
            0,
            "早于反扫窗口的自己排队不能撤守卫"
        );

        // 对照 6：读不到窗口下界那一行
        assert_eq!(
            catchup_matches_with(&game, &queued, Head::Guard { floor: None }).await,
            0,
            "无法确认边界时照旧不补记"
        );
    }

    /// IR-A-02-r1：场景切换按日志时间插进 Power 回放（批次标 Loading）：回放起点之前的排在最前、
    /// 两行 Power 之间的插在中间、最后一行 Power 之后的收尾补发；没有场景行时批次与只插 Decks 相同。
    #[tokio::test]
    async fn catchup_scene_lines_interleave_by_log_time() {
        use hm_core::log::tail::LogKind;
        const MTIME: i64 = 1_789_076_700_000; // 2026-09-10 21:45（UTC）
        let text = "D 20:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME\n\
                    D 20:10:00.0000000 GameState.DebugPrintPower() - A\n";
        let size = text.len() as u64;
        let run = |scene_lines: Vec<String>| async move {
            let mut reader = std::io::Cursor::new(text.as_bytes().to_vec());
            let mut decks: Vec<String> = Vec::new();
            let utc = super::LocalOffset::utc();
            let mut kinds: Vec<(LogKind, usize)> = Vec::new();
            super::replay_power_stream_with_scenes(
                &mut reader,
                super::ReplayRange {
                    start: 0,
                    end: size,
                },
                &mut decks,
                super::CatchupScenes {
                    lines: &scene_lines,
                    anchor: MTIME,
                    boundary: None,
                },
                super::ReplayClock {
                    tz: &utc,
                    decks_anchor: 0,
                    power_anchor: MTIME,
                },
                &mut |out| {
                    if let super::ReplayOut::Batches(b) = out {
                        kinds.extend(b.into_iter().map(|x| (x.kind, x.lines.len())));
                    }
                },
                &mut |_| {},
            )
            .await
            .expect("回放");
            kinds
        };
        let scenes = vec![
            scene("19:59:00", "HUB", "TOURNAMENT"),
            scene("20:05:00", "TOURNAMENT", "GAMEPLAY"),
            scene("20:30:00", "GAMEPLAY", "HUB"),
        ];
        assert_eq!(
            run(scenes).await,
            vec![
                (LogKind::Loading, 1),
                (LogKind::Power, 1),
                (LogKind::Loading, 1),
                (LogKind::Power, 1),
                (LogKind::Loading, 1),
            ]
        );
        assert_eq!(run(Vec::new()).await, vec![(LogKind::Power, 2)]);
    }

    /// IR-A-02-r2 / r3：时间边界把场景切换分成两段——排在边界之前的先发（Loading），随后一个空 Power
    /// 批次作信号，其余照常按时间插进 Power 回放；边界行本身不交出去。边界隔着午夜（23:50 → 次日
    /// 00:10）时，场景交错的前向展开要从边界那一天起算：只按回放区间起算会把边界折到次日 23:50，
    /// 三次切换全被排到边界之前、回放区间再整体晚一天。不带时间的边界不采用。
    #[tokio::test]
    async fn catchup_scene_boundary_splits_scene_lines_by_log_time() {
        use hm_core::log::tail::LogKind;
        const MTIME: i64 = 1_789_086_600_000; // 2026-09-11 00:30（UTC）
        let text = "D 00:10:00.0000000 GameState.DebugPrintPower() - CREATE_GAME\n\
                    D 00:20:00.0000000 GameState.DebugPrintPower() - A\n";
        let size = text.len() as u64;
        let scene_lines = vec![
            scene("23:40:00", "HUB", "TOURNAMENT"),
            scene("23:55:00", "TOURNAMENT", "GAMEPLAY"),
            scene("00:15:00", "GAMEPLAY", "HUB"),
        ];
        let run = |boundary: Option<&'static str>| {
            let scene_lines = scene_lines.clone();
            async move {
                let mut reader = std::io::Cursor::new(text.as_bytes().to_vec());
                let mut decks: Vec<String> = Vec::new();
                let utc = super::LocalOffset::utc();
                let mut kinds: Vec<(LogKind, usize)> = Vec::new();
                super::replay_power_stream_with_scenes(
                    &mut reader,
                    super::ReplayRange {
                        start: 0,
                        end: size,
                    },
                    &mut decks,
                    super::CatchupScenes {
                        lines: &scene_lines,
                        anchor: MTIME,
                        boundary,
                    },
                    super::ReplayClock {
                        tz: &utc,
                        decks_anchor: 0,
                        power_anchor: MTIME,
                    },
                    &mut |out| {
                        if let super::ReplayOut::Batches(b) = out {
                            kinds.extend(b.into_iter().map(|x| (x.kind, x.lines.len())));
                        }
                    },
                    &mut |_| {},
                )
                .await
                .expect("回放");
                kinds
            }
        };
        assert_eq!(
            run(Some(
                "D 23:50:00.0000000 GameState.DebugPrintPower() - floor"
            ))
            .await,
            vec![
                (LogKind::Loading, 1),
                (LogKind::Power, 0),
                (LogKind::Loading, 1),
                (LogKind::Power, 1),
                (LogKind::Loading, 1),
                (LogKind::Power, 1),
            ]
        );
        let unbounded = vec![
            (LogKind::Loading, 2),
            (LogKind::Power, 1),
            (LogKind::Loading, 1),
            (LogKind::Power, 1),
        ];
        assert_eq!(run(None).await, unbounded);
        assert_eq!(
            run(Some("no timestamp here")).await,
            unbounded,
            "不带时间的边界不采用"
        );
    }

    /// IR-A-02-r3：挂守卫时的时间边界取反扫窗口下界之后第一整行带时间的行——下界落在行中时那半行
    /// 不算、不带时间的行跳过；探测范围内没有完整的带时间行给 `None`。
    #[test]
    fn guard_boundary_is_the_first_timed_line_after_the_window_floor() {
        let text = "D 20:59:59.0000000 GameState.DebugPrintPower() - half\n\
                    not a log line\r\n\
                    D 21:00:00.0000000 GameState.DebugPrintPower() - floor\r\n\
                    D 21:00:01.0000000 GameState.DebugPrintPower() - next\n";
        let size = text.len() as u64;
        let mut cur = std::io::Cursor::new(text.as_bytes().to_vec());
        assert_eq!(
            super::first_timed_line_after(&mut cur, 5, size).expect("读"),
            Some("D 21:00:00.0000000 GameState.DebugPrintPower() - floor".to_string())
        );
        // 探测范围里第二行没读完：只剩半行，不采用
        let first_nl = text.find('\n').expect("换行") as u64;
        assert_eq!(
            super::first_timed_line_after(&mut cur, 5, first_nl + 3).expect("读"),
            None
        );
        assert_eq!(
            super::first_timed_line_after(&mut cur, size, size).expect("读"),
            None
        );
        // 下界落在一行观战标记中间：标记紧挨着边界，不给边界
        let straddle = "D 20:59:59.0000000 ================== Begin Spectating 1st player ==================\n\
                        D 21:00:00.0000000 GameState.DebugPrintPower() - floor\n";
        let mut cur = std::io::Cursor::new(straddle.as_bytes().to_vec());
        assert_eq!(
            super::first_timed_line_after(&mut cur, 5, straddle.len() as u64).expect("读"),
            None
        );
    }

    /// B1-14（CR-03 那一半）：mtime 是 epoch、行内时刻是本地墙钟。UTC+8 下 mtime = 本地 22:31，
    /// Power 20:00 与 Loading 21:00 必须按 Power → Loading 发出；锚点不换进墙钟帧时
    /// 单次午夜回卷的 6 h 窗口切在错的位置，21:00 的离场被折到前一天、排到对局之前。
    #[test]
    fn poll_merge_folds_on_wall_clock_anchors() {
        let power = vec!["D 20:00:00.0000000 GameState.DebugPrintPower() - p".to_string()];
        let loading = vec![
            "D 21:00:00.0000000 LoadingScreen.OnSceneLoaded() - prevMode=GAMEPLAY currMode=HUB"
                .to_string(),
        ];
        // 本地 2026-09-17 22:31（UTC+8）= 14:31Z
        let mtime = 1_789_603_200_000 + 14 * 3_600_000 + 31 * 60_000;
        let kinds = |tz: &super::LocalOffset| -> Vec<hm_core::log::tail::LogKind> {
            super::merge_poll_batches(
                tz,
                super::PollLines {
                    power: &power,
                    loading: &loading,
                    decks: &[],
                },
                [mtime, mtime, mtime],
            )
            .into_iter()
            .map(|b| b.kind)
            .collect()
        };
        use hm_core::log::tail::LogKind;
        assert_eq!(
            kinds(&super::LocalOffset::fixed(480)),
            vec![LogKind::Power, LogKind::Loading]
        );
        // 对照：同样的 epoch 锚按 UTC 折日（= 换帧被删掉的样子）顺序颠倒
        assert_eq!(
            kinds(&super::LocalOffset::utc()),
            vec![LogKind::Loading, LogKind::Power]
        );
    }

    /// B1-14（追赶那一半）：`replay_power_stream` 收 epoch 锚点、按注入的时区换帧。
    /// UTC+8、两个 mtime 都是本地 22:31：Power 20:00 的对局先于 Decks 21:00 的排队。
    #[tokio::test]
    async fn catchup_interleave_folds_on_wall_clock_anchors() {
        let text = "D 20:00:00.0000000 GameState.DebugPrintPower() - CREATE_GAME\n";
        let size = text.len() as u64;
        let mtime = 1_789_603_200_000 + 14 * 3_600_000 + 31 * 60_000;
        let run = |tz: super::LocalOffset| {
            let mut reader = std::io::Cursor::new(text.as_bytes().to_vec());
            let mut decks = vec!["I 21:00:00.0000000 Finding Game With Deck:".to_string()];
            async move {
                let mut kinds = Vec::new();
                super::replay_power_stream(
                    &mut reader,
                    super::ReplayRange {
                        start: 0,
                        end: size,
                    },
                    &mut decks,
                    super::ReplayClock {
                        tz: &tz,
                        decks_anchor: mtime,
                        power_anchor: mtime,
                    },
                    &mut |out| match out {
                        super::ReplayOut::Batches(b) => kinds.extend(b.into_iter().map(|x| x.kind)),
                        super::ReplayOut::RestDecks(_) => {
                            kinds.push(hm_core::log::tail::LogKind::Decks);
                        }
                        super::ReplayOut::DayHint(_) => {}
                    },
                    &mut |_| {},
                )
                .await
                .expect("回放");
                kinds
            }
        };
        use hm_core::log::tail::LogKind;
        assert_eq!(
            run(super::LocalOffset::fixed(480)).await,
            vec![LogKind::Power, LogKind::Decks],
            "Decks 21:00 在对局 20:00 之后"
        );
        assert_eq!(
            run(super::LocalOffset::utc()).await,
            vec![LogKind::Decks, LogKind::Power],
            "对照：不换帧时 Decks 被折到前一天、插到对局之前"
        );
    }

    /// 每次 `read` 最多给 `max` 字节的读者（网络盘 / 杀软扫描造成的短读）。
    struct ShortReader {
        inner: std::io::Cursor<Vec<u8>>,
        max: usize,
    }

    impl std::io::Read for ShortReader {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = buf.len().min(self.max);
            std::io::Read::read(&mut self.inner, &mut buf[..n])
        }
    }

    impl std::io::Seek for ShortReader {
        fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
            self.inner.seek(pos)
        }
    }

    /// B1-11：短读不是 EOF。旧实现一次 `read` 读不满就 `break`：回放提前收口，剩余字节
    /// 改走增量（`catchup = false`）——旧对局按「现在」锚定时间、脱离观战守卫、按实时局落库。
    #[tokio::test]
    async fn short_reads_do_not_end_the_replay() {
        let mut text = String::new();
        for i in 0..3000 {
            text.push_str(&format!(
                "D 10:{:02}:{:02}.0000000 GameState.DebugPrintPower() - line {i}\n",
                (i / 60) % 60,
                i % 60
            ));
        }
        let size = text.len() as u64;
        assert!(size > 2 * hm_core::log::tail::CATCHUP_CHUNK, "至少跨三块");
        let mut reader = ShortReader {
            inner: std::io::Cursor::new(text.into_bytes()),
            max: 1000,
        };
        let mut decks: Vec<String> = Vec::new();
        let mut lines = 0usize;
        let utc = super::LocalOffset::utc();
        let boundary = super::replay_power_stream(
            &mut reader,
            super::ReplayRange {
                start: 0,
                end: size,
            },
            &mut decks,
            super::ReplayClock {
                tz: &utc,
                decks_anchor: 0,
                power_anchor: 1_789_603_200_000 + 12 * 3_600_000,
            },
            &mut |out| {
                if let super::ReplayOut::Batches(b) = out {
                    lines += b.iter().map(|x| x.lines.len()).sum::<usize>();
                }
            },
            &mut |_| {},
        )
        .await
        .expect("回放");
        assert_eq!(lines, 3000, "每一行都在追赶里回放");
        assert_eq!(boundary, size, "续读点在文件尾");
    }

    /// B1-06：截断标志按文件映射到各自的重置动作（下标同 `WATCHED_FILES`）。
    #[test]
    fn truncation_maps_to_per_file_resets() {
        use crate::engine::TruncationResets;
        assert_eq!(
            super::truncation_resets([false, false, true, false]),
            TruncationResets {
                decks: true,
                ..TruncationResets::default()
            },
            "只截断 Decks.log：只清 Decks"
        );
        assert_eq!(
            super::truncation_resets([false, false, false, true]),
            TruncationResets {
                arena: true,
                ..TruncationResets::default()
            }
        );
        let all = super::truncation_resets([true, true, true, true]);
        assert!(all.power && all.loading && all.decks && all.arena);
        assert!(!super::truncation_resets([false; 4]).any());
    }

    /// B1-15：有文件读失败时其余两路先暂存，补读成功后一起归并；超时放行；截断丢旧行。
    #[test]
    fn held_lines_wait_for_the_failed_file() {
        let v = |s: &[&str]| s.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
        let mut h = super::HeldLines::default();
        // Power 读失败：Loading 的离场先攒着
        let out = h.take_or_hold(true, 1_000, [v(&[]), v(&["leave"]), v(&[])], [false; 3]);
        assert!(out.iter().all(Vec::is_empty), "本拍不放行");
        assert!(h.is_holding());
        // 下一拍 Power 补读成功：两路一起交给归并
        let out = h.take_or_hold(false, 1_400, [v(&["complete"]), v(&[]), v(&[])], [false; 3]);
        assert_eq!(out, [v(&["complete"]), v(&["leave"]), v(&[])]);
        assert!(!h.is_holding());
        // 一直读不了：超过上限照常放行，不能把其它文件也卡死
        let _ = h.take_or_hold(true, 10_000, [v(&[]), v(&["a"]), v(&[])], [false; 3]);
        let out = h.take_or_hold(
            true,
            10_000 + super::HOLD_ON_READ_FAILURE_MS,
            [v(&[]), v(&["b"]), v(&[])],
            [false; 3],
        );
        assert_eq!(out[1], v(&["a", "b"]));
        // 截断：该文件暂存的旧行作废
        let _ = h.take_or_hold(true, 20_000, [v(&[]), v(&["old"]), v(&[])], [false; 3]);
        let out = h.take_or_hold(
            false,
            20_400,
            [v(&[]), v(&["new"]), v(&[])],
            [false, true, false],
        );
        assert_eq!(out[1], v(&["new"]));
    }

    /// B1-15：`read_failed` 只记本次读（ENOENT 不算），下一次读开头清零。
    #[test]
    fn read_failed_flag_is_per_read() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut missing = TailState::new(dir.path().join("Arena.log"));
        let _ = missing.read_new();
        assert!(!missing.read_failed(), "文件还没生成不算失败");
        let mut t = TailState::new(dir.path().join("Power.log"));
        std::fs::write(dir.path().join("Power.log"), "a\n").expect("写夹具");
        let _ = t.read_new();
        assert!(!t.read_failed());
        t.note_failure(&std::io::Error::other("locked"));
        assert!(t.read_failed());
        let _ = t.read_new();
        assert!(!t.read_failed(), "下一次读开头清零");
    }

    #[test]
    fn error_label_prefers_errno() {
        let e = std::io::Error::from_raw_os_error(13);
        assert_eq!(error_label(&e), "os error 13");
        let e2 = std::io::Error::other("boom");
        assert_eq!(error_label(&e2), "boom");
    }

    /// WCH-09：跳到文件尾时读不到长度（不是文件不存在）：保持原偏移、记一次读失败，下一次读先重试
    /// 跳尾——偏移落到 0 会把整份历史当实时行重放。文件还没生成时照旧从 0 起。
    #[test]
    fn seek_to_end_keeps_the_offset_when_the_length_is_unreadable() {
        let dir = tempfile::tempdir().expect("临时目录");
        let real = dir.path().join("Power.log");
        std::fs::write(&real, "history 1\nhistory 2\n").expect("写夹具");
        let mut tail = TailState::new(dir.path().join("Power\0.log"));
        tail.seek_to(5);
        tail.seek_to_end();
        assert_eq!(tail.offset(), 5, "读不到长度：保持原偏移");
        assert!(tail.read_failed());
        assert_eq!(tail.failures(), 1);
        tail.path = real.clone();
        assert!(tail.read_new().is_empty(), "重试跳尾：历史行不当新行读");
        assert_eq!(tail.offset(), std::fs::metadata(&real).expect("长度").len());
        std::fs::OpenOptions::new()
            .append(true)
            .open(&real)
            .expect("打开")
            .write_all(b"live\n")
            .expect("追加");
        assert_eq!(tail.read_new(), vec!["live"]);
        let mut missing = TailState::new(dir.path().join("Arena.log"));
        missing.seek_to(7);
        missing.seek_to_end();
        assert_eq!(
            (missing.offset(), missing.failures()),
            (0, 0),
            "文件还没生成：从 0 起"
        );
    }

    /// WCH-05：回放时检测到会话取消（新会话目录建好又被删掉），Decks 行整份放回、引擎的追赶状态
    /// 作废，不计失败预算；下一拍仍在原会话里从头追赶，这一局照常补记。
    #[test]
    fn cancelled_replay_puts_decks_back_and_the_next_tick_replays_cleanly() {
        use super::{CatchupError, ReplayRange, POWER};
        use crate::context::AppContext;
        use tauri::Manager as _;
        let (app, dir) = crate::test_support::mock_app_with_ctx(&[]);
        let ctx = app.state::<AppContext>();
        ctx.engine().install(crate::test_support::test_engine());
        ctx.with(|c| c.hs_install_dir = dir.path().to_string_lossy().into_owned());
        let logs = dir.path().join("Logs");
        let session = logs.join("Hearthstone_2026_09_10_21_30_00");
        std::fs::create_dir_all(&session).expect("会话目录");
        std::fs::write(session.join("Power.log"), own_arena_game()).expect("写夹具");
        let mut w = LogWatcher::new();
        tauri::async_runtime::block_on(w.tick(app.handle()));
        assert_eq!(
            w.session_dir.as_deref(),
            Some(session.as_path()),
            "第一拍换到这个会话"
        );
        let decks = vec!["I 21:30:00.0000000 Finding Game With Deck:".to_owned()];
        w.pending_decks = decks.clone();
        ctx.engine()
            .with(|e| e.feed_power(&crate::test_support::real_arena_log_head(400), true));
        let newer = logs.join("Hearthstone_2026_09_10_22_00_00");
        std::fs::create_dir(&newer).expect("新会话目录");
        let mut file = std::fs::File::open(session.join("Power.log")).expect("打开");
        let end = file.metadata().expect("长度").len();
        let result = tauri::async_runtime::block_on(w.replay_power(
            app.handle(),
            &mut file,
            ReplayRange { start: 0, end },
            0,
            None,
        ));
        assert!(matches!(result, Err(CatchupError::Cancelled)));
        assert_eq!(w.pending_decks, decks, "Decks 行整份放回");
        assert!(
            !ctx.engine()
                .read(crate::engine::Engine::in_game)
                .expect("已装配"),
            "引擎里的追赶状态作废"
        );
        assert_eq!(w.slots[POWER].failures, 0, "会话取消不计失败预算");
        std::fs::remove_dir(&newer).expect("删掉新会话目录");
        for (i, slot) in w.slots.iter_mut().enumerate() {
            slot.pending = i == POWER;
        }
        tauri::async_runtime::block_on(w.tick(app.handle()));
        assert!(!w.catchup_pending(), "第二拍在原会话里追赶收口");
        assert!(w.pending_decks.is_empty(), "放回的 Decks 行随回放交出");
        assert_eq!(
            ctx.stores().match_snapshot().matches.len(),
            1,
            "这一局照常补记一次"
        );
    }

    /// TD-12：`CatchupError` 的 `Display` 与原错误串逐字相同（进 `logIngestError` 上屏）。
    #[test]
    fn catchup_error_display_matches_legacy_strings() {
        use super::CatchupError;
        let read = CatchupError::Read(std::io::Error::from_raw_os_error(13));
        assert_eq!(read.to_string(), "os error 13");
        let scan = CatchupError::Scan(hm_core::log::tail::TailError::Io(std::io::Error::other(
            "x",
        )));
        assert_eq!(scan.to_string(), "读日志分块失败：x");
        let missing = CatchupError::MissingPowerLog(std::path::PathBuf::from("/nope/Power.log"));
        assert_eq!(missing.to_string(), "读不到 /nope/Power.log");
    }
}

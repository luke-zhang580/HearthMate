//! 炉石日志目录轮询与四文件 tail 的 **IO 那一半**（`hs/logWatcher.ts`）。
//!
//! 纯算法（跨文件归并、反扫、分块、截断检测的判定）归 W1-parser 的
//! `hm_core::log::tail`；本模块只负责：
//!
//! - **目录轮询**：找 `Logs/Hearthstone_<时间戳>` 里最新的会话目录（400 ms / 1800 ms 两档）；
//! - **四文件 tail**：`Power.log` / `LoadingScreen.log` / `Decks.log` / `Arena.log`；
//! - **截断检测**：文件变短 = 炉石重开了同名文件，从头再读；
//! - **fd 生命周期**：换会话目录时关掉旧句柄。
//!
//! # 与 W1-parser 的接口
//!
//! 本波次 `hm_core::log::tail` 还没落地，这里**先自含实现**并把接口面收在
//! [`TailState`] 上：`hm_core::log::tail` 交付后，把 [`TailState::read_new`] 换成
//! 调用它的分块读取即可，调用方（[`LogWatcher::poll`]）一行不用改。
//! 接口名按约定占位：`hm_core::log::tail::{TailCursor, read_chunk}`。

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};

/// 炉石在跑时的轮询节拍。
pub const POLL_ACTIVE_MS: u64 = 400;
/// 炉石没在跑时的轮询节拍。
pub const POLL_IDLE_MS: u64 = 1800;
/// 单次读取的分块上限：追赶期日志能有几十 MB，一次全读会把内存顶爆。
pub const TAIL_CHUNK_BYTES: u64 = 1024 * 1024;

/// 我们关心的四个日志文件（顺序即喂给解析器的优先级）。
pub const WATCHED_FILES: [&str; 4] = ["Power.log", "LoadingScreen.log", "Decks.log", "Arena.log"];

/// 会话目录名的前缀（`Logs/Hearthstone_2026_09_19_10_11_12`）。
const SESSION_PREFIX: &str = "Hearthstone_";

/// 从 `Logs` 目录里挑最新的会话目录（纯函数，便于单测）。
///
/// 按**目录名**排序而不是 mtime：名字里就是时间戳，字典序即时间序，
/// 而 mtime 会被杀毒软件 / 备份工具改掉。
#[must_use]
pub fn newest_session_dir(entries: &[String]) -> Option<String> {
    entries
        .iter()
        .filter(|n| n.starts_with(SESSION_PREFIX))
        .max()
        .cloned()
}

/// 读目录并挑最新会话目录。读不到返回 `None`（不 panic）。
#[must_use]
pub fn find_newest_session_dir(logs_dir: &Path) -> Option<PathBuf> {
    let names: Vec<String> = std::fs::read_dir(logs_dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    newest_session_dir(&names).map(|n| logs_dir.join(n))
}

/// 单个文件的 tail 游标。
///
/// W2/W1-parser 接口占位：`hm_core::log::tail::TailCursor` 交付后，`offset` 与
/// 截断判定搬过去，本结构只留 `File` 句柄。
#[derive(Debug)]
pub struct TailState {
    path: PathBuf,
    file: Option<File>,
    /// 已读到的字节偏移
    offset: u64,
    /// 半行缓冲：一次 read 很可能切在行中间
    partial: String,
}

/// 一次 tail 的产出。
#[derive(Debug, Default, PartialEq, Eq)]
pub struct TailChunk {
    /// 完整的行（不含行尾）
    pub lines: Vec<String>,
    /// 文件变短了 = 炉石重开了同名文件，调用方要重置解析器状态
    pub truncated: bool,
}

/// 文件是否被截断（TS `logWatcher` 的同名判定）：当前长度 < 已读偏移。
#[must_use]
pub fn is_truncated(size: u64, offset: u64) -> bool {
    size < offset
}

impl TailState {
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        TailState {
            path,
            file: None,
            offset: 0,
            partial: String::new(),
        }
    }

    /// 从**文件末尾**开始跟（首次打开时用：不回放历史日志）。
    pub fn seek_to_end(&mut self) {
        self.offset = std::fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0);
    }

    /// 当前偏移（诊断 / 测试用）。
    #[must_use]
    pub fn offset(&self) -> u64 {
        self.offset
    }

    /// 读出新增的完整行。
    ///
    /// 文件不存在 / 读不动时返回空块（炉石还没生成这个文件是常态）。
    /// 单次最多读 [`TAIL_CHUNK_BYTES`]，剩下的下一拍继续——追赶期不把主线程钉住。
    ///
    /// W1-parser 交付后：这里换成 `hm_core::log::tail::read_chunk(&mut cursor, &mut file)`。
    pub fn read_new(&mut self) -> TailChunk {
        let Ok(meta) = std::fs::metadata(&self.path) else {
            // 文件还没出现：把句柄丢掉，下次重开
            self.file = None;
            return TailChunk::default();
        };
        let size = meta.len();
        let mut out = TailChunk::default();
        if is_truncated(size, self.offset) {
            // 炉石重开了同名文件：从头再读，并让调用方重置解析器
            self.offset = 0;
            self.partial.clear();
            self.file = None;
            out.truncated = true;
        }
        if size == self.offset {
            return out;
        }
        if self.file.is_none() {
            self.file = File::open(&self.path).ok();
        }
        let Some(file) = self.file.as_mut() else {
            return out;
        };
        if file.seek(SeekFrom::Start(self.offset)).is_err() {
            self.file = None;
            return out;
        }
        let want = usize::try_from((size - self.offset).min(TAIL_CHUNK_BYTES)).unwrap_or(0);
        let mut buf = vec![0u8; want];
        let read = match file.read(&mut buf) {
            Ok(n) => n,
            Err(e) => {
                tracing::warn!("[watcher] 读 {} 失败：{e}", self.path.display());
                self.file = None;
                return out;
            }
        };
        self.offset += read as u64;
        buf.truncate(read);
        // 炉石日志是 ASCII/UTF-8；非法字节换成 U+FFFD 而不是整块丢掉
        self.partial.push_str(&String::from_utf8_lossy(&buf));
        out.lines = take_complete_lines(&mut self.partial);
        out
    }

    /// 换会话目录：关句柄、清状态。
    pub fn reset(&mut self) {
        self.file = None;
        self.offset = 0;
        self.partial.clear();
    }
}

/// 把缓冲里完整的行切出来，半行留在缓冲里（CRLF 与 LF 都吃）。
#[must_use]
pub fn take_complete_lines(buf: &mut String) -> Vec<String> {
    let Some(last_nl) = buf.rfind('\n') else {
        return Vec::new();
    };
    let complete: String = buf.drain(..=last_nl).collect();
    complete
        .split('\n')
        .filter(|l| !l.is_empty() || false)
        .map(|l| l.trim_end_matches('\r').to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

/// 四文件的 tail 集合 + 会话目录跟踪（TS `LogWatcher`）。
#[derive(Debug)]
pub struct LogWatcher {
    logs_dir: PathBuf,
    session_dir: Option<PathBuf>,
    tails: BTreeMap<&'static str, TailState>,
}

impl LogWatcher {
    /// 盯住某个 `Logs` 目录。
    #[must_use]
    pub fn new(logs_dir: PathBuf) -> Self {
        LogWatcher {
            logs_dir,
            session_dir: None,
            tails: BTreeMap::new(),
        }
    }

    /// 当前会话目录（状态页的 `hs.logsDir` 来源）。
    #[must_use]
    pub fn session_dir(&self) -> Option<&Path> {
        self.session_dir.as_deref()
    }

    /// 轮询一次：必要时切换会话目录，然后把四个文件的新行读出来。
    ///
    /// 返回值按 [`WATCHED_FILES`] 的名字分组；`truncated` 由调用方用来重置解析器。
    pub fn poll(&mut self) -> BTreeMap<&'static str, TailChunk> {
        let newest = find_newest_session_dir(&self.logs_dir);
        if newest.is_some() && newest != self.session_dir {
            // 换会话：旧句柄全关掉，新目录从**文件末尾**开始跟
            tracing::info!("[watcher] 切换会话目录：{newest:?}");
            self.session_dir.clone_from(&newest);
            self.tails.clear();
            if let Some(dir) = newest.as_ref() {
                for name in WATCHED_FILES {
                    let mut tail = TailState::new(dir.join(name));
                    tail.seek_to_end();
                    self.tails.insert(name, tail);
                }
            }
        }
        let mut out = BTreeMap::new();
        for (name, tail) in &mut self.tails {
            let chunk = tail.read_new();
            if !chunk.lines.is_empty() || chunk.truncated {
                out.insert(*name, chunk);
            }
        }
        out
    }
}

/// 轮询节拍：炉石在跑时 400 ms，否则 1800 ms。
#[must_use]
pub fn poll_interval_ms(hs_running: bool) -> u64 {
    if hs_running {
        POLL_ACTIVE_MS
    } else {
        POLL_IDLE_MS
    }
}

#[cfg(test)]
mod tests {
    use super::{
        find_newest_session_dir, is_truncated, newest_session_dir, poll_interval_ms,
        take_complete_lines, LogWatcher, TailState, WATCHED_FILES,
    };
    use std::io::Write as _;

    #[test]
    fn session_dir_picks_the_latest_timestamp() {
        let dirs = vec![
            "Hearthstone_2026_09_18_10_00_00".to_string(),
            "Hearthstone_2026_09_19_08_30_00".to_string(),
            "Hearthstone_2026_09_19_08_29_59".to_string(),
            "NotASession".to_string(),
        ];
        assert_eq!(
            newest_session_dir(&dirs).as_deref(),
            Some("Hearthstone_2026_09_19_08_30_00")
        );
        assert!(newest_session_dir(&["Other".to_string()]).is_none());
        assert!(newest_session_dir(&[]).is_none());
    }

    #[test]
    fn take_lines_keeps_partial_and_strips_cr() {
        let mut buf = "a\r\nb\nhalf".to_string();
        assert_eq!(take_complete_lines(&mut buf), vec!["a", "b"]);
        assert_eq!(buf, "half", "半行留在缓冲里");
        // 一行都没读全
        let mut none = "nothing yet".to_string();
        assert!(take_complete_lines(&mut none).is_empty());
        assert_eq!(none, "nothing yet");
        // 空行被丢掉（炉石日志里没有语义空行）
        let mut blanks = "a\n\n\nb\n".to_string();
        assert_eq!(take_complete_lines(&mut blanks), vec!["a", "b"]);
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
        assert!(tail.read_new().lines.is_empty(), "从末尾开始跟，不回放历史");

        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .expect("打开");
        writeln!(f, "new one").expect("追加");
        writeln!(f, "new two").expect("追加");
        drop(f);
        let chunk = tail.read_new();
        assert_eq!(chunk.lines, vec!["new one", "new two"]);
        assert!(!chunk.truncated);
        // 没有新内容时是空块
        assert!(tail.read_new().lines.is_empty());
    }

    #[test]
    fn tail_detects_truncation_and_rereads() {
        let dir = tempfile::tempdir().expect("临时目录");
        let path = dir.path().join("Power.log");
        std::fs::write(&path, "one\ntwo\nthree\n").expect("写夹具");
        let mut tail = TailState::new(path.clone());
        let first = tail.read_new();
        assert_eq!(first.lines.len(), 3);
        assert!(!first.truncated);
        // 炉石重开了同名文件（内容变短）
        std::fs::write(&path, "fresh\n").expect("重写");
        let after = tail.read_new();
        assert!(after.truncated, "必须报截断，否则解析器会接着旧状态跑");
        assert_eq!(after.lines, vec!["fresh"]);
    }

    #[test]
    fn missing_file_is_not_an_error() {
        let dir = tempfile::tempdir().expect("临时目录");
        let mut tail = TailState::new(dir.path().join("Arena.log"));
        assert_eq!(tail.read_new().lines.len(), 0);
        assert_eq!(tail.offset(), 0);
    }

    #[test]
    fn watcher_switches_session_and_tails_four_files() {
        let dir = tempfile::tempdir().expect("临时目录");
        let logs = dir.path();
        let s1 = logs.join("Hearthstone_2026_09_19_08_00_00");
        std::fs::create_dir_all(&s1).expect("建会话目录");
        for name in WATCHED_FILES {
            std::fs::write(s1.join(name), "header\n").expect("写夹具");
        }
        let mut w = LogWatcher::new(logs.to_path_buf());
        assert!(w.poll().is_empty(), "首次切目录从末尾开始跟");
        assert_eq!(w.session_dir(), Some(s1.as_path()));

        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(s1.join("Power.log"))
            .expect("打开");
        writeln!(f, "D 1: line").expect("追加");
        drop(f);
        let out = w.poll();
        assert_eq!(out.len(), 1);
        assert_eq!(out["Power.log"].lines, vec!["D 1: line"]);

        // 新会话目录出现：切过去
        let s2 = logs.join("Hearthstone_2026_09_19_09_00_00");
        std::fs::create_dir_all(&s2).expect("建会话目录");
        std::fs::write(s2.join("Power.log"), "").expect("写夹具");
        assert!(w.poll().is_empty());
        assert_eq!(w.session_dir(), Some(s2.as_path()));
    }

    #[test]
    fn missing_logs_dir_yields_no_session() {
        assert!(find_newest_session_dir(std::path::Path::new("/definitely/missing")).is_none());
        let mut w = LogWatcher::new("/definitely/missing".into());
        assert!(w.poll().is_empty());
        assert!(w.session_dir().is_none());
    }

    #[test]
    fn poll_cadence_follows_hs_process() {
        assert_eq!(poll_interval_ms(true), 400);
        assert_eq!(poll_interval_ms(false), 1800);
    }
}

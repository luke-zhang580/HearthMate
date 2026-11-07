//! 每局 Power.log 片段（WP-4E / F1-10）：对局结束时截下本局日志、gzip 压缩存进
//! `<userData>/replays/`，战绩页凭记录的 `sourceKey` 找回，用 `hm_core::replay` 重放出逐回合快照。
//!
//! **全新文件，不碰任何旧格式**（R2）：目录或文件不存在一律当「这局没有片段」，战绩照常。
//!
//! # 截取（[`SnippetCapture`]，纯内存，无 IO）
//!
//! 宿主（hm-app 的 `Engine::feed_power`）把每一行 Power.log 连同**这一行解析出的事件**交进来：
//!
//! 1. 看到 `GameState.DebugPrintPower() - CREATE_GAME` 行开始攒「头部」——解析器要等 GameEntity 的
//!    STEP 标签才能定夺这是新局还是断线重连（B1-03），`GameStart` 事件会晚几十行到；
//! 2. `GameStart`：新局就开一段新片段（上一段没结算的作废），键 =
//!    [`match_source_key_for_session`]（与 Tracker 写进战绩的 `sourceKey` 同口径）；重连就把头部接到
//!    在途片段后面（同一局，战绩也沿用首个 CREATE_GAME 的来源键）；崩溃重连的合成开局不留片段；
//! 3. 之后每一行边读边写进流式 gzip 编码器（内存里只留压缩后的字节）；
//! 4. `GameOver`：收尾成 [`CapturedSnippet`] 放进一个小环（最多 [`COMPLETED_KEEP`] 段），等宿主
//!    落库时按战绩的 `sourceKey` [`SnippetCapture::claim`] 取走。不记战绩的局（观战 / 好友局关闭记录）
//!    没人来取，会被环挤掉。
//!
//! 单段上限：原文 [`SNIPPET_RAW_MAX_BYTES`]、压缩后 [`SNIPPET_GZ_MAX_BYTES`]；超了就停写并标
//! `truncated`（战棋整局实测 12–33 MB 原文，压缩后约 1.3 MB）。压缩上限按编码器已吐出的字节估算，
//! 收尾会略超，读取按 [`SNIPPET_GZ_READ_MAX_BYTES`] 放宽。
//!
//! # 文件格式（`<userData>/replays/<键>.log.gz`）
//!
//! 两个 gzip 成员首尾相接（标准多成员 gzip，`gunzip` 直接得到拼接后的文本）：
//!
//! ```text
//! 成员 1：#HMSNIP1 {"v":1,"sourceKey":"…","gameType":"GT_RANKED","lines":11478,"rawBytes":…,"truncated":false}\n
//! 成员 2：本局 Power.log 原文，逐行 `\n` 结尾（从 CREATE_GAME 行到 STATE=COMPLETE 行）
//! ```
//!
//! `<键>` = 来源键本身（64 位小写十六进制）；其它形态的键（理论上不会出现）取其 SHA-256。
//! 写盘走原子写（临时文件 + rename），读时校验魔数、版本与行数——截断 / 损坏的文件报
//! [`SnippetError::Corrupt`]，不 panic、不返回半局。
//!
//! # 保留上限
//!
//! 每次写入后按修改时间从新到旧保留，超过 [`SNIPPET_KEEP_MAX`] 个或合计超过
//! [`SNIPPET_TOTAL_MAX_BYTES`] 的旧文件删除（[`prune_snippets`]）。冷启动追赶重放的旧局若片段已存在
//! 就不重写（不刷新修改时间，淘汰顺序不被打乱）。

use std::collections::{HashSet, VecDeque};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use flate2::write::GzEncoder;
use flate2::{Compression, GzBuilder};
use hm_core::events::PowerEvent;
use hm_core::tracker::match_::match_source_key_for_session;
use serde::{Deserialize, Serialize};

use crate::fs::{
    cleanup_stale_temp_files, write_file_atomic, AtomicWriteOptions, FsError, StaleTempOptions,
};

/// 片段目录名（`<userData>/replays`）。
pub const SNIPPET_DIR: &str = "replays";
/// 片段文件扩展名。
pub const SNIPPET_EXT: &str = ".log.gz";
/// 头部行的魔数（含版本号），后接一个空格与 JSON。
pub const SNIPPET_MAGIC: &str = "#HMSNIP1 ";
/// 当前头部版本。
pub const SNIPPET_VERSION: u32 = 1;
/// 最多保留的片段数。
pub const SNIPPET_KEEP_MAX: usize = 150;
/// 片段目录合计上限（字节）。
pub const SNIPPET_TOTAL_MAX_BYTES: u64 = 256 * 1024 * 1024;
/// 单段原文上限（字节）。
pub const SNIPPET_RAW_MAX_BYTES: u64 = 96 * 1024 * 1024;
/// 单段压缩后上限（字节，按编码器已吐出的字节估算）。
pub const SNIPPET_GZ_MAX_BYTES: u64 = 24 * 1024 * 1024;
/// 读片段时压缩字节的上限（NET-03）：停写时编码器里还压着未吐出的数据，收尾冲出的缓冲区与头部成员会让
/// 文件略超 [`SNIPPET_GZ_MAX_BYTES`]；多留 1 MiB，自己写出的截断片段不会被判超限。
pub const SNIPPET_GZ_READ_MAX_BYTES: u64 = SNIPPET_GZ_MAX_BYTES + 1024 * 1024;
/// 读片段时解压后的上限（字节）：防解压炸弹，略大于原文上限加头部。
pub const SNIPPET_READ_MAX_BYTES: u64 = SNIPPET_RAW_MAX_BYTES + 1024 * 1024;
/// 已收尾、等待认领的片段最多留几段。
pub const COMPLETED_KEEP: usize = 4;
/// CREATE_GAME 头部最多攒多少行（正常只有 GameEntity 的几十行标签）。
const HEAD_MAX_LINES: usize = 4096;

/* ═════════════════════════ 头部元信息 ═════════════════════════ */

/// 片段头部（文件第一行 `#HMSNIP1 ` 之后的 JSON）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnippetMeta {
    /// 头部版本（[`SNIPPET_VERSION`]）。
    pub v: u32,
    /// 战绩来源键（`MatchRecord.sourceKey`）。
    pub source_key: String,
    /// 对局类型（GameEntity 的 `GameType`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_type: Option<String>,
    /// 正文行数（每行一个 `\n`）。
    pub lines: u64,
    /// 正文原文字节数（含换行）。
    pub raw_bytes: u64,
    /// 超出单段上限、后半局没有写进来。
    #[serde(default)]
    pub truncated: bool,
}

/// 一段已收尾的片段：可直接写盘的完整文件字节。
#[derive(Clone, PartialEq, Eq)]
pub struct CapturedSnippet {
    /// 战绩来源键。
    pub source_key: String,
    /// 文件字节（两个 gzip 成员）。
    pub gz: Vec<u8>,
    /// 头部元信息。
    pub meta: SnippetMeta,
}

impl std::fmt::Debug for CapturedSnippet {
    // 不把几 MB 的压缩字节打进日志
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CapturedSnippet")
            .field("source_key", &self.source_key)
            .field("gz_bytes", &self.gz.len())
            .field("meta", &self.meta)
            .finish()
    }
}

/* ═════════════════════════ 截取 ═════════════════════════ */

/// 一段在途片段：流式 gzip 编码器 + 计数。
#[derive(Debug)]
struct Segment {
    source_key: String,
    enc: GzEncoder<Vec<u8>>,
    game_type: Option<String>,
    lines: u64,
    raw_bytes: u64,
    truncated: bool,
    raw_max: u64,
    gz_max: u64,
}

fn new_encoder() -> GzEncoder<Vec<u8>> {
    // mtime 恒 0：同输入同输出（测试可逐字节比对）；fast 档：追赶期一次压几十 MB 也不拖住锁
    GzBuilder::new()
        .mtime(0)
        .write(Vec::new(), Compression::fast())
}

impl Segment {
    fn new(source_key: String, raw_max: u64, gz_max: u64) -> Self {
        Self {
            source_key,
            enc: new_encoder(),
            game_type: None,
            lines: 0,
            raw_bytes: 0,
            truncated: false,
            raw_max,
            gz_max,
        }
    }

    fn push(&mut self, line: &str) {
        if self.truncated {
            return;
        }
        let add = line.len() as u64 + 1;
        if self.raw_bytes + add > self.raw_max || self.enc.get_ref().len() as u64 > self.gz_max {
            self.truncated = true;
            return;
        }
        let wrote = self
            .enc
            .write_all(line.as_bytes())
            .and_then(|()| self.enc.write_all(b"\n"));
        if wrote.is_err() {
            // 写进内存 Vec 不会失败；真失败了就当截断，别把半行留在正文里还继续计数
            self.truncated = true;
            return;
        }
        self.raw_bytes += add;
        self.lines += 1;
    }

    fn finish(self) -> std::io::Result<CapturedSnippet> {
        let body = self.enc.finish()?;
        let meta = SnippetMeta {
            v: SNIPPET_VERSION,
            source_key: self.source_key.clone(),
            game_type: self.game_type,
            lines: self.lines,
            raw_bytes: self.raw_bytes,
            truncated: self.truncated,
        };
        let mut gz = encode_head(&meta)?;
        gz.extend_from_slice(&body);
        Ok(CapturedSnippet {
            source_key: self.source_key,
            gz,
            meta,
        })
    }
}

/// 头部成员：`#HMSNIP1 <json>\n` 单独压成一个 gzip 成员（正文成员接在它后面）。
fn encode_head(meta: &SnippetMeta) -> std::io::Result<Vec<u8>> {
    let json = serde_json::to_string(meta).map_err(std::io::Error::other)?;
    let mut head = new_encoder();
    head.write_all(SNIPPET_MAGIC.as_bytes())?;
    head.write_all(json.as_bytes())?;
    head.write_all(b"\n")?;
    head.finish()
}

/// 是不是 `GameState.DebugPrintPower() - CREATE_GAME` 行（`PowerTaskList` 那一份不算）。
#[must_use]
pub fn is_create_game_line(line: &str) -> bool {
    // 先做廉价的子串判定：每一行 Power.log 都会经过这里
    if !line.contains("CREATE_GAME") {
        return false;
    }
    let line = line.strip_prefix('\u{feff}').unwrap_or(line);
    let Some((_, rest)) = hm_core::log::time::split_log_line(line) else {
        return false;
    };
    let Some(payload) = rest.strip_prefix("GameState.DebugPrintPower()") else {
        return false;
    };
    payload
        .trim_start()
        .strip_prefix('-')
        .is_some_and(|p| p.trim() == "CREATE_GAME")
}

/// 本局 Power.log 片段的截取器（见模块头）。纯内存，由宿主在解析器锁内逐行喂。
#[derive(Debug)]
pub struct SnippetCapture {
    /// CREATE_GAME 行起、`GameStart` 事件到来之前的原文行。
    head: Option<Vec<String>>,
    /// 在途片段。
    open: Option<Segment>,
    /// 已收尾、等认领的片段（旧的在前）。
    completed: VecDeque<CapturedSnippet>,
    raw_max: u64,
    gz_max: u64,
    /// 冷启动追赶期间盘上已有片段的文件名主干（IR2-H-07）：这些局写盘时本就会被跳过
    /// （[`save_snippet`] 同键不重写），开局时就不开流式压缩。追赶收口时清空。
    existing: HashSet<String>,
    /// 当前这一局因「片段已存在」没开段（同一局的断线重连也跟着跳过）。
    skipping_existing: bool,
}

impl Default for SnippetCapture {
    fn default() -> Self {
        Self::with_limits(SNIPPET_RAW_MAX_BYTES, SNIPPET_GZ_MAX_BYTES)
    }
}

impl SnippetCapture {
    /// 默认上限的截取器。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 自定义单段上限（测试用小上限验证截断）。
    #[must_use]
    pub fn with_limits(raw_max: u64, gz_max: u64) -> Self {
        Self {
            head: None,
            open: None,
            completed: VecDeque::new(),
            raw_max,
            gz_max,
            existing: HashSet::new(),
            skipping_existing: false,
        }
    }

    /// 冷启动追赶开始前交进来：盘上已有片段的文件名主干（[`existing_snippet_stems`]）。追赶期间
    /// 这些局不开流式压缩（IR2-H-07：旧实现每行照样 gzip 进本局片段，收尾后写盘时才发现同键已存在）。
    /// 追赶收口时传空集。
    pub fn set_existing_stems(&mut self, stems: HashSet<String>) {
        self.existing = stems;
        self.skipping_existing = false;
    }

    /// 喂一行原文与**这一行**解析出的事件。`session_key` 是 Tracker 的 `log_session_key`；
    /// 为空时（没有会话目录，战绩也不会有来源键）什么都不做。
    pub fn observe_line(&mut self, line: &str, events: &[PowerEvent], session_key: &str) {
        if session_key.is_empty() {
            return;
        }
        if is_create_game_line(line) {
            // 新的 CREATE_GAME 块；上一块没定夺的头部作废（连着两行 CREATE_GAME 的畸形日志）
            self.head = Some(vec![line.to_string()]);
        } else if let Some(head) = self.head.as_mut() {
            if head.len() >= HEAD_MAX_LINES {
                // 头部迟迟定不下来，不是正常的开局块：放弃这一块
                self.head = None;
            } else {
                head.push(line.to_string());
            }
        } else if let Some(seg) = self.open.as_mut() {
            seg.push(line);
        }
        self.observe_events(events, session_key);
    }

    /// 只有事件、没有对应行（解析器批尾 `end_batch_into` 定夺的开局）。
    pub fn observe_events(&mut self, events: &[PowerEvent], session_key: &str) {
        if session_key.is_empty() {
            return;
        }
        for ev in events {
            match ev {
                PowerEvent::GameStart {
                    synthesized,
                    reconnect,
                    log_time,
                } => self.on_game_start(
                    *synthesized == Some(true),
                    *reconnect == Some(true),
                    log_time.as_deref(),
                    session_key,
                ),
                PowerEvent::GameMeta { game_type, .. } => {
                    if let Some(seg) = self.open.as_mut() {
                        if seg.game_type.is_none() {
                            seg.game_type.clone_from(game_type);
                        }
                    }
                }
                PowerEvent::GameOver { .. } => self.finish_open(),
                _ => {}
            }
        }
    }

    fn on_game_start(
        &mut self,
        synthesized: bool,
        reconnect: bool,
        log_time: Option<&str>,
        session_key: &str,
    ) {
        let head = self.head.take();
        if synthesized {
            // 崩溃重连的合成开局：日志里没有 CREATE_GAME，这局不记战绩，也不留片段
            self.open = None;
            return;
        }
        if reconnect {
            if let Some(seg) = self.open.as_mut() {
                // 同一局的断线重连：全量快照接在后面，片段键不变（战绩也沿用首个 CREATE_GAME 的键）
                for line in head.iter().flatten() {
                    seg.push(line);
                }
                return;
            }
            if self.skipping_existing {
                // 这一局的片段已在盘上（IR2-H-07）：重连那一段同样不压
                return;
            }
        }
        // 新局：上一段没有结算就作废
        self.open = None;
        self.skipping_existing = false;
        let Some(key) = log_time.and_then(|lt| match_source_key_for_session(session_key, lt))
        else {
            return;
        };
        if !self.existing.is_empty() && self.existing.contains(&snippet_stem(&key)) {
            // 追赶重放的旧局、片段已在盘上（写盘时本就不重写）：不开流式压缩（IR2-H-07）
            self.skipping_existing = true;
            return;
        }
        let mut seg = Segment::new(key, self.raw_max, self.gz_max);
        for line in head.iter().flatten() {
            seg.push(line);
        }
        self.open = Some(seg);
    }

    fn finish_open(&mut self) {
        self.skipping_existing = false;
        let Some(seg) = self.open.take() else {
            return;
        };
        match seg.finish() {
            Ok(snippet) => {
                self.completed
                    .retain(|s| s.source_key != snippet.source_key);
                self.completed.push_back(snippet);
                while self.completed.len() > COMPLETED_KEEP {
                    self.completed.pop_front();
                }
            }
            Err(e) => tracing::warn!("[replay] 片段收尾失败，本局不留片段：{e}"),
        }
    }

    /// 作废在途的片段与头部（换会话目录 / Power.log 被截断 / 追赶整段重放之前）。
    /// 已收尾待认领的保留：重放会按同一个键再产出一次，届时覆盖。
    pub fn reset(&mut self) {
        self.head = None;
        self.open = None;
        self.skipping_existing = false;
    }

    /// 按战绩来源键取走已收尾的片段。
    pub fn claim(&mut self, source_key: &str) -> Option<CapturedSnippet> {
        let idx = self
            .completed
            .iter()
            .position(|s| s.source_key == source_key)?;
        self.completed.remove(idx)
    }

    /// 有没有在途片段。
    #[cfg(test)]
    #[must_use]
    pub fn has_open(&self) -> bool {
        self.open.is_some()
    }

    /// 已收尾待认领的片段数。
    #[cfg(test)]
    #[must_use]
    pub fn completed_len(&self) -> usize {
        self.completed.len()
    }
}

/* ═════════════════════════ 存取 ═════════════════════════ */

/// 读片段失败的原因。
#[derive(Debug, thiserror::Error)]
pub enum SnippetError {
    /// 这局没有片段（目录或文件不存在；旧记录 / 保存失败 / 已被淘汰）。
    #[error("没有这局的日志片段")]
    NotFound,
    /// 文件在，但不是完整有效的片段（截断 / 损坏 / 版本不认识）。
    #[error("日志片段已损坏：{0}")]
    Corrupt(String),
    /// 读盘失败（权限 / 占用）。
    #[error("读日志片段失败：{0}")]
    Io(String),
}

/// 读回的片段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnippetText {
    /// 头部元信息。
    pub meta: SnippetMeta,
    /// 正文原文（逐行 `\n` 结尾）。
    pub body: String,
}

impl SnippetText {
    /// 正文逐行（不含换行符）。
    pub fn lines(&self) -> impl Iterator<Item = &str> {
        self.body.split('\n').filter(|l| !l.is_empty())
    }
}

/// [`save_snippet`] 的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnippetSaved {
    /// 写好了；附带本次淘汰掉的旧文件名。
    Written {
        /// 被保留上限淘汰的文件名。
        pruned: Vec<String>,
    },
    /// 同键文件已存在（冷启动追赶重放的旧局），不重写。
    AlreadyExists,
}

/// `<userData>/replays`。
#[must_use]
pub fn snippet_dir(user_data: &Path) -> PathBuf {
    user_data.join(SNIPPET_DIR)
}

fn is_lower_hex64(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// 来源键 → 文件名主干：64 位小写十六进制原样用，其它形态取 SHA-256（不让任意字符进文件名）。
#[must_use]
pub fn snippet_stem(source_key: &str) -> String {
    if is_lower_hex64(source_key) {
        source_key.to_string()
    } else {
        hm_core::util::sha256_hex(source_key.as_bytes())
    }
}

/// 片段目录里现有片段的文件名主干（IR2-H-07：冷启动追赶据此跳过「片段已存在」的旧局的流式压缩）。
/// 目录不存在 / 读不了返回空集（退回照常压缩、写盘时再按存在性跳过）。
#[must_use]
pub fn existing_snippet_stems(dir: &Path) -> HashSet<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return HashSet::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_str()?.to_string();
            let stem = name.strip_suffix(SNIPPET_EXT)?;
            (!stem.is_empty()).then(|| stem.to_string())
        })
        .collect()
}

/// 某个来源键的片段路径。
#[must_use]
pub fn snippet_path(dir: &Path, source_key: &str) -> PathBuf {
    dir.join(format!("{}{SNIPPET_EXT}", snippet_stem(source_key)))
}

/// 写一段片段（原子写），然后按保留上限淘汰旧文件。同键文件已存在就不重写。
///
/// # Errors
/// 建目录 / 原子写失败。淘汰失败不算错（下次再淘汰）。
pub fn save_snippet(dir: &Path, snippet: &CapturedSnippet) -> Result<SnippetSaved, FsError> {
    let path = snippet_path(dir, &snippet.source_key);
    if path.is_file() {
        return Ok(SnippetSaved::AlreadyExists);
    }
    // 片段丢了只是少一局回放，不值三次 fsync；rename 仍是原子的
    write_file_atomic(&path, &snippet.gz, AtomicWriteOptions::fast())?;
    let pruned = prune_snippets(dir, SNIPPET_KEEP_MAX, SNIPPET_TOTAL_MAX_BYTES);
    Ok(SnippetSaved::Written { pruned })
}

/// 按修改时间从新到旧保留至多 `max_files` 个、合计不超过 `max_bytes` 的片段，其余删除；
/// 顺带清理超龄的原子写临时文件。目录不存在时什么也不做。返回删除的文件名。
#[must_use]
pub fn prune_snippets(dir: &Path, max_files: usize, max_bytes: u64) -> Vec<String> {
    let mut removed = cleanup_stale_temp_files(dir, &StaleTempOptions::default());
    let Ok(entries) = std::fs::read_dir(dir) else {
        return removed;
    };
    let mut files: Vec<(String, std::time::SystemTime, u64)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_str()?.to_string();
            if name.starts_with('.') || !name.ends_with(SNIPPET_EXT) {
                return None;
            }
            let meta = entry.metadata().ok().filter(std::fs::Metadata::is_file)?;
            let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
            Some((name, mtime, meta.len()))
        })
        .collect();
    // 新的在前；同一时刻按名字定序，结果与目录遍历顺序无关
    files.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut kept = 0usize;
    let mut bytes = 0u64;
    for (name, _, len) in files {
        if kept < max_files && bytes.saturating_add(len) <= max_bytes {
            kept += 1;
            bytes = bytes.saturating_add(len);
            continue;
        }
        if std::fs::remove_file(dir.join(&name)).is_ok() {
            removed.push(name);
        }
    }
    removed
}

/// 解码片段文件字节（校验魔数、版本、行数）。
///
/// 内存（审阅 A07）：解压结果按块直接宽松解码进**一份** `String`（不留整段原始字节），头部行在原地剪掉、
/// 余下即正文（不再 `body.to_string()` 另拷一份）。全程只有压缩字节 + 一份正文；按值传入压缩字节时
/// （[`read_snippet`]），解压完即放，校验头部 / 数行时不再与正文同在。
///
/// # Errors
/// 不是完整有效的片段时返回 [`SnippetError::Corrupt`]。
pub fn decode_snippet(bytes: impl AsRef<[u8]>) -> Result<SnippetText, SnippetError> {
    if bytes.as_ref().len() as u64 > SNIPPET_GZ_READ_MAX_BYTES {
        return Err(SnippetError::Corrupt("压缩片段超过上限".to_string()));
    }
    let inflated = inflate_snippet(bytes.as_ref());
    drop(bytes);
    parse_snippet_text(inflated?)
}

/// 解压时每次从解码器读出的块大小（[`read_lossy_utf8`]）。
const INFLATE_CHUNK: usize = 64 * 1024;

/// 解压片段（防解压炸弹：解压后超过 [`SNIPPET_READ_MAX_BYTES`] 判损坏），按 UTF-8 宽松解码成一份 `String`。
fn inflate_snippet(bytes: &[u8]) -> Result<String, SnippetError> {
    read_lossy_utf8(
        flate2::read::MultiGzDecoder::new(bytes),
        SNIPPET_READ_MAX_BYTES,
        INFLATE_CHUNK,
    )
}

/// 从 `reader` 读至多 `max` 字节，逐块宽松解码成 UTF-8。
///
/// 结果与「整段读进 `Vec<u8>` 再 `String::from_utf8_lossy`」逐字节相同（Power.log 按 UTF-8 写，个别坏字节
/// 不值得丢掉整局：每段无效序列换一个 U+FFFD；块尾被切开的多字节字符留到下一块拼上再判），但不另留整段
/// 原始字节的副本——合法输入也只有这一份 `String`。读出的原始字节超过 `max` 判损坏。
fn read_lossy_utf8(reader: impl Read, max: u64, chunk: usize) -> Result<String, SnippetError> {
    let mut reader = reader.take(max.saturating_add(1));
    let mut out = String::new();
    // 前 `carry` 个字节是上一块末尾不完整的字符（至多 3 字节）；多留 3 字节，读区恒 ≥ `chunk` ≥ 1，
    // 于是 `read` 回 0 只可能是读完了
    let mut buf = vec![0u8; chunk.max(1) + 3];
    let mut carry = 0usize;
    let mut total = 0u64;
    loop {
        let n = match reader.read(&mut buf[carry..]) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(SnippetError::Corrupt(format!("解压失败：{e}"))),
        };
        total += n as u64;
        if total > max {
            return Err(SnippetError::Corrupt("解压后超过上限".to_string()));
        }
        let filled = carry + n;
        carry = push_lossy(&buf[..filled], &mut out);
        buf.copy_within(filled - carry..filled, 0);
    }
    if carry > 0 {
        // 到结尾仍不完整的字符：与整段宽松解码一样换成一个 U+FFFD
        out.push_str(&String::from_utf8_lossy(&buf[..carry]));
    }
    Ok(out)
}

/// 把 `bytes` 宽松解码后追加进 `out`；返回末尾「可能被切开、要等下一块」的字节数（0..=3，不写进 `out`）。
fn push_lossy(mut bytes: &[u8], out: &mut String) -> usize {
    loop {
        match std::str::from_utf8(bytes) {
            Ok(s) => {
                out.push_str(s);
                return 0;
            }
            Err(e) => {
                let (valid, after) = bytes.split_at(e.valid_up_to());
                // `valid_up_to` 之前一定是合法 UTF-8，这里不会落到空串
                out.push_str(std::str::from_utf8(valid).unwrap_or_default());
                match e.error_len() {
                    Some(bad) => {
                        out.push(char::REPLACEMENT_CHARACTER);
                        bytes = &after[bad..];
                    }
                    None => return after.len(),
                }
            }
        }
    }
}

/// 解压后的整段文本 → 片段：校验头部行，再把头部行原地剪掉（余下字节前移，不另分配）作正文。
fn parse_snippet_text(mut text: String) -> Result<SnippetText, SnippetError> {
    let Some(nl) = text.find('\n') else {
        return Err(SnippetError::Corrupt("缺头部行".to_string()));
    };
    let Some(json) = text[..nl].strip_prefix(SNIPPET_MAGIC) else {
        return Err(SnippetError::Corrupt("魔数不对".to_string()));
    };
    let meta: SnippetMeta = serde_json::from_str(json)
        .map_err(|e| SnippetError::Corrupt(format!("头部解析失败：{e}")))?;
    if meta.v != SNIPPET_VERSION {
        return Err(SnippetError::Corrupt(format!("不认识的版本 {}", meta.v)));
    }
    text.replace_range(..=nl, "");
    let lines = text.bytes().filter(|b| *b == b'\n').count() as u64;
    if lines != meta.lines {
        return Err(SnippetError::Corrupt(format!(
            "正文 {lines} 行，头部记 {} 行（文件被截断？）",
            meta.lines
        )));
    }
    Ok(SnippetText { meta, body: text })
}

/// 读某个来源键的片段。
///
/// # Errors
/// 没有片段 → [`SnippetError::NotFound`]；读盘失败 → [`SnippetError::Io`]；
/// 文件不完整 → [`SnippetError::Corrupt`]。
pub fn read_snippet(dir: &Path, source_key: &str) -> Result<SnippetText, SnippetError> {
    if source_key.is_empty() {
        return Err(SnippetError::NotFound);
    }
    let path = snippet_path(dir, source_key);
    let bytes =
        match crate::fs::atomic::read_bytes_limited_with_retry(&path, SNIPPET_GZ_READ_MAX_BYTES) {
            Ok(b) => b,
            Err(e) if crate::fs::is_not_found_error(&e) => return Err(SnippetError::NotFound),
            Err(e) => return Err(SnippetError::Io(e.to_string())),
        };
    // 压缩字节按值交给解码：解压完即放（审阅 A07），校验头部 / 数行时不再与正文同在
    let text = decode_snippet(bytes)?;
    if text.meta.source_key != source_key {
        return Err(SnippetError::Corrupt(
            "头部的来源键与文件名不符".to_string(),
        ));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::{
        decode_snippet, existing_snippet_stems, is_create_game_line, prune_snippets, read_snippet,
        save_snippet, snippet_dir, snippet_path, snippet_stem, CapturedSnippet, SnippetCapture,
        SnippetError, SnippetSaved, COMPLETED_KEEP, SNIPPET_EXT,
    };
    use hm_core::events::PowerEvent;
    use hm_core::tracker::match_::match_source_key_for_session;

    const SESSION: &str = "Logs/Hearthstone_2026_09_10_21_35_00";

    #[test]
    fn oversized_compressed_snippet_is_rejected_without_deleting_it() {
        let dir = tempfile::tempdir().unwrap();
        let source = "oversized-replay";
        let path = snippet_path(dir.path(), source);
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(super::SNIPPET_GZ_READ_MAX_BYTES + 1).unwrap();
        drop(file);
        assert!(
            matches!(read_snippet(dir.path(), source), Err(SnippetError::Corrupt(detail)) if detail.contains("压缩片段超过上限"))
        );
        assert_eq!(
            std::fs::metadata(path).unwrap().len(),
            super::SNIPPET_GZ_READ_MAX_BYTES + 1
        );
    }

    /// NET-03：比写入上限大、读取上限以内的有效片段能解码、能从盘上读回（以前读写共用一个上限）。
    #[test]
    fn snippet_between_write_and_read_caps_is_readable() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = snippet_dir(tmp.path());
        let mut snip = snippet("10:00:00.0");
        // 空正文的 gzip 成员带近 64 KiB 附加字段：只占字节，不改解压结果
        let pad = flate2::GzBuilder::new()
            .extra(vec![0u8; 65_000])
            .write(Vec::new(), flate2::Compression::fast())
            .finish()
            .unwrap();
        while snip.gz.len() as u64 <= super::SNIPPET_GZ_MAX_BYTES {
            snip.gz.extend_from_slice(&pad);
        }
        assert!(snip.gz.len() as u64 <= super::SNIPPET_GZ_READ_MAX_BYTES);
        assert_eq!(decode_snippet(&snip.gz).expect("可解码").meta, snip.meta);
        save_snippet(&dir, &snip).unwrap();
        assert_eq!(
            read_snippet(&dir, &snip.source_key).expect("可读回").meta,
            snip.meta
        );
    }

    /// NET-03：压缩上限按编码器已吐出的字节截断，收尾后整个文件会超出写入上限，但超出量在读取余量之内。
    #[test]
    fn truncated_snippet_overshoots_the_write_cap_within_the_read_margin() {
        const GZ_MAX: u64 = 64 * 1024;
        let mut cap = SnippetCapture::with_limits(super::SNIPPET_RAW_MAX_BYTES, GZ_MAX);
        let t = "10:00:00.0";
        let mut steps = vec![
            (power(t, "CREATE_GAME"), vec![]),
            (power(t, "    GameEntity EntityID=1"), vec![]),
            (
                power(t, "    Player EntityID=2 PlayerID=1"),
                vec![start(t, false)],
            ),
        ];
        // xorshift 十六进制正文：几乎压不动，很快顶到压缩上限
        let mut x = 0x9E37_79B9_7F4A_7C15_u64;
        for _ in 0..4000 {
            let payload: String = (0..16)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    format!("{x:016x}")
                })
                .collect();
            steps.push((
                power(t, &format!("TAG_CHANGE Entity=2 tag=X value={payload}")),
                vec![],
            ));
        }
        steps.push((
            power(t, "TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE"),
            vec![over()],
        ));
        for (line, events) in &steps {
            cap.observe_line(line, events, SESSION);
        }
        let snip = cap.claim(&key(t)).expect("截断也留片段");
        assert!(snip.meta.truncated);
        let len = snip.gz.len() as u64;
        assert!(len > GZ_MAX, "{len}");
        assert!(
            len - GZ_MAX < super::SNIPPET_GZ_READ_MAX_BYTES - super::SNIPPET_GZ_MAX_BYTES,
            "{len}"
        );
        assert_eq!(decode_snippet(&snip.gz).expect("可解码").meta, snip.meta);
    }

    fn power(t: &str, payload: &str) -> String {
        format!("D {t} GameState.DebugPrintPower() - {payload}")
    }

    fn start(t: &str, reconnect: bool) -> PowerEvent {
        PowerEvent::GameStart {
            synthesized: None,
            reconnect: reconnect.then_some(true),
            log_time: Some(t.to_string()),
        }
    }

    fn over() -> PowerEvent {
        PowerEvent::GameOver {
            result: "WON".to_string(),
            turns: 7,
            my_name: None,
            opp_name: None,
            local_resolved: true,
            log_time: None,
            spectated: None,
        }
    }

    fn key(t: &str) -> String {
        match_source_key_for_session(SESSION, t).expect("来源键")
    }

    /// 一局：CREATE_GAME + 两行头部（第二行定夺开局）+ n 行正文 + STATE=COMPLETE。
    fn feed_game(cap: &mut SnippetCapture, t: &str, body: usize) -> Vec<String> {
        let mut steps: Vec<(String, Vec<PowerEvent>)> = vec![
            (power(t, "CREATE_GAME"), vec![]),
            (power(t, "    GameEntity EntityID=1"), vec![]),
            (
                power(t, "    Player EntityID=2 PlayerID=1"),
                vec![start(t, false)],
            ),
        ];
        for i in 0..body {
            steps.push((
                power(t, &format!("TAG_CHANGE Entity=2 tag=X value={i}")),
                vec![],
            ));
        }
        steps.push((
            power(t, "TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE"),
            vec![over()],
        ));
        for (line, events) in &steps {
            cap.observe_line(line, events, SESSION);
        }
        steps.into_iter().map(|(line, _)| line).collect()
    }

    #[test]
    fn create_game_line_detection() {
        assert!(is_create_game_line(&power(
            "21:37:31.5476207",
            "CREATE_GAME"
        )));
        assert!(is_create_game_line(&format!(
            "\u{feff}{}",
            power("1:02:03.4", "CREATE_GAME")
        )));
        assert!(!is_create_game_line(
            "D 21:37:31.5476207 PowerTaskList.DebugPrintPower() -     CREATE_GAME"
        ));
        assert!(!is_create_game_line(&power(
            "21:37:31.5",
            "TAG_CHANGE CREATE_GAME=1"
        )));
        assert!(!is_create_game_line(
            "GameState.DebugPrintPower() - CREATE_GAME"
        ));
        assert!(!is_create_game_line(&power(
            "21:37:31.5",
            "GameEntity EntityID=1"
        )));
    }

    #[test]
    fn captures_one_game_and_claims_by_source_key() {
        let mut cap = SnippetCapture::new();
        let fed = feed_game(&mut cap, "10:00:00.0000001", 5);
        assert!(!cap.has_open());
        assert_eq!(cap.completed_len(), 1);
        assert!(cap.claim("nope").is_none());
        let snip = cap.claim(&key("10:00:00.0000001")).expect("按来源键认领");
        assert_eq!(cap.completed_len(), 0, "认领即取走");
        assert_eq!(snip.meta.lines, fed.len() as u64);
        assert!(!snip.meta.truncated);
        let text = decode_snippet(&snip.gz).expect("解码");
        assert_eq!(text.meta, snip.meta);
        assert_eq!(
            text.lines().collect::<Vec<_>>(),
            fed,
            "正文逐行等于喂进去的原文"
        );
    }

    #[test]
    fn game_meta_is_recorded_and_lines_outside_games_are_ignored() {
        let mut cap = SnippetCapture::new();
        cap.observe_line(
            &power("09:59:59.0", "TAG_CHANGE Entity=1 tag=Y value=1"),
            &[],
            SESSION,
        );
        let t = "10:00:00.0";
        cap.observe_line(&power(t, "CREATE_GAME"), &[], SESSION);
        cap.observe_line(
            &power(t, "    Player EntityID=2 PlayerID=1"),
            &[start(t, false)],
            SESSION,
        );
        cap.observe_line(
            &power(t, "    tag=GameType value=GT_RANKED"),
            &[PowerEvent::GameMeta {
                build_number: None,
                game_type: Some("GT_RANKED".to_string()),
                format_type: None,
                scenario_id: None,
            }],
            SESSION,
        );
        cap.observe_line(&power(t, "END"), &[over()], SESSION);
        cap.observe_line(
            &power("10:30:00.0", "TAG_CHANGE Entity=1 tag=Y value=2"),
            &[],
            SESSION,
        );
        let snip = cap.claim(&key(t)).expect("认领");
        assert_eq!(snip.meta.game_type.as_deref(), Some("GT_RANKED"));
        assert_eq!(snip.meta.lines, 4, "开局前 / 结算后的行不进片段");
    }

    /// 断线重连（CREATE_GAME + 全量快照，STEP 在局内）：接在同一段后面，键仍是首个 CREATE_GAME 的。
    #[test]
    fn reconnect_appends_to_the_open_segment() {
        let mut cap = SnippetCapture::new();
        let t0 = "10:00:00.0";
        let t1 = "10:05:00.0";
        cap.observe_line(&power(t0, "CREATE_GAME"), &[], SESSION);
        cap.observe_line(
            &power(t0, "    Player EntityID=2"),
            &[start(t0, false)],
            SESSION,
        );
        cap.observe_line(&power(t0, "TAG_CHANGE a"), &[], SESSION);
        cap.observe_line(&power(t1, "CREATE_GAME"), &[], SESSION);
        cap.observe_line(&power(t1, "    GameEntity EntityID=1"), &[], SESSION);
        cap.observe_line(
            &power(t1, "    Player EntityID=2"),
            &[start(t1, true)],
            SESSION,
        );
        cap.observe_line(&power(t1, "TAG_CHANGE b"), &[], SESSION);
        cap.observe_line(&power(t1, "COMPLETE"), &[over()], SESSION);
        assert!(
            cap.claim(&key(t1)).is_none(),
            "重连的 CREATE_GAME 不另起一段"
        );
        let snip = cap.claim(&key(t0)).expect("首个 CREATE_GAME 的键");
        assert_eq!(snip.meta.lines, 8);
    }

    /// IR2-H-07：冷启动追赶期间，盘上已有片段的旧局不开流式压缩（连同它的断线重连那一段）；
    /// 目录列出的主干与写盘用的主干同口径；收口传空集后照常截取。
    #[test]
    fn existing_snippets_are_not_recompressed_during_catchup() {
        let tmp = tempfile::tempdir().expect("临时目录");
        let dir = snippet_dir(tmp.path());
        let t0 = "10:00:00.0000001";
        std::fs::create_dir_all(&dir).expect("建目录");
        std::fs::write(snippet_path(&dir, &key(t0)), b"x").expect("占位片段");
        let stems = existing_snippet_stems(&dir);
        assert!(stems.contains(&snippet_stem(&key(t0))), "{stems:?}");
        let mut cap = SnippetCapture::new();
        cap.set_existing_stems(stems);
        cap.observe_line(&power(t0, "CREATE_GAME"), &[], SESSION);
        cap.observe_line(
            &power(t0, "    Player EntityID=2"),
            &[start(t0, false)],
            SESSION,
        );
        assert!(
            cap.skipping_existing && !cap.has_open(),
            "按「片段已存在」跳过"
        );
        let _ = feed_game(&mut cap, t0, 50);
        assert_eq!(cap.completed_len(), 0, "片段已存在：不压、不产出");
        // 同一局的断线重连也跟着跳过
        let t1 = "10:05:00.0";
        let _ = feed_game(&mut cap, "10:06:00.0", 3);
        assert_eq!(cap.completed_len(), 1, "盘上没有的局照常截取");
        cap.observe_line(&power(t0, "CREATE_GAME"), &[], SESSION);
        cap.observe_line(
            &power(t0, "    Player EntityID=2"),
            &[start(t0, false)],
            SESSION,
        );
        cap.observe_line(&power(t1, "CREATE_GAME"), &[], SESSION);
        cap.observe_line(
            &power(t1, "    Player EntityID=2"),
            &[start(t1, true)],
            SESSION,
        );
        assert!(cap.skipping_existing, "同一局的重连跟着跳过");
        cap.observe_line(&power(t1, "COMPLETE"), &[over()], SESSION);
        assert!(!cap.has_open(), "重连段不另开");
        assert_eq!(cap.completed_len(), 1, "只有前面那一局");
        // 收口：空集之后同一局照常截取（写盘时再按存在性跳过）
        cap.set_existing_stems(std::collections::HashSet::new());
        let _ = feed_game(&mut cap, t0, 2);
        assert_eq!(cap.completed_len(), 2);
    }

    /// 上一局没结算就开了新局：上一段作废；合成开局（崩溃重连）不留片段；无会话键什么都不做。
    #[test]
    fn unfinished_synthesized_and_sessionless_games_leave_nothing() {
        let mut cap = SnippetCapture::new();
        let t0 = "10:00:00.0";
        cap.observe_line(&power(t0, "CREATE_GAME"), &[], SESSION);
        cap.observe_line(
            &power(t0, "    Player EntityID=2"),
            &[start(t0, false)],
            SESSION,
        );
        let t1 = "11:00:00.0";
        feed_game(&mut cap, t1, 2);
        assert!(cap.claim(&key(t0)).is_none(), "没结算的上一段作废");
        assert!(cap.claim(&key(t1)).is_some());

        let mut syn = SnippetCapture::new();
        syn.observe_line(
            &power(t0, "    GameEntity EntityID=1"),
            &[PowerEvent::GameStart {
                synthesized: Some(true),
                reconnect: None,
                log_time: Some(t0.to_string()),
            }],
            SESSION,
        );
        syn.observe_line(&power(t0, "COMPLETE"), &[over()], SESSION);
        assert_eq!(syn.completed_len(), 0);

        let mut none = SnippetCapture::new();
        for (line, events) in [
            (power(t0, "CREATE_GAME"), vec![]),
            (power(t0, "    Player EntityID=2"), vec![start(t0, false)]),
            (power(t0, "COMPLETE"), vec![over()]),
        ] {
            none.observe_line(&line, &events, "");
        }
        assert_eq!(none.completed_len(), 0, "没有会话键就没有来源键");
    }

    #[test]
    fn oversized_game_is_truncated_not_dropped() {
        let mut cap = SnippetCapture::with_limits(200, 1024 * 1024);
        let t = "10:00:00.0";
        feed_game(&mut cap, t, 50);
        let snip = cap.claim(&key(t)).expect("超限也留片段");
        assert!(snip.meta.truncated);
        assert!(snip.meta.raw_bytes <= 200);
        let text = decode_snippet(&snip.gz).expect("截断的片段本身仍是完整文件");
        assert!(text.meta.truncated);
        assert_eq!(text.lines().count() as u64, snip.meta.lines);
    }

    #[test]
    fn completed_ring_is_bounded_and_replaces_same_key() {
        let mut cap = SnippetCapture::new();
        for i in 0..(COMPLETED_KEEP + 2) {
            feed_game(&mut cap, &format!("10:00:0{i}.0"), 1);
        }
        assert_eq!(cap.completed_len(), COMPLETED_KEEP);
        assert!(cap.claim(&key("10:00:00.0")).is_none(), "最旧的被挤掉");
        // 同一局重放两遍（追赶整段重放）：只留一份
        let mut again = SnippetCapture::new();
        feed_game(&mut again, "12:00:00.0", 1);
        again.reset();
        feed_game(&mut again, "12:00:00.0", 3);
        assert_eq!(again.completed_len(), 1);
        assert_eq!(
            again.claim(&key("12:00:00.0")).map(|s| s.meta.lines),
            Some(7),
            "后产出的覆盖先产出的"
        );
    }

    fn snippet(t: &str) -> CapturedSnippet {
        let mut cap = SnippetCapture::new();
        feed_game(&mut cap, t, 20);
        cap.claim(&key(t)).expect("认领")
    }

    #[test]
    fn save_read_roundtrip_and_existing_file_is_not_rewritten() {
        let tmp = tempfile::tempdir().expect("临时目录");
        let dir = snippet_dir(tmp.path());
        let snip = snippet("10:00:00.0");
        assert!(matches!(
            save_snippet(&dir, &snip),
            Ok(SnippetSaved::Written { .. })
        ));
        let path = snippet_path(&dir, &snip.source_key);
        assert!(path.is_file());
        assert!(path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.ends_with(SNIPPET_EXT) && n.starts_with(&snip.source_key)));
        let back = read_snippet(&dir, &snip.source_key).expect("读回");
        assert_eq!(back.meta, snip.meta);
        assert_eq!(back.lines().count() as u64, snip.meta.lines);
        // 同键再存（追赶重放）：不重写
        assert_eq!(
            save_snippet(&dir, &snip).expect("二次保存"),
            SnippetSaved::AlreadyExists
        );
    }

    /// R2：目录 / 文件不存在一律 NotFound，空键同样；不建目录、不报错。
    #[test]
    fn missing_dir_or_file_is_not_found() {
        let tmp = tempfile::tempdir().expect("临时目录");
        let dir = snippet_dir(tmp.path());
        assert!(matches!(
            read_snippet(&dir, &key("10:00:00.0")),
            Err(SnippetError::NotFound)
        ));
        assert!(matches!(
            read_snippet(&dir, ""),
            Err(SnippetError::NotFound)
        ));
        assert!(!dir.exists(), "读不建目录");
        assert!(prune_snippets(&dir, 1, 1).is_empty());
    }

    #[test]
    fn corrupt_and_truncated_files_are_reported_not_panicked() {
        let tmp = tempfile::tempdir().expect("临时目录");
        let dir = snippet_dir(tmp.path());
        std::fs::create_dir_all(&dir).expect("建目录");
        let snip = snippet("10:00:00.0");
        let path = snippet_path(&dir, &snip.source_key);
        let corrupt = |bytes: &[u8]| {
            std::fs::write(&path, bytes).expect("写坏文件");
            match read_snippet(&dir, &snip.source_key) {
                Err(SnippetError::Corrupt(_)) => {}
                other => panic!("应报 Corrupt，实得 {other:?}"),
            }
        };
        // 随机字节 / 空文件
        corrupt(b"definitely not gzip");
        corrupt(b"");
        // 半截文件（写到一半被杀、磁盘损坏）
        corrupt(&snip.gz[..snip.gz.len() / 2]);
        corrupt(&snip.gz[..snip.gz.len() - 3]);
        // 只剩头部成员（恰好截在两个 gzip 成员之间）：正文行数对不上
        let head = super::encode_head(&snip.meta).expect("头部成员");
        assert!(snip.gz.starts_with(&head), "文件以头部成员开头");
        corrupt(&snip.gz[..head.len()]);
        // 魔数不对（手工拼一个合法 gzip，但头部不是片段格式）
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut enc, b"D 10:00:00.0 GameState.DebugPrintPower() - X\n")
            .expect("压缩");
        corrupt(&enc.finish().expect("收尾"));
        // 头部来源键与文件名不符（别的局的片段被改名成这个键）
        let other = snippet("11:00:00.0");
        std::fs::write(&path, &other.gz).expect("写别局片段");
        assert!(matches!(
            read_snippet(&dir, &snip.source_key),
            Err(SnippetError::Corrupt(_))
        ));
    }

    /// 审阅 A07：逐块宽松解码与「整段读完再 `from_utf8_lossy`」逐字节相同——多字节字符被块边界切开、
    /// 无效序列跨块、结尾不完整的字符，各种块大小都一样。
    #[test]
    fn chunked_lossy_decoding_matches_whole_buffer_lossy() {
        let inputs: Vec<Vec<u8>> = vec![
            Vec::new(),
            b"plain ascii\nline two\n".to_vec(),
            "中文行\n表情 😀 与 é\n".as_bytes().to_vec(),
            // 孤立 0xFF / 孤立续字节 / 被 ASCII 打断的三字节前缀 / 代理区编码 / 过长编码
            b"a\xffb\x80c\xe2\x82Ad\xed\xa0\x80e\xc0\xafz\n".to_vec(),
            // 结尾停在不完整的四字节字符上
            b"tail \xf0\x9f\x98".to_vec(),
            // 连续多个坏字节、坏字节紧挨合法多字节字符
            [
                b"\xff\xfe".as_slice(),
                "好".as_bytes(),
                b"\xe5\xa5".as_slice(),
                "x😀".as_bytes(),
            ]
            .concat(),
        ];
        for input in &inputs {
            let want = String::from_utf8_lossy(input).into_owned();
            for chunk in (1..=9).chain([super::INFLATE_CHUNK]) {
                let got = super::read_lossy_utf8(input.as_slice(), input.len() as u64, chunk)
                    .unwrap_or_else(|e| panic!("块 {chunk}：{e}"));
                assert_eq!(got, want, "块 {chunk}，输入 {input:?}");
            }
        }
    }

    /// 读出的原始字节超过上限判损坏；恰好等于上限照常读完。
    #[test]
    fn chunked_lossy_decoding_enforces_the_read_limit() {
        let input = [b'a'; 10];
        for chunk in [1, 3, 64] {
            assert!(matches!(
                super::read_lossy_utf8(input.as_slice(), 9, chunk),
                Err(SnippetError::Corrupt(_))
            ));
            assert_eq!(
                super::read_lossy_utf8(input.as_slice(), 10, chunk).expect("恰好到上限"),
                "a".repeat(10)
            );
        }
    }

    /// 正文里的坏字节换成 U+FFFD、整局照常读出（行数照数；头部行已剪掉）。
    #[test]
    fn decode_snippet_replaces_invalid_utf8_and_strips_the_head_line() {
        let body: &[u8] = b"D 10:00:00.0 ok\nD 10:00:01.0 bad \xff byte\n";
        let meta = super::SnippetMeta {
            v: super::SNIPPET_VERSION,
            source_key: key("10:00:00.0"),
            game_type: None,
            lines: 2,
            raw_bytes: body.len() as u64,
            truncated: false,
        };
        let mut gz = super::encode_head(&meta).expect("头部成员");
        let mut enc = super::new_encoder();
        std::io::Write::write_all(&mut enc, body).expect("压缩");
        gz.extend_from_slice(&enc.finish().expect("收尾"));
        let text = decode_snippet(&gz).expect("解码");
        assert_eq!(text.meta, meta);
        assert_eq!(
            text.body,
            "D 10:00:00.0 ok\nD 10:00:01.0 bad \u{FFFD} byte\n"
        );
        assert_eq!(text.lines().count(), 2);
    }

    #[test]
    fn prune_keeps_newest_by_count_and_by_bytes() {
        let tmp = tempfile::tempdir().expect("临时目录");
        let dir = tmp.path().join("replays");
        std::fs::create_dir_all(&dir).expect("建目录");
        let base = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_789_000_000);
        let mut names = Vec::new();
        for i in 0..5u64 {
            let name = format!("{}{SNIPPET_EXT}", snippet_stem(&format!("k{i}")));
            let path = dir.join(&name);
            std::fs::write(&path, vec![b'x'; 100]).expect("写");
            let f = std::fs::File::options()
                .write(true)
                .open(&path)
                .expect("打开以改 mtime");
            f.set_times(
                std::fs::FileTimes::new().set_modified(base + std::time::Duration::from_secs(i)),
            )
            .expect("改 mtime");
            names.push(name);
        }
        // 不相干的文件不动
        std::fs::write(dir.join("notes.txt"), b"keep").expect("写");
        let mut removed = prune_snippets(&dir, 3, u64::MAX);
        removed.sort();
        let mut want = vec![names[0].clone(), names[1].clone()];
        want.sort();
        assert_eq!(removed, want, "按个数只留最新 3 个");
        let removed = prune_snippets(&dir, 10, 250);
        assert_eq!(removed, vec![names[2].clone()], "按字节只留得下最新 2 个");
        assert!(dir.join("notes.txt").is_file());
        assert!(dir.join(&names[4]).is_file() && dir.join(&names[3]).is_file());
    }

    /// 真实竞技场对局（`fixtures/golden/power/real-arena-underground-2026-09-10`）逐行过生产解析器：
    /// 片段从 CREATE_GAME 行起、到 STATE=COMPLETE 行止，键与 Tracker 的来源键同口径。
    #[test]
    fn real_arena_log_is_captured_from_create_game_to_complete() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let text = std::fs::read_to_string(
            root.join("fixtures/golden/power/real-arena-underground-2026-09-10/input.log"),
        )
        .expect("读真实 Power.log 夹具");
        let lines: Vec<&str> = text
            .split('\n')
            .map(|l| l.strip_suffix('\r').unwrap_or(l))
            .filter(|l| !l.is_empty())
            .collect();
        let mut parser = hm_core::log::power::PowerLogParser::new();
        let mut cap = SnippetCapture::new();
        let mut events = Vec::new();
        for line in &lines {
            let before = events.len();
            parser.handle_line_into(line, &mut events);
            cap.observe_line(line, &events[before..], SESSION);
        }
        let before = events.len();
        parser.end_batch_into(&mut events);
        cap.observe_events(&events[before..], SESSION);
        let snip = cap
            .claim(&key("21:37:31.5476207"))
            .expect("按首个 CREATE_GAME 的时刻认领");
        let decoded = decode_snippet(&snip.gz).expect("解码");
        let body: Vec<&str> = decoded.lines().collect();
        assert_eq!(body.first().copied(), Some(lines[1]), "从 CREATE_GAME 行起");
        assert!(
            body.last()
                .is_some_and(|l| l.contains("GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE")),
            "到 STATE=COMPLETE 行止：{:?}",
            body.last()
        );
        let complete_at = lines
            .iter()
            .position(|l| l.contains("GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STATE value=COMPLETE"))
            .expect("夹具里有结算行");
        assert_eq!(body.len(), complete_at, "正文 = 第 2 行到结算行");
        assert!(!snip.meta.truncated);
        assert!(
            snip.gz.len() * 5 < snip.meta.raw_bytes as usize,
            "压缩比应远好于 5 倍：{} / {}",
            snip.gz.len(),
            snip.meta.raw_bytes
        );
    }
}

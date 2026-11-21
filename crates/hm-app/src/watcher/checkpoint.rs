//! Power.log 的可再生断点。游标证明已处理的字节前缀；未结束的最后一局需回读恢复解析器。
//! 文件身份、头部、已消费尾部和对局锚点都须匹配，失败时由 watcher 回退有界历史追赶。
//!
//! 版本 2 另存两项：未结束对局的身份（重连快照缺少原始开局时交回 Tracker），
//! 以及战绩存储里本会话最近一局的来源键（加载时存储里必须还有它，恢复备份 / 清除
//! 战绩之后断点随之作废）。版本 1 的断点按无效处理。

use std::fs::{File, Metadata};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use hm_core::log::tail;
use hm_core::log::time::split_log_line;
use hm_core::tracker::match_::match_source_key_for_session;
use hm_core::tracker::reconnect::GameIdentity;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

const VERSION: u32 = 2;
const MAX_CHECKPOINT_BYTES: u64 = 16 * 1024;
const FINGERPRINT_BYTES: u64 = 1024;
pub(super) const FILE_NAME: &str = "log-checkpoint.json";
pub(super) const SAVE_INTERVAL_MS: i64 = 10_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Checkpoint {
    version: u32,
    session: PathBuf,
    created_ns: Option<u64>,
    pub(super) consumed: u64,
    pub(super) replay_start: u64,
    head_hash: String,
    tail_hash: String,
    replay_hash: String,
    /// 恢复起点那一局的身份；对局已结束（恢复起点 = 已消费位置）时为空。
    #[serde(default)]
    game: Option<SavedGame>,
    /// 战绩存储里本会话最近一局的来源键；本会话还没有落库的对局时为空。
    #[serde(default)]
    store_key: Option<String>,
}

/// [`GameIdentity`] 的落盘形态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SavedGame {
    match_source_key: Option<String>,
    game_start_log_ts: Option<i64>,
    game_start_wall: i64,
    #[serde(default)]
    meta: hm_core::tracker::session::GameMeta,
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn created_ns(meta: &Metadata) -> Option<u64> {
    meta.created()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| u64::try_from(d.as_nanos()).ok())
}

/// 从 `start` 起最多取 [`FINGERPRINT_BYTES`]（1 KiB，且不超过 `end`）做 SHA-256 指纹，不扫描整段区间。
fn fingerprint_at(reader: &mut (impl Read + Seek), start: u64, end: u64) -> io::Result<String> {
    let len = end.saturating_sub(start).min(FINGERPRINT_BYTES) as usize;
    let mut bytes = vec![0; len];
    reader.seek(SeekFrom::Start(start))?;
    reader.read_exact(&mut bytes)?;
    Ok(hex::encode(Sha256::digest(bytes)))
}

impl Checkpoint {
    /// 限长读取；缺文件与坏断点都不是业务数据损坏，不改写/删除任何游戏日志。
    pub(super) fn load(path: &Path, session: &Path, file: &mut File) -> io::Result<Option<Self>> {
        let bytes =
            match hm_data::fs::atomic::read_bytes_limited_with_retry(path, MAX_CHECKPOINT_BYTES) {
                Ok(bytes) => bytes,
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(e),
            };
        if bytes.len() as u64 > MAX_CHECKPOINT_BYTES {
            return Err(invalid("checkpoint exceeds size limit"));
        }
        let saved: Self =
            serde_json::from_slice(&bytes).map_err(|_| invalid("invalid checkpoint JSON"))?;
        let meta = file.metadata()?;
        saved.validate(session, file, &meta)?;
        Ok(Some(saved))
    }

    fn validate(
        &self,
        session: &Path,
        reader: &mut (impl Read + Seek),
        meta: &Metadata,
    ) -> io::Result<()> {
        if self.version != VERSION || self.session != session {
            return Err(invalid("checkpoint version or session changed"));
        }
        if self.consumed == 0 || self.consumed > meta.len() || self.replay_start > self.consumed {
            return Err(invalid("log truncated or invalid checkpoint offsets"));
        }
        if self.created_ns != created_ns(meta) {
            return Err(invalid("log file identity changed"));
        }
        if self.hashes(reader)?
            != (
                self.head_hash.clone(),
                self.tail_hash.clone(),
                self.replay_hash.clone(),
            )
        {
            return Err(invalid("log prefix changed"));
        }
        self.check_boundary(reader)
    }

    /// `floor` 是本次已成功回放的起点；有旧断点时仅扫描新增前缀里的 CREATE_GAME。
    pub(super) fn capture(
        session: &Path,
        reader: &mut (impl Read + Seek),
        meta: &Metadata,
        consumed: u64,
        floor: u64,
        previous: Option<&Self>,
    ) -> io::Result<Self> {
        if consumed == 0 || consumed > meta.len() || floor > consumed {
            return Err(invalid("invalid consumed boundary"));
        }
        if let Some(previous) = previous {
            previous.validate(session, reader, meta)?;
            if previous.consumed > consumed {
                return Err(invalid("checkpoint cannot move backwards"));
            }
        }
        let scan_from = previous.map_or(floor, |p| p.consumed);
        let fallback = previous.map_or(floor, |p| p.replay_start);
        let mark = tail::scan_last_marker(reader, consumed, tail::CREATE_GAME_MARK, scan_from)
            .map_err(io::Error::other)?;
        let replay_start = match mark {
            Some(pos) => tail::find_line_start(reader, pos, scan_from)
                .map_err(io::Error::other)?
                .ok_or_else(|| invalid("game marker has no line boundary"))?,
            None => fallback,
        };
        let mut saved = Self {
            version: VERSION,
            session: session.to_owned(),
            created_ns: created_ns(meta),
            consumed,
            replay_start,
            head_hash: String::new(),
            tail_hash: String::new(),
            replay_hash: String::new(),
            game: None,
            store_key: None,
        };
        saved.check_boundary(reader)?;
        (saved.head_hash, saved.tail_hash, saved.replay_hash) = saved.hashes(reader)?;
        Ok(saved)
    }

    fn hashes(&self, reader: &mut (impl Read + Seek)) -> io::Result<(String, String, String)> {
        Ok((
            fingerprint_at(reader, 0, self.consumed)?,
            fingerprint_at(
                reader,
                self.consumed.saturating_sub(FINGERPRINT_BYTES),
                self.consumed,
            )?,
            fingerprint_at(reader, self.replay_start, self.consumed)?,
        ))
    }

    fn check_boundary(&self, reader: &mut (impl Read + Seek)) -> io::Result<()> {
        for offset in [self.consumed, self.replay_start] {
            if offset == 0 {
                continue;
            }
            reader.seek(SeekFrom::Start(offset - 1))?;
            let mut last = [0];
            reader.read_exact(&mut last)?;
            if last[0] != b'\n' {
                return Err(invalid("checkpoint does not end on a complete line"));
            }
        }
        Ok(())
    }

    /// 断点可再生（丢了只是多回放一段），不值得每次保存三次 fsync；rename 仍是原子的。
    pub(super) fn save(&self, path: &Path) -> Result<(), hm_data::fs::FsError> {
        hm_data::fs::atomic::write_json_atomic(
            path,
            self,
            None,
            hm_data::fs::atomic::AtomicWriteOptions::fast(),
        )
    }

    /// 对局已结束时不需要恢复解析器上下文，下次直接从已消费位置接着读。
    pub(super) fn without_game_context(mut self) -> Self {
        self.replay_start = self.consumed;
        self.replay_hash = hex::encode(Sha256::digest([]));
        self.game = None;
        self
    }

    /// 记下恢复起点那一局的身份；没有可恢复的对局上下文时不记。
    pub(super) fn with_game(mut self, identity: Option<GameIdentity>) -> Self {
        self.game = identity
            .filter(|_| self.replay_start < self.consumed)
            .map(|g| SavedGame {
                match_source_key: g.match_source_key,
                game_start_log_ts: g.game_start_log_ts,
                game_start_wall: g.game_start_wall,
                meta: g.meta,
            });
        self
    }

    /// 重连会重打 CREATE_GAME，但快照里没有此前的抽牌、出牌和生成历史。
    /// 从来源键验证过的原始开局回放，让解析器先恢复历史，再处理重连快照。
    pub(super) fn align_game_start(
        &mut self,
        reader: &mut (impl Read + Seek),
        previous: Option<&Self>,
    ) -> io::Result<()> {
        let Some(key) = self
            .game
            .as_ref()
            .and_then(|g| g.match_source_key.as_deref())
        else {
            return Ok(());
        };
        if previous.is_some_and(|p| {
            p.replay_start == self.replay_start
                && p.game.as_ref().and_then(|g| g.match_source_key.as_deref()) == Some(key)
        }) {
            return Ok(());
        }
        let session = self.session.to_string_lossy();
        if game_marker_matches(reader, self.replay_start, &session, key)? {
            return Ok(());
        }
        let floor = self.consumed.saturating_sub(tail::MAX_REVERSE_SCAN_BYTES);
        let mut end = self.replay_start;
        for _ in 0..tail::MAX_CATCHUP_CREATE_GAMES {
            let Some(marker) = tail::scan_last_marker(reader, end, tail::CREATE_GAME_MARK, floor)
                .map_err(io::Error::other)?
            else {
                break;
            };
            let Some(start) = tail::find_line_start(reader, marker, floor)
                .map_err(io::Error::other)?
                .filter(|&start| start >= floor)
            else {
                break;
            };
            if game_marker_matches(reader, start, &session, key)? {
                self.replay_hash = fingerprint_at(reader, start, self.consumed)?;
                self.replay_start = start;
                break;
            }
            end = start;
        }
        Ok(())
    }

    /// 回放前要交回 Tracker 的本局身份。
    pub(super) fn game(&self) -> Option<GameIdentity> {
        self.game.as_ref().map(|g| GameIdentity {
            match_source_key: g.match_source_key.clone(),
            game_start_log_ts: g.game_start_log_ts,
            game_start_wall: g.game_start_wall,
            meta: g.meta.clone(),
        })
    }

    pub(super) fn with_store_key(mut self, key: Option<String>) -> Self {
        self.store_key = key;
        self
    }

    /// 战绩存储里本会话最近一局的来源键。
    pub(super) fn store_key(&self) -> Option<&str> {
        self.store_key.as_deref()
    }
}

fn game_marker_matches(
    reader: &mut (impl Read + Seek),
    start: u64,
    session: &str,
    key: &str,
) -> io::Result<bool> {
    // 只需读取 CREATE_GAME 的时间戳和固定正文。
    reader.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::with_capacity(128);
    reader.take(128).read_to_end(&mut bytes)?;
    let line = bytes.split(|&b| b == b'\n').next().unwrap_or_default();
    let Some((time, payload)) = std::str::from_utf8(line)
        .ok()
        .and_then(|line| split_log_line(tail::strip_bom(line).trim_end()))
    else {
        return Ok(false);
    };
    Ok(payload == tail::CREATE_GAME_MARK
        && match_source_key_for_session(session, time).as_deref() == Some(key))
}

#[cfg(test)]
mod tests {
    use super::super::{LogWatcher, TailState, DECKS, POWER, WATCHED_FILES};
    use super::*;
    use crate::context::AppContext;
    use crate::drain::{DrainPersister, PersistEvent};
    use crate::engine::EngineDrain;
    use crate::engine_host::LogInput;
    use std::io::Write as _;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Arc};
    use std::time::Duration;
    use tauri::Manager as _;

    fn game(time: &str) -> String {
        format!("D {time} GameState.DebugPrintPower() - CREATE_GAME\nD {time} GameState.DebugPrintPower() - GameEntity EntityID=1\n")
    }

    fn capture(path: &Path, floor: u64, previous: Option<&Checkpoint>) -> Checkpoint {
        let mut file = File::open(path).unwrap();
        let meta = file.metadata().unwrap();
        Checkpoint::capture(
            path.parent().unwrap(),
            &mut file,
            &meta,
            meta.len(),
            floor,
            previous,
        )
        .unwrap()
    }

    #[test]
    fn checkpoint_restores_last_game_and_retains_every_new_game() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Power.log");
        let cache = dir.path().join(FILE_NAME);
        let first = game("10:00:00.0000000");
        let second = game("11:00:00.0000000");
        std::fs::write(&path, format!("{first}{second}")).unwrap();
        assert!(
            Checkpoint::load(&cache, dir.path(), &mut File::open(&path).unwrap())
                .unwrap()
                .is_none()
        );
        let saved = capture(&path, 0, None);
        assert_eq!(saved.replay_start, first.len() as u64);
        saved.save(&cache).unwrap();
        let extra = format!("{}{}", game("12:00:00.0000000"), game("13:00:00.0000000"));
        std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(extra.as_bytes())
            .unwrap();
        let mut file = File::open(&path).unwrap();
        let restored = Checkpoint::load(&cache, dir.path(), &mut file)
            .unwrap()
            .unwrap();
        file.seek(SeekFrom::Start(restored.replay_start)).unwrap();
        let mut replay = String::new();
        file.read_to_string(&mut replay).unwrap();
        assert_eq!(replay, format!("{second}{extra}"));
        let advanced = capture(&path, restored.replay_start, Some(&restored));
        assert_eq!(
            advanced.consumed,
            (first.len() + second.len() + extra.len()) as u64
        );
        assert_eq!(
            advanced.replay_start,
            advanced.consumed - game("13:00:00.0000000").len() as u64
        );
        let idle = advanced.without_game_context();
        idle.save(&cache).unwrap();
        let idle = Checkpoint::load(&cache, dir.path(), &mut File::open(&path).unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(
            idle.replay_start, idle.consumed,
            "对局结果已确认时无需重读旧局"
        );
    }

    #[test]
    fn checkpoint_rejects_truncation_replacement_bad_json_and_other_sessions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Power.log");
        let cache = dir.path().join(FILE_NAME);
        let original = game("10:00:00.0000000");
        std::fs::write(&path, &original).unwrap();
        let saved = capture(&path, 0, None);
        saved.save(&cache).unwrap();
        assert!(Checkpoint::load(
            &cache,
            &dir.path().join("other"),
            &mut File::open(&path).unwrap()
        )
        .is_err());
        std::fs::write(&path, "short\n").unwrap();
        assert!(Checkpoint::load(&cache, dir.path(), &mut File::open(&path).unwrap()).is_err());
        std::fs::write(&path, original.replace("10:00", "11:00")).unwrap();
        assert!(Checkpoint::load(&cache, dir.path(), &mut File::open(&path).unwrap()).is_err());
        let mut file = File::open(&path).unwrap();
        let meta = file.metadata().unwrap();
        assert!(
            Checkpoint::capture(dir.path(), &mut file, &meta, meta.len(), 0, Some(&saved)).is_err()
        );
        std::fs::write(&path, &original).unwrap();
        for bytes in [b"{".to_vec(), vec![b'x'; MAX_CHECKPOINT_BYTES as usize + 1]] {
            std::fs::write(&cache, bytes).unwrap();
            assert!(Checkpoint::load(&cache, dir.path(), &mut File::open(&path).unwrap()).is_err());
        }
        let mut incompatible = saved.clone();
        incompatible.version += 1;
        incompatible.save(&cache).unwrap();
        assert!(Checkpoint::load(&cache, dir.path(), &mut File::open(&path).unwrap()).is_err());
        // 版本 1 没有本局身份与存储来源键：重连后回放会算出另一个来源键，按无效处理
        let mut v1 = serde_json::to_value(&saved).unwrap();
        v1["version"] = 1.into();
        v1.as_object_mut().unwrap().remove("game");
        v1.as_object_mut().unwrap().remove("storeKey");
        v1.as_object_mut().unwrap().remove("store_key");
        std::fs::write(&cache, serde_json::to_vec(&v1).unwrap()).unwrap();
        assert!(Checkpoint::load(&cache, dir.path(), &mut File::open(&path).unwrap()).is_err());
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            original,
            "验证不修改日志"
        );
    }

    #[test]
    fn checkpoint_keeps_partial_utf8_for_the_next_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Power.log");
        let complete = game("10:00:00.0000000");
        let suffix = "D 10:00:01.0000000 玩家\n".as_bytes();
        let cut = suffix.len() - 2; // 最后一个汉字的 UTF-8 尚未写完整。
        let mut bytes = complete.as_bytes().to_vec();
        bytes.extend_from_slice(&suffix[..cut]);
        std::fs::write(&path, bytes).unwrap();
        let mut tail = super::super::TailState::new(path.clone());
        let lines = tail.read_new();
        assert_eq!(lines.len(), 2);
        assert!(tail.offset() > complete.len() as u64);
        let mut file = File::open(&path).unwrap();
        let meta = file.metadata().unwrap();
        let saved = Checkpoint::capture(
            dir.path(),
            &mut file,
            &meta,
            tail.splitter.line_boundary(),
            0,
            None,
        )
        .unwrap();
        assert_eq!(saved.consumed, complete.len() as u64);
        assert!(Checkpoint::capture(dir.path(), &mut file, &meta, tail.offset(), 0, None).is_err());
        std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(&suffix[cut..])
            .unwrap();
        let mut restarted = super::super::TailState::new(path);
        restarted.seek_to(saved.consumed);
        assert_eq!(restarted.read_new(), ["D 10:00:01.0000000 玩家"]);
    }

    fn append(path: &Path, text: &str) {
        std::fs::OpenOptions::new()
            .append(true)
            .open(path)
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
    }

    /// 只读 `Power.log` 的 watcher：追赶已收口、已从头读过一遍（这些行没有交给引擎）。
    fn power_watcher(session: &Path, log: &Path) -> LogWatcher {
        let mut watcher = LogWatcher::new();
        watcher.session_dir = Some(session.to_owned());
        watcher.replay_floor = Some(0);
        let mut tails = WATCHED_FILES.map(|n| TailState::new(session.join(n)));
        tails[POWER] = TailState::new(log.to_owned());
        watcher.tails = Some(tails);
        watcher.tail(POWER).read_new();
        watcher
    }

    /// 跳过节流与推迟间隔，立刻再试一次保存。
    fn save_now<R: tauri::Runtime>(
        watcher: &mut LogWatcher,
        app: &tauri::AppHandle<R>,
        force: bool,
    ) {
        watcher.checkpoint_attempt_at = 0;
        watcher.checkpoint_retry_at = 0;
        watcher.save_checkpoint(app, force);
    }

    fn blocking_job(persister: &DrainPersister) -> mpsc::Sender<()> {
        let (release, gate) = mpsc::channel::<()>();
        persister
            .run_job(Box::new(move || {
                gate.recv_timeout(Duration::from_secs(10)).unwrap();
                false
            }))
            .unwrap_or_else(|_| panic!("job admission"));
        release
    }

    fn real_arena_lines() -> Vec<String> {
        std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/golden/power/real-arena-underground-2026-09-10/input.log"),
        )
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
    }

    fn joined(lines: &[String]) -> String {
        lines.iter().map(|l| format!("{l}\n")).collect()
    }

    /// 以 `user` 为用户目录、`install` 为炉石安装目录的测试应用（引擎已装配）。同一对目录先后起两次
    /// 就是一次 HearthMate 重启。
    fn app_at(user: &Path, install: &Path) -> tauri::App<tauri::test::MockRuntime> {
        let app = crate::test_support::mock_app(&[]);
        crate::bus::register_serial_frame(crate::app::serial_frame);
        app.manage(crate::context::test_context(user));
        let ctx = app.state::<AppContext>();
        ctx.engine().install(crate::test_support::test_engine());
        ctx.with(|c| c.hs_install_dir = install.to_string_lossy().into_owned());
        app
    }

    /// 从换会话起跑到追赶收口。
    fn catch_up<R: tauri::Runtime>(watcher: &mut LogWatcher, app: &tauri::AppHandle<R>) {
        for _ in 0..6 {
            tauri::async_runtime::block_on(watcher.tick(app));
            if watcher.session_dir.is_some() && !watcher.catchup_pending() {
                return;
            }
        }
        panic!("追赶没有收口");
    }

    fn copy_dir(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_dir(&entry.path(), &target);
            } else {
                std::fs::copy(entry.path(), target).unwrap();
            }
        }
    }

    /// 真实竞技场对局中途插入一次客户端内重连：同一局重打 `CREATE_GAME`，快照头 STEP=MAIN_ACTION，
    /// 随后是实体定义与 DebugPrintGame 玩家名。交回整份日志、重打那一行的偏移，以及重连之后、
    /// 终局之前的一个行边界。
    fn reconnected_game() -> (String, u64, usize) {
        let lines = real_arena_lines();
        let defs_end = lines
            .iter()
            .position(|l| l.contains("GameState.DebugPrintPower() - TAG_CHANGE"))
            .unwrap();
        let at = lines
            .iter()
            .position(|l| {
                l.starts_with("D 21:39:") && l.contains("GameState.DebugPrintPower() - BLOCK_START")
            })
            .unwrap();
        let time = &lines[at][2..18];
        let restamp = |line: &str| format!("D {time}{}", &line[18..]);
        let mut snapshot = Vec::new();
        for line in &lines[1..defs_end] {
            snapshot.push(restamp(line));
            if line.ends_with("GameEntity EntityID=1") {
                snapshot.push(format!(
                    "D {time} GameState.DebugPrintPower() -         tag=STEP value=MAIN_ACTION"
                ));
            }
        }
        snapshot.extend(
            lines
                .iter()
                .filter(|l| l.contains("GameState.DebugPrintGame()"))
                .map(|l| restamp(l)),
        );
        let before = joined(&lines[..at]);
        let snapshot = joined(&snapshot);
        let cut = before.len() + snapshot.len() + joined(&lines[at..at + 200]).len();
        let text = format!("{before}{snapshot}{}", joined(&lines[at..]));
        (text, before.len() as u64, cut)
    }

    /// 屏障、Power.log 降级、暂存行都会拦住断点；小日志降级不拦；旧局已结束时位置不变也要去掉
    /// 旧局的恢复上下文；会话取消不推进。
    #[test]
    fn watcher_checkpoint_waits_for_durable_delivery_and_rejects_degraded_reads() {
        let (app, dir) = crate::test_support::mock_app_with_ctx(&[]);
        let log = dir.path().join("Power.log");
        std::fs::write(&log, game("10:00:00.0000000")).unwrap();
        let mut watcher = power_watcher(dir.path(), &log);
        let cache = app.state::<AppContext>().paths().user_data.join(FILE_NAME);
        let persister = DrainPersister::spawn(|_| false, |_| {}, |_| {}).unwrap();
        let release = blocking_job(&persister);
        app.manage(persister.clone());
        watcher.save_checkpoint(app.handle(), true);
        assert!(!cache.exists(), "队列未排空时不能先写游标");
        assert!(watcher.checkpoint_force, "推迟的强制保存留到下一拍再试");
        release.send(()).unwrap();
        assert!(persister.flush(Duration::from_secs(5)));
        watcher.slots[POWER].degraded = true;
        save_now(&mut watcher, app.handle(), true);
        assert!(!cache.exists(), "降级跳过的 Power.log 不能保存成功断点");
        watcher.slots[POWER].degraded = false;
        watcher.slots[DECKS].degraded = true;
        watcher.held.lines[0].push("held".into());
        save_now(&mut watcher, app.handle(), true);
        assert!(!cache.exists(), "暂存行尚未交给引擎");
        watcher.held.lines[0].clear();
        save_now(&mut watcher, app.handle(), false);
        assert!(
            cache.exists(),
            "清掉暂存行后照常保存，Decks.log 降级不拦 Power 断点"
        );
        assert!(!watcher.checkpoint_force);
        assert_eq!(watcher.checkpoint.as_ref().unwrap().replay_start, 0);
        // 引擎报告旧局已结束（粘性信号）：位置没变也要去掉旧局的恢复上下文
        watcher.game.ended = true;
        save_now(&mut watcher, app.handle(), false);
        let completed = watcher.checkpoint.as_ref().unwrap();
        assert_eq!(completed.replay_start, completed.consumed);
        let original = std::fs::read(&cache).unwrap();
        append(&log, &game("11:00:00.0000000"));
        watcher.tail(POWER).read_new();
        watcher.logs_dir = Some(dir.path().to_owned());
        std::fs::create_dir(dir.path().join("Hearthstone_2026_11_03_23_00_00")).unwrap();
        save_now(&mut watcher, app.handle(), true);
        assert_eq!(
            std::fs::read(&cache).unwrap(),
            original,
            "会话取消不能推进旧日志断点"
        );
    }

    /// 断点推进闸门只拦重放能补回的丢失。
    #[test]
    fn unsaved_match_gate_only_counts_losses_that_a_replay_recovers() {
        use super::super::{unsaved_matches, SavedReceipt};
        use crate::engine_persist::FlushReport;
        use hm_contract::types::PendingMatchWritesVM;
        let saved = SavedReceipt {
            deliver_panics: 1,
            lost_matches: 2,
            snippet_failures: 0,
        };
        let report = |deliver_panics| {
            Some(FlushReport {
                deliver_panics,
                job_panics: 7,
                after_panics: 7,
                after_pending: true,
            })
        };
        assert_eq!(
            unsaved_matches(report(1), saved, 2, None),
            None,
            "after / 杂务 panic"
        );
        assert_eq!(
            unsaved_matches(report(2), saved, 2, None),
            None,
            "只含内存帧的投递 panic"
        );
        assert_eq!(
            unsaved_matches(report(1), saved, 3, None),
            None,
            "判了永久失败的对局重放也写不进去"
        );
        assert!(
            unsaved_matches(report(2), saved, 3, None).is_some(),
            "投递 panic 丢了战绩"
        );
        assert_eq!(
            unsaved_matches(None, saved, 3, None),
            None,
            "没有持久化线程时同步投递，panic 走日志线程重建"
        );
        let pending = |retrying, spill: Option<&str>| PendingMatchWritesVM {
            retrying,
            failed: 1,
            spill_error: spill.map(|detail| hm_contract::types::HostErrorVM {
                detail: detail.to_owned(),
                ..Default::default()
            }),
        };
        assert_eq!(
            unsaved_matches(report(1), saved, 2, Some(&pending(3, None))),
            None,
            "已写进待重投文件，重启会重投"
        );
        assert_eq!(
            unsaved_matches(report(1), saved, 2, Some(&pending(0, Some("corrupt")))),
            None,
            "坏档已备份、没有待重试的对局"
        );
        assert!(
            unsaved_matches(report(1), saved, 2, Some(&pending(1, Some("io")))).is_some(),
            "待重试的对局只在内存里"
        );
    }

    /// after panic 与只含内存帧的投递 panic 之后断点照常推进；投递 panic 丢了战绩（健康回调
    /// 记进丢局数）之后断点停在丢失之前，此后一直不越过。
    #[test]
    fn checkpoint_ignores_after_and_memory_only_panics_but_stops_at_lost_matches() {
        let (app, dir) = crate::test_support::mock_app_with_ctx(&[]);
        let stores = app.state::<AppContext>().stores();
        let log = dir.path().join("Power.log");
        std::fs::write(&log, game("10:00:00.0000000")).unwrap();
        let mut watcher = power_watcher(dir.path(), &log);
        let cache = app.state::<AppContext>().paths().user_data.join(FILE_NAME);
        let after_panics = Arc::new(AtomicBool::new(true));
        let health_stores = Arc::clone(&stores);
        let persister = DrainPersister::spawn(
            |drain| {
                assert!(drain.matches.is_empty(), "带战绩的这一份投递 panic");
                assert!(drain.mem.is_none(), "只含内存帧的这一份投递 panic");
                false
            },
            {
                let once = Arc::clone(&after_panics);
                move |_| assert!(!once.swap(false, Ordering::SeqCst), "第一次 after panic")
            },
            move |event| {
                if let PersistEvent::Panicked { matches, .. } = event {
                    health_stores.note_lost_matches(matches, 1);
                }
            },
        )
        .unwrap();
        app.manage(persister.clone());
        save_now(&mut watcher, app.handle(), true);
        let baseline = std::fs::read(&cache).expect("首次保存");
        assert!(
            !after_panics.load(Ordering::SeqCst),
            "用例前提：after 已 panic"
        );
        persister
            .send(EngineDrain {
                mem: Some(hm_contract::types::MemReaderVM::default()),
                ..EngineDrain::default()
            })
            .unwrap();
        assert!(persister.flush(Duration::from_secs(5)));
        assert!(stores.lost_matches_vm().is_none(), "内存帧里没有战绩");
        append(&log, &game("11:00:00.0000000"));
        watcher.tail(POWER).read_new();
        save_now(&mut watcher, app.handle(), true);
        let advanced = std::fs::read(&cache).unwrap();
        assert_ne!(
            advanced, baseline,
            "after panic 与内存帧投递 panic 不冻结断点"
        );
        let record = hm_contract::types::MatchRecord {
            result: "WON".into(),
            game_type: Some("GT_RANKED".into()),
            source_key: Some("lost".into()),
            ..hm_contract::types::MatchRecord::default()
        };
        persister
            .send(EngineDrain {
                matches: vec![(record, false)],
                ..EngineDrain::default()
            })
            .unwrap();
        assert!(persister.flush(Duration::from_secs(5)));
        assert!(stores.lost_matches_vm().is_some());
        for at in ["12:00:00.0000000", "13:00:00.0000000"] {
            append(&log, &game(at));
            watcher.tail(POWER).read_new();
            save_now(&mut watcher, app.handle(), true);
            assert_eq!(
                std::fs::read(&cache).unwrap(),
                advanced,
                "丢了战绩：断点停在丢失之前，重启后重放补回"
            );
        }
    }

    /// 日志动作没投进引擎（未装配 / 已停止）之后，本会话的断点不再越过已读的行；
    /// 看到退出时引擎还在就最后保存一次，引擎已停则跳过。
    #[test]
    fn undelivered_lines_or_a_stopped_engine_keep_the_checkpoint() {
        let (app, dir) = crate::test_support::mock_app_with_ctx(&[]);
        let ctx = app.state::<AppContext>();
        let log = dir.path().join("Power.log");
        std::fs::write(&log, game("10:00:00.0000000")).unwrap();
        let mut watcher = power_watcher(dir.path(), &log);
        let cache = ctx.paths().user_data.join(FILE_NAME);
        watcher.feed(app.handle(), LogInput::Power(Vec::new()));
        assert!(watcher.undelivered, "引擎未装配：没投进去");
        save_now(&mut watcher, app.handle(), true);
        assert!(!cache.exists(), "没投进引擎的行不能被断点越过");
        ctx.engine().install(crate::test_support::test_engine());
        watcher.feed(app.handle(), LogInput::Power(Vec::new()));
        save_now(&mut watcher, app.handle(), true);
        assert!(!cache.exists(), "本会话丢过行：装配之后也不越过");
        // 换会话 / Power.log 截断时重新记账
        watcher.undelivered = false;
        append(&log, &game("11:00:00.0000000"));
        watcher.tail(POWER).read_new();
        watcher.save_on_exit(app.handle());
        let saved = std::fs::read(&cache).expect("退出时引擎还在：最后保存一次");
        append(&log, &game("12:00:00.0000000"));
        watcher.tail(POWER).read_new();
        assert!(ctx.engine().stop(Duration::from_secs(5)).is_some());
        assert!(ctx.engine().is_stopped());
        watcher.save_on_exit(app.handle());
        save_now(&mut watcher, app.handle(), true);
        assert_eq!(
            std::fs::read(&cache).unwrap(),
            saved,
            "引擎已停：退出流程正在排空，不越过新行"
        );
    }

    /// 退出流程经通道请日志线程最后保存一次并等回执；日志线程不在或已退出时立即返回。
    #[test]
    fn exit_checkpoint_request_waits_only_for_a_live_watcher() {
        let (app, _dir) = crate::test_support::mock_app_with_ctx(&[]);
        let quick = || {
            let started = std::time::Instant::now();
            super::super::checkpoint_before_exit(app.handle(), Duration::from_secs(5));
            started.elapsed() < Duration::from_secs(2)
        };
        assert!(quick(), "没有日志线程");
        let (tx, rx) = mpsc::channel::<mpsc::Sender<()>>();
        app.manage(super::super::WatcherExit(tx));
        let watcher = std::thread::spawn(move || {
            let ack = rx.recv_timeout(Duration::from_secs(5)).unwrap();
            ack.send(()).unwrap();
        });
        assert!(quick(), "日志线程保存完回执");
        watcher.join().unwrap();
        assert!(quick(), "日志线程已退出");
    }

    /// 结果出现时立即强制保存，屏障没到就推迟到下一拍；结算清场清掉结果后，强制与非强制
    /// 保存都按粘性的「已结束」跳过旧局（恢复起点 = 已消费位置）。
    #[test]
    fn finished_game_is_skipped_after_cleanup_and_a_deferred_forced_save() {
        let (app, dir) = crate::test_support::mock_app_with_ctx(&[]);
        let ctx = app.state::<AppContext>();
        ctx.engine().install(crate::test_support::test_engine());
        let session = dir.path().join("Hearthstone_2026_09_10_21_30_00");
        std::fs::create_dir(&session).unwrap();
        let log = session.join("Power.log");
        std::fs::write(&log, joined(&real_arena_lines())).unwrap();
        let mut watcher = LogWatcher::new();
        watcher.session_dir = Some(session.clone());
        watcher.replay_floor = Some(0);
        watcher.tails = Some(WATCHED_FILES.map(|n| TailState::new(session.join(n))));
        let cache = ctx.paths().user_data.join(FILE_NAME);
        let persister = DrainPersister::spawn(|_| false, |_| {}, |_| {}).unwrap();
        let release = blocking_job(&persister);
        app.manage(persister.clone());
        watcher.incremental(app.handle());
        assert!(watcher.game.ended, "整局实时读完：引擎报告已结束");
        assert!(!cache.exists(), "屏障没到：强制保存推迟");
        assert!(watcher.checkpoint_force);
        release.send(()).unwrap();
        assert!(persister.flush(Duration::from_secs(5)));
        assert!(ctx.engine().tick(hm_data::clock::system_now_ms() + 60_000));
        assert!(
            !ctx.engine()
                .read(crate::engine::Engine::game_has_result)
                .unwrap(),
            "结算清场清掉了结果"
        );
        watcher.checkpoint_retry_at = 0;
        watcher.incremental(app.handle());
        let saved = watcher
            .checkpoint
            .clone()
            .expect("推迟的强制保存下一拍完成");
        assert_eq!(
            saved.replay_start, saved.consumed,
            "旧局已结束：重启不再重放"
        );
        append(
            &log,
            "D 21:42:00.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_READY\n",
        );
        // 读到新行那一拍刚把产出交给持久化队列，屏障没过时保存会推迟：排空后再来一拍，最多等 5 秒
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let later = loop {
            let _ = persister.flush(Duration::from_secs(1));
            watcher.checkpoint_retry_at = 0;
            watcher.checkpoint_attempt_at = 0;
            watcher.incremental(app.handle());
            let later = watcher.checkpoint.clone().unwrap();
            if later.consumed > saved.consumed || std::time::Instant::now() >= deadline {
                break later;
            }
        };
        assert!(later.consumed > saved.consumed);
        assert_eq!(
            later.replay_start, later.consumed,
            "清场之后的非强制保存仍跳过旧局"
        );
    }

    /// 断点之后积了超过局数上限的日志时不整段重放，回退有界历史追赶（起点是最近 200 局
    /// 里最早那一局）；没超出时照常用断点。
    #[test]
    fn oversized_replay_after_a_checkpoint_falls_back_to_the_bounded_scan() {
        let (app, dir) = crate::test_support::mock_app_with_ctx(&[]);
        let log = dir.path().join("Power.log");
        let first = game("09:00:00.0000000");
        std::fs::write(&log, &first).unwrap();
        let mut watcher = power_watcher(dir.path(), &log);
        save_now(&mut watcher, app.handle(), true);
        assert_eq!(watcher.checkpoint.as_ref().unwrap().replay_start, 0);
        let usable = |extra: usize| {
            let at = |i: usize| game(&format!("10:{:02}:{:02}.0000000", i / 60, i % 60));
            std::fs::write(
                &log,
                format!("{first}{}", (0..extra).map(at).collect::<String>()),
            )
            .unwrap();
            let size = std::fs::metadata(&log).unwrap().len();
            let mut file = File::open(&log).unwrap();
            let mut cancellation =
                super::super::SessionCancellation::new(None, Some(dir.path().to_owned()));
            let mut fresh = LogWatcher::new();
            fresh.session_dir = Some(dir.path().to_owned());
            let (saved, skipped) = fresh
                .usable_checkpoint(app.handle(), &mut file, size, &mut cancellation)
                .unwrap();
            let bounded = hm_core::log::tail::locate_power_catchup_start_with(
                &mut file,
                size,
                0,
                &mut |_| {},
            )
            .unwrap()
            .unwrap();
            (saved.is_some(), skipped, bounded, at(0).len() as u64)
        };
        let (kept, skipped, _, _) = usable(3);
        assert!(kept && skipped.is_none(), "断点之后 4 局：照常补读");
        let (kept, skipped, bounded, per_game) = usable(205);
        assert!(!kept, "断点之后 206 局：不整段重放");
        assert_eq!(skipped, Some(0), "交回被跳过那一段的起点");
        assert_eq!(
            bounded.create_games,
            hm_core::log::tail::MAX_CATCHUP_CREATE_GAMES
        );
        assert_eq!(
            bounded.line_start,
            first.len() as u64 + 5 * per_game,
            "有界追赶从最近 200 局里最早那一局起"
        );
    }

    /// 写断点失败时保留旧断点、告警按原因节流，下一次照常再试。
    #[test]
    fn checkpoint_write_failure_keeps_the_previous_checkpoint() {
        let (app, dir) = crate::test_support::mock_app_with_ctx(&[]);
        let log = dir.path().join("Power.log");
        std::fs::write(&log, game("10:00:00.0000000")).unwrap();
        let mut watcher = power_watcher(dir.path(), &log);
        let cache = app.state::<AppContext>().paths().user_data.join(FILE_NAME);
        std::fs::create_dir(&cache).unwrap();
        save_now(&mut watcher, app.handle(), true);
        save_now(&mut watcher, app.handle(), true);
        assert!(watcher.checkpoint.is_none(), "写失败不算已保存");
        assert_eq!(watcher.save_log.count, 2, "同一原因只记首条，之后计数");
        std::fs::remove_dir(&cache).unwrap();
        save_now(&mut watcher, app.handle(), true);
        assert!(cache.is_file());
        assert!(watcher.checkpoint.is_some());
        assert!(watcher.save_log.reason.is_none(), "恢复推进");
    }

    /// 断点与重连的集成链路：开局 → 客户端内重连（同一局重打
    /// CREATE_GAME，STEP=MAIN_ACTION）→ 终局。断点在重连与终局之间保存，终局之后那次保存没来得及写，
    /// 新断点从原始开局回放。旧断点可用保存的本局身份找回原始开局，战绩合并为 1 条。
    /// 对照：旧断点缺本局身份时仍只能从重连快照恢复。
    #[test]
    fn replay_from_a_reconnect_checkpoint_keeps_the_original_source_key() {
        let root = tempfile::tempdir().unwrap();
        let install = root.path().join("hs");
        let session = install.join("Logs").join("Hearthstone_2026_09_10_21_30_00");
        std::fs::create_dir_all(&session).unwrap();
        let user = root.path().join("user");
        std::fs::create_dir_all(&user).unwrap();
        let log = session.join("Power.log");
        let (text, reconnect_at, cut) = reconnected_game();
        let game_start = text
            .find("D 21:37:31.5476207 GameState.DebugPrintPower() - CREATE_GAME")
            .unwrap() as u64;
        std::fs::write(&log, &text[..cut]).unwrap();
        let key = hm_core::tracker::match_::match_source_key_for_session(
            &session.to_string_lossy(),
            "21:37:31.5476207",
        )
        .unwrap();
        let cache = user.join(FILE_NAME);
        let stored = |app: &tauri::App<tauri::test::MockRuntime>| {
            let stores = app.state::<AppContext>().stores();
            let found = stores
                .matches()
                .find_record(&format!("source:{key}"))
                .is_some();
            (stores.match_snapshot().matches.len(), found)
        };

        let app = app_at(&user, &install);
        let mut watcher = LogWatcher::new();
        catch_up(&mut watcher, app.handle());
        let mid_game = std::fs::read(&cache).expect("追赶收口保存断点");
        let saved = watcher.checkpoint.clone().unwrap();
        assert_eq!(
            saved.replay_start, game_start,
            "恢复起点保留重连前的原始 CREATE_GAME"
        );
        assert_eq!(
            saved.game().and_then(|g| g.match_source_key),
            Some(key.clone()),
            "断点带着原局来源键"
        );
        let persisted: Checkpoint = serde_json::from_slice(&mid_game).unwrap();
        let legacy_snapshot = capture(&log, 0, None).with_game(persisted.game());
        assert_eq!(legacy_snapshot.replay_start, reconnect_at);
        let meta = persisted.game().unwrap().meta;
        assert_eq!(meta.build_number, Some(250339));
        assert_eq!(meta.game_type.as_deref(), Some("GT_UNDERGROUND_ARENA"));
        assert_eq!(meta.format_type.as_deref(), Some("FT_WILD"));
        let mut legacy: serde_json::Value = serde_json::from_slice(&mid_game).unwrap();
        legacy["game"].as_object_mut().unwrap().remove("meta");
        let legacy: Checkpoint = serde_json::from_value(legacy).unwrap();
        assert_eq!(legacy.game().unwrap().meta, Default::default());
        append(&log, &text[cut..]);
        tauri::async_runtime::block_on(watcher.tick(app.handle()));
        assert_eq!(stored(&app), (1, true), "终局在实时路径上记 1 条");
        drop(watcher);
        drop(app);

        let control = root.path().join("user-control");
        copy_dir(&user, &control);
        legacy_snapshot.save(&cache).unwrap();
        let app = app_at(&user, &install);
        let mut watcher = LogWatcher::new();
        catch_up(&mut watcher, app.handle());
        assert_eq!(
            watcher.replay_floor,
            Some(game_start),
            "旧断点恢复到原始开局"
        );
        assert_eq!(stored(&app), (1, true), "同一局只记一条");
        drop(watcher);
        drop(app);

        let mut stripped = serde_json::to_value(&legacy_snapshot).unwrap();
        stripped["game"] = serde_json::Value::Null;
        std::fs::write(
            control.join(FILE_NAME),
            serde_json::to_vec(&stripped).unwrap(),
        )
        .unwrap();
        let app = app_at(&control, &install);
        let mut watcher = LogWatcher::new();
        catch_up(&mut watcher, app.handle());
        assert_eq!(
            stored(&app),
            (2, true),
            "对照：没有本局身份时重打行算出新键，同一局记成两条"
        );
    }

    /// 断点记下战绩存储里本会话最近一局的来源键。恢复了打这局之前的备份（存储里没有它）后
    /// 断点作废，重启走有界历史追赶把这局补回；清除战绩同样作废断点，被清除的对局不会回来。
    #[test]
    fn restored_or_cleared_matches_invalidate_the_checkpoint() {
        let root = tempfile::tempdir().unwrap();
        let install = root.path().join("hs");
        let session = install.join("Logs").join("Hearthstone_2026_09_10_21_30_00");
        std::fs::create_dir_all(&session).unwrap();
        let user = root.path().join("user");
        std::fs::create_dir_all(&user).unwrap();
        let lines = real_arena_lines();
        std::fs::write(session.join("Power.log"), joined(&lines)).unwrap();
        let game_start = lines[0].len() as u64 + 1;
        let key = hm_core::tracker::match_::match_source_key_for_session(
            &session.to_string_lossy(),
            "21:37:31.5476207",
        )
        .unwrap();
        let restart = || {
            let app = app_at(&user, &install);
            let mut watcher = LogWatcher::new();
            catch_up(&mut watcher, app.handle());
            let count = app
                .state::<AppContext>()
                .stores()
                .match_snapshot()
                .matches
                .len();
            (app, watcher, count)
        };

        let (app, watcher, count) = restart();
        assert_eq!(count, 1, "追赶补记 1 局");
        assert_eq!(watcher.replay_floor, Some(game_start));
        let saved = watcher.checkpoint.clone().unwrap();
        assert_eq!(saved.replay_start, saved.consumed);
        assert_eq!(
            saved.store_key(),
            Some(key.as_str()),
            "断点记下这局的来源键"
        );
        drop(watcher);
        drop(app);

        let (app, watcher, count) = restart();
        assert_eq!(
            watcher.replay_floor,
            Some(saved.consumed),
            "存储没变：命中断点，不重放"
        );
        assert_eq!(count, 1);
        drop(watcher);
        drop(app);

        for name in ["matches.json", "matches.json.wal"] {
            let _ = std::fs::remove_file(user.join(name));
        }
        let (app, watcher, count) = restart();
        assert_eq!(
            watcher.replay_floor,
            Some(game_start),
            "存储里没有这局了：断点作废"
        );
        assert_eq!(count, 1, "备份点之后的对局补回");
        assert!(app.state::<AppContext>().stores().clear_matches().ok);
        drop(watcher);
        drop(app);

        let (_app, watcher, count) = restart();
        assert_eq!(watcher.replay_floor, Some(game_start), "清除战绩后断点作废");
        assert_eq!(count, 0, "被清除的对局不会回来");
    }

    /// 断点推进的丢失水位：投递 panic 丢局的累计是全进程的。日志线程 panic 重建（全新 watcher、同一进程）
    /// 后回放从头重投：回放期间又丢局照样拦住断点；回放干净就推进，不被重建前的旧累计永远卡住。
    #[test]
    fn a_rebuilt_watcher_is_not_stuck_on_old_losses_but_still_stops_at_new_ones() {
        let root = tempfile::tempdir().unwrap();
        let install = root.path().join("hs");
        let session = install.join("Logs").join("Hearthstone_2026_09_10_21_30_00");
        std::fs::create_dir_all(&session).unwrap();
        let user = root.path().join("user");
        std::fs::create_dir_all(&user).unwrap();
        std::fs::write(session.join("Power.log"), joined(&real_arena_lines())).unwrap();
        let cache = user.join(FILE_NAME);
        let app = app_at(&user, &install);
        let stores = app.state::<AppContext>().stores();
        let poison = Arc::new(AtomicBool::new(true));
        let persister = {
            let (deliver_stores, health_stores) = (Arc::clone(&stores), Arc::clone(&stores));
            let poison = Arc::clone(&poison);
            DrainPersister::spawn(
                move |drain| {
                    assert!(
                        drain.matches.is_empty() || !poison.load(Ordering::SeqCst),
                        "注入：带战绩的投递 panic"
                    );
                    crate::drain::deliver_drain(&deliver_stores, drain)
                },
                |_| {},
                move |event| {
                    if let PersistEvent::Panicked { matches, .. } = event {
                        health_stores.note_lost_matches(matches, 1);
                    }
                },
            )
            .unwrap()
        };
        app.manage(persister.clone());
        // 每一轮都是一只全新的 watcher（基线归零），引擎与持久化线程沿用。
        // 投递在持久化线程上异步执行：先等它投完，否则闸门只会因队列未空而推迟
        let rebuilt_run = || {
            let mut watcher = LogWatcher::new();
            catch_up(&mut watcher, app.handle());
            assert!(persister.flush(Duration::from_secs(5)), "排空");
            save_now(&mut watcher, app.handle(), true);
            (
                cache.exists(),
                stores.match_snapshot().matches.len(),
                stores.lost_matches_vm().map_or(0, |l| l.count),
            )
        };

        assert_eq!(rebuilt_run(), (false, 0, 1), "丢局：断点不推进");
        assert_eq!(rebuilt_run(), (false, 0, 2), "回放期间的新丢局照样拦住");
        poison.store(false, Ordering::SeqCst);
        assert_eq!(
            rebuilt_run(),
            (true, 1, 2),
            "重放补回后断点推进，不被旧累计卡住"
        );
    }

    /// 对局片段写盘边界：片段写盘失败时战绩照常落库，但断点不越过这一局；修好目录后重启，
    /// 重放把缺的片段补写上，断点随之推进。
    #[test]
    fn snippet_write_failure_holds_the_checkpoint_until_a_replay_rewrites_it() {
        use hm_data::matches::snippet::{existing_snippet_stems, snippet_dir};
        let root = tempfile::tempdir().unwrap();
        let install = root.path().join("hs");
        let session = install.join("Logs").join("Hearthstone_2026_09_10_21_30_00");
        std::fs::create_dir_all(&session).unwrap();
        let user = root.path().join("user");
        std::fs::create_dir_all(&user).unwrap();
        std::fs::write(session.join("Power.log"), joined(&real_arena_lines())).unwrap();
        let replays = snippet_dir(&user);
        std::fs::write(&replays, b"not a directory").unwrap();
        let cache = user.join(FILE_NAME);

        let app = app_at(&user, &install);
        let mut watcher = LogWatcher::new();
        catch_up(&mut watcher, app.handle());
        let stores = app.state::<AppContext>().stores();
        assert_eq!(stores.match_snapshot().matches.len(), 1, "战绩照常落库");
        assert!(
            crate::drain::snippet_write_failures(&user) > 0,
            "片段写失败计数"
        );
        save_now(&mut watcher, app.handle(), true);
        assert!(!cache.exists(), "片段没写上：断点不越过这一局");
        drop(stores);
        drop(watcher);
        drop(app);

        std::fs::remove_file(&replays).unwrap();
        let app = app_at(&user, &install);
        let mut watcher = LogWatcher::new();
        catch_up(&mut watcher, app.handle());
        assert_eq!(existing_snippet_stems(&replays).len(), 1, "重放补写片段");
        assert_eq!(
            app.state::<AppContext>()
                .stores()
                .match_snapshot()
                .matches
                .len(),
            1,
            "战绩不重复"
        );
        save_now(&mut watcher, app.handle(), true);
        let saved = watcher.checkpoint.as_ref().expect("断点推进");
        assert_eq!(saved.replay_start, saved.consumed);
        assert!(cache.exists());
    }

    /// 片段写盘失败的会话：同会话断点照拦，交回应用、用户目录、监视器与会话目录。
    fn session_with_a_snippet_failure() -> (
        tempfile::TempDir,
        tauri::App<tauri::test::MockRuntime>,
        LogWatcher,
        std::path::PathBuf,
    ) {
        let root = tempfile::tempdir().unwrap();
        let install = root.path().join("hs");
        let session = install.join("Logs").join("Hearthstone_2026_09_10_21_30_00");
        std::fs::create_dir_all(&session).unwrap();
        let user = root.path().join("user");
        std::fs::create_dir_all(&user).unwrap();
        std::fs::write(session.join("Power.log"), joined(&real_arena_lines())).unwrap();
        std::fs::write(
            hm_data::matches::snippet::snippet_dir(&user),
            b"not a directory",
        )
        .unwrap();
        let app = app_at(&user, &install);
        let mut watcher = LogWatcher::new();
        catch_up(&mut watcher, app.handle());
        assert!(crate::drain::snippet_write_failures(&user) > 0);
        save_now(&mut watcher, app.handle(), true);
        assert!(
            !user.join(FILE_NAME).exists(),
            "同会话：片段没写上，断点不越过这一局"
        );
        (root, app, watcher, session)
    }

    /// 断点只认当前会话：炉石重启进了新会话（Power.log 里还没有对局，追赶直接跳到文件尾、不回放），
    /// 旧会话的片段写盘失败不能让新会话一个断点都写不出。
    #[test]
    fn snippet_failure_in_one_session_does_not_block_the_next_session() {
        let (root, app, mut watcher, old) = session_with_a_snippet_failure();
        let next = old.with_file_name("Hearthstone_2026_09_10_22_00_00");
        std::fs::create_dir_all(&next).unwrap();
        let log = next.join("Power.log");
        std::fs::write(
            &log,
            "D 22:00:01.0000000 GameState.DebugPrintOptions() - id=1\n",
        )
        .unwrap();
        catch_up(&mut watcher, app.handle());
        assert_eq!(watcher.session_dir.as_deref(), Some(next.as_path()));
        append(
            &log,
            "D 22:00:02.0000000 GameState.DebugPrintOptions() - id=2\n",
        );
        tauri::async_runtime::block_on(watcher.tick(app.handle()));
        save_now(&mut watcher, app.handle(), true);
        assert!(watcher.checkpoint.is_some(), "新会话照常写断点");
        assert!(root.path().join("user").join(FILE_NAME).exists());
    }

    fn truncated_mid_game(watcher: &LogWatcher) -> Vec<hm_contract::types::IngestIssue> {
        watcher
            .ingest_issues()
            .into_iter()
            .filter(|i| i.kind == hm_contract::types::IngestIssueKind::TruncatedMidGame)
            .collect()
    }

    /// Power.log 在对局进行中被截断，新文件里是同一局的后半段、没有开局，这一局记不下来：
    /// 告警带本会话的局数；对局之间的截断不加；下一局开局撤下告警（局数不清），换会话清零。
    #[test]
    fn truncation_mid_game_is_reported_until_the_next_game() {
        let lines = real_arena_lines();
        let mid = lines
            .iter()
            .position(|l| {
                l.starts_with("D 21:39:") && l.contains("GameState.DebugPrintPower() - BLOCK_START")
            })
            .unwrap();
        let root = tempfile::tempdir().unwrap();
        let install = root.path().join("hs");
        let session = install.join("Logs").join("Hearthstone_2026_09_10_21_30_00");
        std::fs::create_dir_all(&session).unwrap();
        let user = root.path().join("user");
        std::fs::create_dir_all(&user).unwrap();
        let log = session.join("Power.log");
        let before = joined(&lines[..mid]);
        std::fs::write(&log, &before).unwrap();
        let app = app_at(&user, &install);
        let in_game = || app.state::<AppContext>().engine().facts().in_game;
        let mut watcher = LogWatcher::new();
        catch_up(&mut watcher, app.handle());
        let tick = |w: &mut LogWatcher| tauri::async_runtime::block_on(w.tick(app.handle()));
        assert!(in_game(), "夹具：对局进行中");
        assert!(truncated_mid_game(&watcher).is_empty());

        let rest = joined(&lines[mid..mid + 200]);
        assert!(rest.len() < before.len(), "夹具：新文件更短，按截断处理");
        std::fs::write(&log, &rest).unwrap();
        tick(&mut watcher);
        let issues = truncated_mid_game(&watcher);
        assert_eq!(issues.len(), 1, "对局中截断要报");
        assert_eq!(issues[0].n, 1);
        assert_eq!(issues[0].file, "Power.log");
        assert!(watcher
            .ingest_error()
            .is_some_and(|e| e.contains("truncated mid-game")));
        assert!(!in_game(), "重置后这一局接不上");
        tick(&mut watcher);
        assert_eq!(truncated_mid_game(&watcher).len(), 1, "没有新局时一直挂着");

        // 对局之间再截断一次：不丢局，不加次数
        std::fs::write(
            &log,
            "D 21:45:00.0000000 GameState.DebugPrintOptions() - id=1\n",
        )
        .unwrap();
        tick(&mut watcher);
        assert_eq!(truncated_mid_game(&watcher)[0].n, 1, "对局之间的截断不算");

        // 下一局开局：下一拍撤下，局数保留
        append(&log, &joined(&lines[..400]));
        tick(&mut watcher);
        assert!(in_game(), "夹具：新局已开");
        tick(&mut watcher);
        assert!(truncated_mid_game(&watcher).is_empty(), "下一局开局撤下");
        assert!(watcher.ingest_error().is_none());

        // 这一局里又被截断：局数累计
        std::fs::write(
            &log,
            "D 21:51:00.0000000 GameState.DebugPrintOptions() - id=2\n",
        )
        .unwrap();
        tick(&mut watcher);
        assert_eq!(truncated_mid_game(&watcher)[0].n, 2, "本会话第二局");

        // 换会话：清零
        let next = session.with_file_name("Hearthstone_2026_09_10_22_00_00");
        std::fs::create_dir_all(&next).unwrap();
        std::fs::write(
            next.join("Power.log"),
            "D 22:00:01.0000000 GameState.DebugPrintOptions() - id=1\n",
        )
        .unwrap();
        catch_up(&mut watcher, app.handle());
        assert!(truncated_mid_game(&watcher).is_empty(), "换会话撤下");
        assert_eq!(watcher.truncated_games, 0);
    }

    /// 上一局已经打完，截断时没有进行中的对局，不丢局，不报。
    #[test]
    fn truncation_between_games_is_not_reported() {
        let root = tempfile::tempdir().unwrap();
        let install = root.path().join("hs");
        let session = install.join("Logs").join("Hearthstone_2026_09_10_21_30_00");
        std::fs::create_dir_all(&session).unwrap();
        let user = root.path().join("user");
        std::fs::create_dir_all(&user).unwrap();
        let log = session.join("Power.log");
        std::fs::write(&log, joined(&real_arena_lines())).unwrap();
        let app = app_at(&user, &install);
        let mut watcher = LogWatcher::new();
        catch_up(&mut watcher, app.handle());
        let facts = app.state::<AppContext>().engine().facts();
        assert!(
            !facts.in_game || facts.game_has_result,
            "夹具：上一局已结束"
        );
        std::fs::write(
            &log,
            "D 22:00:00.0000000 GameState.DebugPrintOptions() - id=1\n",
        )
        .unwrap();
        tauri::async_runtime::block_on(watcher.tick(app.handle()));
        assert!(
            watcher.power_tail().is_some_and(|t| t.truncated),
            "夹具：已按截断从头读"
        );
        assert!(truncated_mid_game(&watcher).is_empty());
        assert!(watcher.ingest_error().is_none());
    }

    /// Power.log 被截断（炉石重开同名文件）：旧内容的片段写盘失败同样补不回，不能拦住新内容的断点。
    #[test]
    fn snippet_failure_before_a_power_truncation_does_not_block_the_new_content() {
        let (root, app, mut watcher, session) = session_with_a_snippet_failure();
        std::fs::write(
            session.join("Power.log"),
            "D 22:00:01.0000000 GameState.DebugPrintOptions() - id=1\n",
        )
        .unwrap();
        tauri::async_runtime::block_on(watcher.tick(app.handle()));
        assert_eq!(watcher.session_dir.as_deref(), Some(session.as_path()));
        save_now(&mut watcher, app.handle(), true);
        assert!(watcher.checkpoint.is_some(), "截断后的新内容照常写断点");
        assert!(root.path().join("user").join(FILE_NAME).exists());
    }
}

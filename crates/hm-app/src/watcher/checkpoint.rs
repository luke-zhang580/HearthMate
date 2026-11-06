//! Power.log 的可再生断点。游标证明已处理的字节前缀；未结束的最后一局需回读恢复解析器。
//! 文件身份、头部、已消费尾部和对局锚点都须匹配，失败时由 watcher 回退有界历史追赶。

use std::fs::{File, Metadata};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use hm_core::log::tail;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

const VERSION: u32 = 1;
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

fn hash_range(reader: &mut (impl Read + Seek), start: u64, end: u64) -> io::Result<String> {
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
        };
        saved.check_boundary(reader)?;
        (saved.head_hash, saved.tail_hash, saved.replay_hash) = saved.hashes(reader)?;
        Ok(saved)
    }

    fn hashes(&self, reader: &mut (impl Read + Seek)) -> io::Result<(String, String, String)> {
        Ok((
            hash_range(reader, 0, self.consumed)?,
            hash_range(
                reader,
                self.consumed.saturating_sub(FINGERPRINT_BYTES),
                self.consumed,
            )?,
            hash_range(reader, self.replay_start, self.consumed)?,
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

    pub(super) fn save(&self, path: &Path) -> Result<(), hm_data::fs::FsError> {
        hm_data::fs::atomic::write_json_atomic(path, self, None, Default::default())
    }

    /// 对局已结束时不需要恢复解析器上下文，下次直接从已消费位置接着读。
    pub(super) fn without_game_context(mut self) -> Self {
        self.replay_start = self.consumed;
        self.replay_hash = hex::encode(Sha256::digest([]));
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;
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
        let mut incompatible = saved;
        incompatible.version += 1;
        incompatible.save(&cache).unwrap();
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

    #[test]
    fn watcher_checkpoint_waits_for_durable_delivery_and_rejects_degraded_reads() {
        use super::super::{LogWatcher, TailState};
        use crate::context::AppContext;
        use crate::drain::DrainPersister;
        use std::sync::mpsc;
        use std::time::Duration;

        let (app, dir) = crate::test_support::mock_app_with_ctx(&[]);
        let log = dir.path().join("Power.log");
        std::fs::write(&log, game("10:00:00.0000000")).unwrap();
        let mut watcher = LogWatcher::new();
        watcher.session_dir = Some(dir.path().to_owned());
        watcher.replay_floor = Some(0);
        watcher.tails = vec![TailState::new(log.clone())];
        watcher.tails[0].read_new();
        let cache = app.state::<AppContext>().paths().user_data.join(FILE_NAME);
        let (release, gate) = mpsc::channel();
        let persister = DrainPersister::spawn(|_| false, |_| {}, |_| {}).unwrap();
        persister
            .run_job(Box::new(move || {
                gate.recv_timeout(Duration::from_secs(10)).unwrap();
                false
            }))
            .unwrap_or_else(|_| panic!("job admission"));
        app.manage(persister);
        watcher.save_checkpoint(app.handle(), true, false);
        assert!(!cache.exists(), "队列未排空时不能先写游标");
        release.send(()).unwrap();
        watcher.slots[0].degraded = true;
        watcher.save_checkpoint(app.handle(), true, false);
        assert!(!cache.exists(), "降级跳过的日志不能保存成功断点");
        watcher.slots[0].degraded = false;
        watcher.held.lines[0].push("held".into());
        watcher.save_checkpoint(app.handle(), true, false);
        assert!(!cache.exists(), "暂存行尚未交给引擎");
        watcher.held.lines[0].clear();
        watcher.save_checkpoint(app.handle(), true, false);
        // 收口清理前捕获到结束结果，即使偏移没有增长也要去掉旧局的恢复上下文。
        let ctx = app.state::<AppContext>();
        ctx.engine().install(crate::test_support::test_engine());
        ctx.engine().with(|engine| {
            engine.set_catchup(Some(hm_core::types::CatchupVM {
                phase: hm_core::types::CatchupPhase::Replay,
                bytes_done: 1,
                bytes_total: 1,
            }));
            engine.tracker_mut().cs.game.result = Some("WON".into());
        });
        assert!(
            !ctx.engine().facts().game_has_result,
            "历史结果不发布给实时读者"
        );
        let completed_game = ctx.engine().game_has_result_for_checkpoint();
        assert!(completed_game, "断点读取 actor 中的真实结果");
        ctx.engine().with(|engine| engine.finish_power_catchup());
        assert!(
            !ctx.engine().game_has_result_for_checkpoint(),
            "收口已清理结果"
        );
        watcher.save_checkpoint(app.handle(), true, completed_game);
        let completed = watcher.checkpoint.as_ref().unwrap();
        assert_eq!(completed.replay_start, completed.consumed);
        let original = std::fs::read(&cache).unwrap();
        std::fs::OpenOptions::new()
            .append(true)
            .open(&log)
            .unwrap()
            .write_all(game("11:00:00.0000000").as_bytes())
            .unwrap();
        watcher.tails[0].read_new();
        watcher.logs_dir = Some(dir.path().to_owned());
        std::fs::create_dir(dir.path().join("Hearthstone_2026_11_03_23_00_00")).unwrap();
        watcher.save_checkpoint(app.handle(), true, false);
        assert_eq!(
            std::fs::read(&cache).unwrap(),
            original,
            "会话取消不能推进旧日志断点"
        );
        watcher.logs_dir = None;
        app.state::<AppContext>().stores().note_lost_matches(1, 1);
        watcher.save_checkpoint(app.handle(), true, false);
        assert_eq!(
            std::fs::read(&cache).unwrap(),
            original,
            "未保存战绩不能被新游标越过"
        );
    }
}

use super::{
    error_label, find_newest_session_dir, is_truncated, LogWatcher, TailState, TAIL_WITNESS_BYTES,
    WATCHED_FILES,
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

/// 只收完整时间戳；残留的 `Hearthstone_backup` 不得按字典序恒胜。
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

/// 秋季回拨后 01:10 重开的新会话名字比 01:45 那个小，按创建时间取最新。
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

/// 增量 tail 的超长行按 UTF-8 字节判，`MAX_TAIL_LINE_BYTES` = 1 MiB；
/// 40 万个汉字虽不到 1 MiB 个 UTF-16 码元，UTF-8 字节数已超限，必须丢弃该行。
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

#[test]
fn tail_rewinds_in_place_rewrites_that_reach_the_previous_offset() {
    for replacement in ["new one\nnew two\n", "new one\nnew two\nextra\n"] {
        let dir = tempfile::tempdir().expect("临时目录");
        let path = dir.path().join("Power.log");
        std::fs::write(&path, "old one\nold two\n").expect("旧日志");
        let mut tail = TailState::new(path.clone());
        tail.seek_to_end();
        std::fs::write(&path, replacement).expect("原地截断后重写");
        assert_eq!(tail.read_new(), replacement.lines().collect::<Vec<_>>());
        assert!(tail.truncated);
    }
}

#[test]
fn tail_defers_a_rewrite_between_the_old_sample_and_the_data_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Power.log");
    let line = |ch: &str| format!("{}\n", ch.repeat(TAIL_WITNESS_BYTES as usize - 1));
    let head = line("H");
    let old = format!("{head}{}{}", line("A"), line("T"));
    let new = format!("{head}{}{}{}{}", line("B"), line("X"), line("Y"), line("Z"));
    std::fs::write(&path, &old).unwrap();
    let mut tail = TailState::new(path.clone());
    assert_eq!(tail.read_new(), old.lines().collect::<Vec<_>>());
    std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(format!("{}{}", line("U"), line("V")).as_bytes())
        .unwrap();

    let lines = tail.read_new_with(|| std::fs::write(&path, &new).unwrap());
    assert!(lines.is_empty(), "changed data was published during a read");
    assert!(tail.read_failed());
    assert_eq!(tail.offset(), old.len() as u64);
    assert_eq!(tail.read_new(), new.lines().collect::<Vec<_>>());
    assert!(tail.truncated);
}

#[test]
fn tail_recognizes_replaced_file_even_with_an_identical_prefix() {
    let dir = tempfile::tempdir().expect("临时目录");
    let path = dir.path().join("Power.log");
    std::fs::write(&path, "same\n").expect("旧日志");
    let mut tail = TailState::new(path.clone());
    assert_eq!(tail.read_new(), ["same"]);
    std::fs::rename(&path, path.with_extension("old")).expect("轮转");
    assert!(tail.read_new().is_empty());
    assert!(!tail.read_failed());
    std::fs::write(&path, "same\nnew\n").expect("替换");
    assert_eq!(tail.read_new(), ["same", "new"]);
    assert!(tail.truncated);
}

/// 截断后**同一次**读就读到了新内容（offset 已前进），也必须报告截断，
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
    // 同一组问题的结构化形态（渲染层按 i18n 拼句，读失败原因只进悬停）
    use hm_contract::types::IngestIssueKind;
    let issues = w.ingest_issues();
    assert_eq!(issues.len(), 2);
    assert_eq!(issues[0].kind, IngestIssueKind::CatchupSkipped);
    assert_eq!(issues[0].n, 5);
    assert_eq!(issues[0].file, "Power.log");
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

/// Power 追赶中途读失败时，已取走的 Decks 行必须整份放回（重试从头回放），
/// 否则已发出的那部分永久丢失、重试时前面的对局绑不上卡组。
///
/// 只有「分块读两遍」的路径（区间大于 [`super::CATCHUP_SINGLE_READ_MAX`]）会在回放中途读盘：
/// 这里把上限压到 0 强制走那条路（小区间整段只读一遍，读失败只会发生在取走 Decks 之前）。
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

/// 数一共读了多少字节的读者。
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
        super::SINGLE_READ_MAX_OVERRIDE.with(|limit| limit.set(Some(if cache { size } else { 0 })));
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

/// 回放区间只读一遍——跨日回退预扫与回放共用同一份字节（旧实现先预扫读一遍、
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

/// 没有 Decks 也要预扫回放区间，把文件尾锚定的首行日期**最先**交给 Tracker。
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

/// 观战追赶回归的驱动（`marker` = 反扫重放的观战标记，没有即 `Head::Clear`）。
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
    // `replay_spectate_marker`：重放标记行 / 挂守卫，交回场景交错的时间边界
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

/// 若观战兜底只在实时路径执行，冷启动追赶时 LoadingScreen 先于 Power 整段回放、不与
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

/// 观战那一局整段早于回放起点（它的 CREATE_GAME 不在 64 MiB 窗口里，窗口内最早的一局
/// 就是自己排队的这一局）时，反扫只重放 `Begin Spectating`，其后「回主界面 → 竞技场 → 自己排队」的
/// 场景切换也全都早于回放起点。若以「回放区间第一批 Power 行」为界，这些切换只推进场景状态、
/// 不喂兜底，窗口内第一局仍按观战拦下。这里验证按日志时间、以重放的观战标记为界：晚于标记的切换照常喂兜底。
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

/// 回放起点之前 64 MiB 内找不到任何观战标记（窗口又没到文件头）时挂追赶守卫，整次追赶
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

/// 场景切换按日志时间插进 Power 回放（批次标 Loading）：回放起点之前的排在最前、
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

/// 时间边界把场景切换分成两段——排在边界之前的先发（Loading），随后一个空 Power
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

/// 挂守卫时的时间边界取反扫窗口下界之后第一整行带时间的行——下界落在行中时那半行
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
    let straddle =
        "D 20:59:59.0000000 ================== Begin Spectating 1st player ==================\n\
                        D 21:00:00.0000000 GameState.DebugPrintPower() - floor\n";
    let mut cur = std::io::Cursor::new(straddle.as_bytes().to_vec());
    assert_eq!(
        super::first_timed_line_after(&mut cur, 5, straddle.len() as u64).expect("读"),
        None
    );
}

/// mtime 是 epoch、行内时刻是本地墙钟。UTC+8 下 mtime = 本地 22:31，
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

/// 追赶时区换算：`replay_power_stream` 收 epoch 锚点、按注入的时区换帧。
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

/// 短读不是 EOF。旧实现一次 `read` 读不满就 `break`：回放提前收口，剩余字节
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

/// 截断标志按文件映射到各自的重置动作（下标同 `WATCHED_FILES`）。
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

/// 有文件读失败时其余两路先暂存，补读成功后一起归并；超时放行；截断丢旧行。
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

/// `read_failed` 只记本次读（ENOENT 不算），下一次读开头清零。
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

/// 跳到文件尾时读不到长度（不是文件不存在）：保持原偏移、记一次读失败，下一次读先重试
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

/// 回放时检测到会话取消（新会话目录建好又被删掉），Decks 行整份放回、引擎的追赶状态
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

/// `CatchupError` 的 `Display` 保持诊断文本契约，供 `logIngestError` 上屏。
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

//! 用实际 WAL 故障、重投和重开验证补录，不直接填充运行期队列。
use super::*;
use serde_json::json;

pub(super) fn open(dir: &Path) -> MatchService {
    MatchService::open(
        &dir.join("matches.json"),
        &dir.join(PENDING_MATCHES_FILE),
        MatchStoreOptions {
            pending_file: Some(dir.join(PENDING_MATCHES_FILE)),
            ..MatchStoreOptions::default()
        },
    )
}

fn record(key: &str, game_type: &str, format: Option<&str>, ts: i64) -> Value {
    json!({
        "ts": ts, "result": "WON", "sourceKey": key,
        "gameType": game_type, "formatType": format,
        "note": "故障前备注", "futureField": {"keep": [1, 2]}
    })
}

pub(super) fn with_blocked_wal(dir: &Path, action: impl FnOnce()) {
    let wal = dir.join("matches.json.wal");
    let saved = dir.join("wal-test-saved");
    let existed = wal.exists();
    if existed {
        std::fs::rename(&wal, &saved).expect("保存原 WAL");
    }
    std::fs::create_dir(&wal).expect("占位导致 WAL 追加失败");
    action();
    std::fs::remove_dir(&wal).expect("解除占位");
    if existed {
        std::fs::rename(&saved, &wal).expect("还原原 WAL");
    }
}

fn ranks() -> hm_core::types::RankDetail {
    serde_json::from_value(json!({
        "standard": {"league": 2, "stars": 41, "starScale": 50},
        "wild": {"league": 2, "stars": 50, "legend": 123, "starScale": 50}
    }))
    .expect("两种不同的天梯徽章")
}

fn recover_and_enrich(restart: bool) {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut service = open(dir.path());
    let now = Clock::System.now_ms();
    let rows = [
        record("solo", "GT_BATTLEGROUNDS", None, now - 1_000),
        record("duo", "GT_BATTLEGROUNDS_DUO", None, now - 1_000),
        record("standard", "GT_RANKED", Some("FT_STANDARD"), now - 1_000),
        record("wild", "GT_RANKED", Some("FT_WILD"), now - 1_000),
    ];
    with_blocked_wal(dir.path(), || {
        for row in &rows {
            assert!(service.on_match(row, false).queued);
        }
    });
    assert!(service.snapshot().matches.is_empty());
    let delivered = if restart {
        drop(service);
        service = open(dir.path());
        service.replay_pending_matches()
    } else {
        service.retry_pending_matches()
    };
    assert_eq!(delivered.appended, 4);
    assert!(service.pending_match_writes_vm().is_none());
    for key in ["solo", "duo", "standard", "wild"] {
        assert!(service
            .set_note(&format!("source:{key}"), "重投后的新备注")
            .expect("更新备注"));
    }
    let rank = ranks();
    // 分数到达时再次写盘失败，下一帧仍应能补录；新备注不能被旧 pending 正文覆盖。
    with_blocked_wal(dir.path(), || {
        assert!(!service.apply_pending_sidecar_enrichment(
            Some(6_500),
            Some(7_800),
            Some(&rank),
            None,
            Clock::System.now_ms()
        ));
    });
    assert!(
        service.apply_pending_sidecar_enrichment(
            Some(6_500),
            Some(7_800),
            Some(&rank),
            None,
            Clock::System.now_ms()
        ),
        "成功重投的近期战绩也必须接收迟到分数（restart={restart}）"
    );
    assert!(!service.apply_pending_sidecar_enrichment(
        Some(9_999),
        Some(9_998),
        None,
        None,
        Clock::System.now_ms()
    ));
    service.flush().expect("检查点");
    drop(service);
    let reopened = open(dir.path());
    assert_eq!(reopened.replay_pending_matches().appended, 0);
    assert_eq!(reopened.snapshot().matches.len(), 4);
    for key in ["solo", "duo", "standard", "wild"] {
        let saved = reopened
            .find_record(&format!("source:{key}"))
            .expect("记录");
        assert_eq!(saved.note.as_deref(), Some("重投后的新备注"));
        assert_eq!(
            saved.extra.get("futureField"),
            Some(&json!({"keep": [1, 2]}))
        );
        match key {
            "solo" => assert_eq!(saved.bg_rating, Some(6_500)),
            "duo" => assert_eq!(saved.bg_rating, Some(7_800)),
            "standard" => assert_eq!(saved.rank, rank.standard),
            "wild" => assert_eq!(saved.rank, rank.wild),
            _ => unreachable!(),
        }
    }
}

#[test]
fn retried_matches_accept_late_sidecar_after_wal_recovers() {
    recover_and_enrich(false);
}

#[test]
fn startup_replayed_matches_accept_late_sidecar_after_wal_recovers() {
    recover_and_enrich(true);
}

#[test]
fn retry_does_not_enrich_expired_future_unsupported_or_already_scored_matches() {
    let dir = tempfile::tempdir().expect("临时目录");
    let service = open(dir.path());
    let now = Clock::System.now_ms();
    let mut rows = vec![
        record(
            "old",
            "GT_BATTLEGROUNDS",
            None,
            now - SIDECAR_ENRICH_MAX_AGE_MS - 1_000,
        ),
        record("future", "GT_BATTLEGROUNDS", None, now + 3_600_000),
        record("arena", "GT_ARENA", Some("FT_WILD"), now - 1_000),
        record("twist", "GT_RANKED", Some("FT_TWIST"), now - 1_000),
        record("scored", "GT_BATTLEGROUNDS", None, now - 1_000),
        record("ranked", "GT_RANKED", Some("FT_STANDARD"), now - 1_000),
    ];
    rows[4]["bgRating"] = json!(6_100);
    rows[5]["rank"] = json!({"league": 2, "stars": 30, "starScale": 50});
    with_blocked_wal(dir.path(), || {
        for row in &rows {
            assert!(service.on_match(row, true).queued);
        }
    });
    assert_eq!(service.retry_pending_matches().appended, rows.len());
    assert!(!service.apply_pending_sidecar_enrichment(
        Some(9_999),
        Some(9_998),
        Some(&ranks()),
        None,
        Clock::System.now_ms()
    ));
    drop(service);
    let reopened = open(dir.path());
    assert_eq!(reopened.replay_pending_matches().appended, 0);
    assert_eq!(reopened.snapshot().matches.len(), rows.len());
    for row in rows {
        let key = row["sourceKey"].as_str().expect("键");
        let saved = reopened
            .find_record(&format!("source:{key}"))
            .expect("记录");
        assert_eq!(saved.bg_rating, row["bgRating"].as_i64(), "{key}");
        assert_eq!(
            saved
                .rank
                .as_ref()
                .map(|r| serde_json::to_value(r).expect("徽章")),
            row.get("rank").cloned(),
            "{key}"
        );
    }
}

#[test]
fn clearing_retried_match_discards_late_sidecar_and_pending_on_reopen() {
    let dir = tempfile::tempdir().expect("临时目录");
    let service = open(dir.path());
    let row = record(
        "old",
        "GT_BATTLEGROUNDS",
        None,
        Clock::System.now_ms() - 1_000,
    );
    with_blocked_wal(dir.path(), || assert!(service.on_match(&row, false).queued));
    assert_eq!(service.retry_pending_matches().appended, 1);
    assert!(service
        .set_note("source:old", "清除前新备注")
        .expect("备注"));
    let cleared = service.clear(1_700_000_000_000, "2023-11-14T22:13:20.000Z", "test");
    assert!(cleared.ok, "{cleared:?}");
    assert!(!service.apply_pending_sidecar_enrichment(
        Some(8_000),
        None,
        None,
        None,
        Clock::System.now_ms()
    ));
    service.flush().expect("检查点");
    drop(service);
    let reopened = open(dir.path());
    assert_eq!(reopened.replay_pending_matches().appended, 0);
    assert!(reopened.snapshot().matches.is_empty());
    assert!(reopened.find_record("source:old").is_none());
    let undo = open(&cleared.undo_backup.expect("撤销包"));
    assert_eq!(undo.replay_pending_matches().appended, 0);
    assert_eq!(undo.snapshot().matches.len(), 1);
    let saved = undo.find_record("source:old").expect("撤销包保留原记录");
    assert_eq!(saved.note.as_deref(), Some("清除前新备注"));
    assert_eq!(saved.bg_rating, None, "清除后到达的分数不回写撤销包");
}

#[cfg(windows)]
#[test]
fn sharing_locked_wal_retries_then_accepts_late_sidecar_after_restart() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().expect("临时目录");
    let service = open(dir.path());
    assert!(
        service
            .on_match(&record("seed", "GT_ARENA", None, 1), false)
            .appended
    );
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1) // FILE_SHARE_READ：可读旧 WAL，但拒绝追加或替换。
        .open(dir.path().join("matches.json.wal"))
        .expect("真实 Windows 文件共享锁");
    let row = record(
        "locked",
        "GT_BATTLEGROUNDS_DUO",
        None,
        Clock::System.now_ms() - 1_000,
    );
    assert!(service.on_match(&row, false).queued);
    service.flush().expect("pending 文件仍可写");
    drop(service);
    drop(held);
    let reopened = open(dir.path());
    assert_eq!(reopened.replay_pending_matches().appended, 1);
    assert!(reopened.apply_pending_sidecar_enrichment(
        Some(6_500),
        Some(7_800),
        None,
        None,
        Clock::System.now_ms()
    ));
    drop(reopened);
    let again = open(dir.path());
    assert_eq!(again.replay_pending_matches().appended, 0);
    assert_eq!(again.snapshot().matches.len(), 2);
    assert_eq!(
        again
            .find_record("source:locked")
            .expect("Duo 记录")
            .bg_rating,
        Some(7_800)
    );
}

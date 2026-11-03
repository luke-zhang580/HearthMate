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

/// 原生复现：清除成功、正常退出后，watcher 冷启动再次投递原日志。
/// 清除边界必须随备份代次持久化；新局和明确的实时写入仍可保存。
#[test]
fn clear_survives_catchup_after_restart_and_undo_restores_previous_generation() {
    let dir = tempfile::tempdir().expect("临时目录");
    let now = Clock::System.now_ms();
    let old = record("cleared-log", "GT_ARENA", None, now - 1_000);
    let service = open(dir.path());
    assert!(service.on_match(&old, true).appended);
    let cleared = service.clear(now, "2026-10-27T00:00:00.000Z", "test");
    assert!(cleared.ok, "{cleared:?}");
    service.flush().expect("正常退出检查点");
    drop(service);

    let reopened = open(dir.path());
    // 首条 watcher 输入可以早于异步启动重投，不能依赖启动任务先执行。
    assert!(
        !reopened.on_match(&old, true).appended,
        "旧日志不能复活已清除战绩"
    );
    assert_eq!(reopened.replay_pending_matches().appended, 0);
    assert!(reopened.snapshot().matches.is_empty());
    assert!(
        reopened
            .on_match(&record("new-log", "GT_ARENA", None, now + 1), true)
            .appended
    );
    assert!(
        reopened
            .on_match(&record("live-clock-skew", "GT_ARENA", None, now - 1), false)
            .appended
    );
    reopened.flush().expect("后续检查点保留边界");
    drop(reopened);
    let again = open(dir.path());
    assert!(!again.on_match(&old, true).appended);
    assert_eq!(again.snapshot().matches.len(), 2);

    let undo = open(&cleared.undo_backup.expect("撤销包"));
    assert_eq!(undo.snapshot().matches.len(), 1);
    assert!(
        undo.on_match(&record("other-old-log", "GT_ARENA", None, now - 1), true)
            .appended,
        "清除前备份不能带入新一代的清除边界"
    );
}

#[test]
fn flush_before_startup_replay_preserves_loaded_pending_matches() {
    let dir = tempfile::tempdir().expect("临时目录");
    let service = open(dir.path());
    let row = record("startup-pending", "GT_ARENA", None, 1);
    with_blocked_wal(dir.path(), || assert!(service.on_match(&row, true).queued));
    drop(service);
    let reopened = open(dir.path());
    reopened.flush().expect("启动重投前的检查点");
    drop(reopened);
    let again = open(dir.path());
    assert_eq!(again.replay_pending_matches().appended, 1);
    assert_eq!(again.replay_pending_matches().appended, 0);
    assert!(again.find_record("source:startup-pending").is_some());
}

#[test]
fn unreadable_clear_boundary_preserves_file_and_queues_catchup_without_counting_attempts() {
    let dir = tempfile::tempdir().expect("临时目录");
    let pending = dir.path().join(PENDING_MATCHES_FILE);
    let original = r#"{"v":1,"pending":[],"failed":[],"catchupClearedThrough":"unknown"}"#;
    std::fs::write(&pending, original).expect("损坏边界");
    let service = open(dir.path());
    assert!(
        service
            .on_match(&record("old-log", "GT_ARENA", None, 1), true)
            .queued
    );
    assert_eq!(service.retry_pending_matches().appended, 0);
    assert!(service.snapshot().matches.is_empty());
    assert_eq!(lock(&service.queue).pending[0].attempts, 0);
    assert!(service.flush().is_err());
    assert_eq!(std::fs::read_to_string(pending).expect("原件"), original);
}

#[test]
fn clear_identity_survives_failed_clear_and_clock_rollback() {
    let dir = tempfile::tempdir().expect("临时目录");
    let service = open(dir.path());
    let first = record("first-clear", "GT_ARENA", None, 90);
    assert!(service.on_match(&first, true).appended);
    assert!(service.clear(100, "2026-10-27T00:00:01.000Z", "test").ok);
    let second = record("after-first-clear", "GT_ARENA", None, 150);
    assert!(service.on_match(&second, true).appended);
    with_blocked_wal(dir.path(), || {
        assert!(!service.clear(200, "2026-10-27T00:00:02.000Z", "test").ok);
    });
    assert!(service.find_record("source:after-first-clear").is_some());
    assert!(service.clear(50, "2026-10-27T00:00:03.000Z", "test").ok);
    service.flush().expect("检查点");
    drop(service);
    let reopened = open(dir.path());
    assert!(!reopened.on_match(&first, true).appended);
    assert!(
        !reopened.on_match(&second, true).appended,
        "时间回拨不能复活已清除记录"
    );
    assert!(
        reopened
            .on_match(
                &record("new-after-clock-rollback", "GT_ARENA", None, 25),
                true
            )
            .appended
    );
}

#[test]
fn clear_identity_accepts_unseen_older_matches_and_rejects_reanchored_cleared_matches() {
    let dir = tempfile::tempdir().expect("临时目录");
    let service = open(dir.path());
    let old = record("cleared-future", "GT_ARENA", None, 500_000);
    assert!(service.on_match(&old, true).appended);
    let negative = record("pre-epoch-clock", "GT_ARENA", None, -1_000);
    assert!(service.on_match(&negative, true).appended);
    assert!(
        service
            .clear(100_000, "2026-10-27T00:01:00.000Z", "test")
            .ok
    );
    drop(service);
    let reopened = open(dir.path());
    assert_eq!(
        reopened.on_match(&negative, true),
        MatchLanded::default(),
        "合法负时间戳不能让清除摘要拒读"
    );
    assert!(
        reopened
            .on_match(&record("new-backdated", "GT_ARENA", None, 50_000), true)
            .appended,
        "首次出现的对局不能仅因时间早于清除被静默丢弃"
    );
    assert!(
        !reopened.on_match(&old, true).appended,
        "已清除的未来时间记录不能复活"
    );
    let mut reanchored = old;
    reanchored["ts"] = json!(900_000);
    reanchored["durationSec"] = json!(247);
    reanchored["note"] = json!("重新解析的备注不参与身份");
    assert!(
        !reopened.on_match(&reanchored, true).appended,
        "同一来源重算时间仍是同一局"
    );
}

#[test]
fn clear_identity_covers_archive_pending_parked_and_source_collisions() {
    let dir = tempfile::tempdir().expect("临时目录");
    let archived = record("archived", "GT_ARENA", None, 10_000);
    std::fs::write(
        dir.path().join("matches.archive.jsonl"),
        format!("{archived}\n"),
    )
    .expect("归档");
    let parked = record("parked", "GT_ARENA", None, 20_000);
    let pending = record("pending", "GT_ARENA", None, 30_000);
    let service = open(dir.path());
    let first = record("collision-root", "GT_ARENA", None, 50_000);
    let mut second = first.clone();
    second["result"] = json!("LOST");
    assert!(service.on_match(&first, true).appended);
    assert!(service.on_match(&second, true).appended);
    let collision = service
        .with_store(|m| m.records().iter().find(|r| r.result == "LOST").cloned())
        .expect("碰撞分流");
    assert!(collision
        .source_key
        .as_deref()
        .is_some_and(|key| key.starts_with("collision:v2:")));
    service.flush().expect("保存活动记录");
    drop(service);
    std::fs::write(
        dir.path().join(PENDING_MATCHES_FILE),
        json!({
            "v": 1, "pending": [{"record": sanitize_match_record(&pending).expect("完整记录"), "attempts": 3}],
            "failed": [{"record": sanitize_match_record(&parked).expect("完整记录"), "reason": "overflow", "at": 1}]
        }).to_string(),
    ).expect("待重试和暂停重试");
    let service = open(dir.path());
    assert_eq!(lock(&service.queue).pending.len(), 1);
    assert_eq!(lock(&service.queue).failed.len(), 1);
    assert!(service.clear(40_000, "2026-10-27T00:02:00.000Z", "test").ok);
    drop(service);
    let reopened = open(dir.path());
    assert_eq!(reopened.replay_pending_matches().appended, 0);
    for row in [
        &archived,
        &parked,
        &pending,
        &first,
        &second,
        &serde_json::to_value(collision).expect("碰撞记录"),
    ] {
        assert_eq!(
            reopened.on_match(row, true),
            MatchLanded::default(),
            "已清除的记录不能复活: {row}"
        );
    }
    let mut distinct = first;
    distinct["result"] = json!("TIED");
    assert!(
        reopened.on_match(&distinct, true).appended,
        "同来源键但不兼容的新局仍应保存"
    );
}

#[test]
fn clear_identity_upgrades_legacy_replay_without_erasing_distinct_matches() {
    let dir = tempfile::tempdir().expect("临时目录");
    let service = open(dir.path());
    let mut old = record("", "GT_ARENA", None, 50_000);
    old.as_object_mut().expect("记录").remove("sourceKey");
    old["oppName"] = json!("旧对手");
    old["myPlayed"] = json!([{"cardId":"ABC", "name":"不得保留明细", "count":1}]);
    assert!(service.on_match(&old, true).appended);
    assert!(service.clear(10_000, "2026-10-27T00:03:00.000Z", "test").ok);
    drop(service);
    let text = std::fs::read_to_string(dir.path().join(PENDING_MATCHES_FILE)).expect("身份摘要");
    for private_text in ["旧对手", "不得保留明细", "故障前备注", "futureField"] {
        assert!(
            !text.contains(private_text),
            "清除身份不应保留 {private_text}"
        );
    }
    let reopened = open(dir.path());
    assert!(!reopened.on_match(&old, true).appended);
    let mut upgraded = old;
    upgraded["sourceKey"] = json!("restored-source");
    upgraded["ts"] = json!(51_000);
    upgraded["myPlayed"] = json!([]);
    assert!(
        !reopened.on_match(&upgraded, true).appended,
        "legacy 升级来源时沿用兼容判定"
    );
    upgraded["ts"] = json!(80_000);
    assert!(
        !reopened.on_match(&upgraded, true).appended,
        "跨时间桶的 30 秒边界仍匹配"
    );
    upgraded["ts"] = json!(80_001);
    assert!(
        reopened.on_match(&upgraded, true).appended,
        "超出 legacy 容差不能误删新局"
    );
    upgraded["ts"] = json!(51_000);
    upgraded["oppName"] = json!("不同对手");
    assert!(reopened.on_match(&upgraded, true).appended);
}

#[test]
fn clear_identity_migration_retains_only_the_preexisting_legacy_time_floor() {
    let dir = tempfile::tempdir().expect("临时目录");
    std::fs::write(
        dir.path().join(PENDING_MATCHES_FILE),
        r#"{"v":1,"pending":[],"failed":[],"catchupClearedThrough":100}"#,
    )
    .expect("旧时间边界");
    let service = open(dir.path());
    let deleted = record("migration", "GT_ARENA", None, 200);
    assert!(service.on_match(&deleted, true).appended);
    assert!(service.clear(300, "2026-10-27T00:04:00.000Z", "test").ok);
    drop(service);
    let reopened = open(dir.path());
    assert!(
        !reopened
            .on_match(&record("legacy-unknown", "GT_ARENA", None, 100), true)
            .appended
    );
    assert!(!reopened.on_match(&deleted, true).appended);
    assert!(
        reopened
            .on_match(&record("unseen", "GT_ARENA", None, 150), true)
            .appended,
        "新清除不能继续扩大迁移来的旧时间限制"
    );
}

#[test]
fn clear_identity_malformed_metadata_is_preserved_and_blocks_unsafe_catchup() {
    for metadata in [
        json!(null),
        json!({"v":2,"legacyThrough":null,"matches":{}}),
        json!({"v":1,"legacyThrough":-1,"matches":{}}),
        json!({"v":1,"legacyThrough":null,"matches":{"legacy":[{"key":"legacy:broken"}]}}),
    ] {
        let dir = tempfile::tempdir().expect("临时目录");
        let pending = dir.path().join(PENDING_MATCHES_FILE);
        let original =
            json!({"v":1,"pending":[],"failed":[],"catchupClearedMatches":metadata}).to_string();
        std::fs::write(&pending, &original).expect("损坏身份");
        let service = open(dir.path());
        assert!(
            service
                .on_match(&record("unsafe", "GT_ARENA", None, 1), true)
                .queued
        );
        assert_eq!(service.retry_pending_matches().appended, 0);
        assert_eq!(lock(&service.queue).pending[0].attempts, 0);
        assert!(service.flush().is_err());
        assert!(!service.clear(100, "2026-10-27T00:05:00.000Z", "test").ok);
        assert_eq!(
            std::fs::read_to_string(&pending).expect("保留原件"),
            original
        );
    }
}

#[test]
fn unresolved_clear_rollback_does_not_accept_the_uncommitted_catchup_boundary() {
    let dir = tempfile::tempdir().expect("临时目录");
    let pending = dir.path().join(PENDING_MATCHES_FILE);
    let restore = dir.path().join("pending-matches.json.clear-restore-1");
    let original = r#"{"v":1,"pending":[],"failed":[],"catchupClearedThrough":1000}"#;
    std::fs::write(&pending, original).expect("清除中的新边界");
    std::fs::create_dir(&restore).expect("回滚副本暂不可读");
    std::fs::write(
        dir.path().join("matches.clear-journal.json"),
        json!({
            "v":1, "phase":"mutating", "pendingBackup":restore
        })
        .to_string(),
    )
    .expect("未提交事务");
    let service = open(dir.path());
    let row = record("rollback-catchup", "GT_ARENA", None, 200);
    let landed = service.on_match(&row, true);
    assert!(
        landed.queued && !landed.appended,
        "不能按未提交边界静默丢弃：{landed:?}"
    );
    for _ in 0..MAX_MATCH_WRITE_ATTEMPTS + 5 {
        assert_eq!(service.retry_pending_matches().appended, 0);
    }
    {
        let queue = lock(&service.queue);
        assert_eq!(queue.pending.len(), 1);
        assert_eq!(queue.pending[0].attempts, 0, "回滚拒写不消耗重试次数");
        assert!(queue.failed.is_empty(), "回滚拒写不能转为 exhausted");
        assert!(queue.spill_error.is_some(), "应报告 spill 保护性拒写");
    }
    assert!(service.flush().is_err(), "不能覆盖待还原文件");
    assert_eq!(
        std::fs::read_to_string(&pending).expect("保留原件"),
        original,
        "重试和检查点均不能覆盖未完成回滚的 pending 原件"
    );
    drop(service);
    std::fs::remove_dir(&restore).expect("解除回滚故障");
    std::fs::write(
        &restore,
        r#"{"v":1,"pending":[],"failed":[],"catchupClearedThrough":100}"#,
    )
    .expect("旧代次副本恢复可读");
    let reopened = open(dir.path());
    assert!(
        reopened.on_match(&row, true).appended,
        "重启恢复旧边界后应允许该局"
    );
    assert!(
        !reopened
            .on_match(&record("older", "GT_ARENA", None, 100), true)
            .appended
    );
}

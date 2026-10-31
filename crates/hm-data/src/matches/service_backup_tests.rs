//! 在归档句柄捕获后、锁外复制前安排写入，核对备份与重启后的独立预期。
use super::recovery_tests::{open, with_blocked_wal};
use super::*;
use crate::fs::{backup, restore, FsError};
use serde_json::json;
use std::cell::RefCell;

thread_local! {
    static AFTER_CAPTURE: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
}

pub(super) fn after_capture() {
    let hook = AFTER_CAPTURE.with(|slot| slot.borrow_mut().take());
    if let Some(hook) = hook {
        hook();
    }
}

fn with_capture_hook<T>(hook: impl FnOnce() + 'static, copy: impl FnOnce() -> T) -> T {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            AFTER_CAPTURE.with(|slot| slot.borrow_mut().take());
        }
    }
    let _reset = Reset;
    AFTER_CAPTURE.with(|slot| assert!(slot.replace(Some(Box::new(hook))).is_none()));
    let result = copy();
    AFTER_CAPTURE.with(|slot| assert!(slot.borrow().is_none(), "必须命中归档复制边界"));
    result
}

fn row(id: usize) -> Value {
    json!({
        "ts": 1_700_000_000_000_i64 + id as i64,
        "sourceKey": format!("backup:{id}"), "result": "WON",
        "note": "初始备注", "futureField": {"id": id}
    })
}

fn seeded(dir: &Path, end: usize, archived: bool) -> Arc<MatchService> {
    let rows: Vec<_> = (1..=end).map(row).collect();
    std::fs::write(
        dir.join("matches.json"),
        serde_json::to_vec(&rows).expect("快照"),
    )
    .expect("写快照");
    if archived {
        std::fs::write(dir.join("matches.archive.jsonl"), format!("{}\n", row(0)))
            .expect("写独立的归档记录");
    }
    let service = Arc::new(open(dir));
    assert!(service
        .set_note("source:backup:1", "备份前的新备注")
        .expect("备注 WAL"));
    service
}

fn assert_rows(service: &MatchService, ids: impl IntoIterator<Item = usize>, first_note: &str) {
    let rows = service.with_store(|store| store.all_records(true));
    let ids: Vec<_> = ids.into_iter().collect();
    assert_eq!(rows.len(), ids.len(), "不能缺失或重复");
    for (record, id) in rows.iter().zip(ids) {
        assert_eq!(
            record.source_key.as_deref(),
            Some(format!("backup:{id}").as_str())
        );
        assert_eq!(record.ts, 1_700_000_000_000 + id as i64);
        assert_eq!(record.extra.get("futureField"), Some(&json!({"id": id})));
        assert_eq!(
            record.note.as_deref(),
            Some(if id == 1 { first_note } else { "初始备注" })
        );
    }
}

fn publish(service: &MatchService, parent: &Path, stamp: &str) -> Result<PathBuf, FsError> {
    backup::publish_backup(
        parent,
        &service.user_data,
        "test",
        stamp,
        1_700_000_000_000,
        "",
        &[],
        |staging| service.copy_backup_group(staging),
    )
    .map(|(dir, _)| dir)
}

#[test]
fn archive_growth_after_capture_keeps_the_exact_backup_prefix_and_note() {
    let dir = tempfile::tempdir().expect("临时目录");
    let cap = super::super::MATCH_ACTIVE_RECORDS_MAX;
    let service = seeded(dir.path(), cap, true);
    let original_archive = std::fs::read(dir.path().join("matches.archive.jsonl")).expect("原归档");
    let parent = tempfile::tempdir().expect("备份目标");
    let writer = Arc::clone(&service);
    let backup = with_capture_hook(
        move || {
            assert!(writer
                .set_note("source:backup:1", "捕获后更新的备注")
                .expect("新备注"));
            assert!(writer.on_match(&row(cap + 1), false).appended);
            assert!(writer.on_match(&row(cap + 2), false).appended);
        },
        || publish(&service, parent.path(), "2023-11-14T22:13:20.000Z"),
    )
    .expect("完整发布");
    assert!(
        std::fs::metadata(dir.path().join("matches.archive.jsonl"))
            .expect("增长")
            .len()
            > original_archive.len() as u64
    );
    assert_eq!(
        std::fs::read(backup.join("matches.archive.jsonl")).expect("备份归档"),
        original_archive
    );
    let restored = open(&backup);
    assert_eq!(restored.replay_pending_matches().appended, 0);
    assert_rows(&restored, 0..=cap, "备份前的新备注");
    drop(service);
    let live = open(dir.path());
    assert_rows(&live, 0..=cap + 2, "捕获后更新的备注");
}

#[test]
fn clear_after_capture_preserves_the_old_archive_handle_in_the_backup() {
    let dir = tempfile::tempdir().expect("临时目录");
    let service = seeded(dir.path(), 2, true);
    let parent = tempfile::tempdir().expect("备份目标");
    let writer = Arc::clone(&service);
    let backup = with_capture_hook(
        move || {
            let cleared = writer.clear(1_700_000_001_000, "2023-11-14T22:13:21.000Z", "test");
            assert!(cleared.ok, "{cleared:?}");
            assert!(writer.on_match(&row(9), false).appended);
        },
        || publish(&service, parent.path(), "2023-11-14T22:13:20.000Z"),
    )
    .expect("捕获时的完整版本仍可复制");
    assert_eq!(
        std::fs::metadata(dir.path().join("matches.archive.jsonl"))
            .expect("清除后的归档")
            .len(),
        0
    );
    assert_rows(&open(&backup), 0..=2, "备份前的新备注");
    drop(service);
    let live = open(dir.path());
    assert_eq!(live.replay_pending_matches().appended, 0);
    assert_rows(&live, [9], "未使用");
}

#[test]
fn truncated_captured_archive_rejects_the_package_and_keeps_the_previous_backup() {
    let dir = tempfile::tempdir().expect("临时目录");
    let service = seeded(dir.path(), 2, true);
    let parent = tempfile::tempdir().expect("备份目标");
    let previous =
        publish(&service, parent.path(), "2023-11-14T22:13:20.000Z").expect("已有手工备份");
    let manifest = std::fs::read(previous.join("manifest.json")).expect("原清单");
    let source = dir.path().join("matches.archive.jsonl");
    let result = with_capture_hook(
        move || {
            std::fs::OpenOptions::new()
                .write(true)
                .open(source)
                .expect("打开原文件")
                .set_len(0)
                .expect("注入原地截断")
        },
        || publish(&service, parent.path(), "2023-11-14T22:13:21.000Z"),
    );
    match result.expect_err("截断不能发布成功") {
        FsError::Io { op, source, .. } => {
            assert_eq!(op, "copy");
            assert_eq!(source.kind(), std::io::ErrorKind::UnexpectedEof);
        }
        error => panic!("应为归档复制失败：{error}"),
    }
    let entries: Vec<_> = std::fs::read_dir(parent.path())
        .expect("备份目录")
        .map(|entry| entry.expect("目录项").path())
        .collect();
    assert_eq!(entries, vec![previous.clone()], "失败的暂存包必须清理");
    assert_eq!(
        std::fs::read(previous.join("manifest.json")).expect("原清单仍在"),
        manifest
    );
    assert_rows(&open(&previous), 0..=2, "备份前的新备注");
}

fn restore_into(backup: &Path, dest: &Path) -> PathBuf {
    let prepared = restore::prepare_restore(
        &backup::BACKUP_USER_DATA_FILES,
        backup,
        dest,
        &crate::restore_checks::body_checkers(),
    )
    .expect("正文与摘要校验")
    .expect("非空备份");
    restore::stage_restore(prepared).expect("确认恢复");
    let restore::RestoreOutcome::Applied { previous_dir, .. } =
        restore::apply_pending_restore(dest).expect("启动换入")
    else {
        panic!("应已成功换入");
    };
    previous_dir
}

#[test]
fn restore_switches_catchup_clear_boundary_with_the_selected_match_generation() {
    let dir = tempfile::tempdir().expect("临时目录");
    let service = seeded(dir.path(), 2, false);
    let cleared = service.clear(1_700_000_000_003, "2026-10-27T01:00:00.000Z", "test");
    assert!(cleared.ok);
    assert!(service.on_match(&row(4), true).appended);
    let parent = tempfile::tempdir().expect("备份目录");
    let after_clear =
        publish(&service, parent.path(), "2026-10-27T01:00:01.000Z").expect("新代次备份");
    drop(service);

    restore_into(&cleared.undo_backup.expect("清除前备份"), dir.path());
    let undo = open(dir.path());
    assert_eq!(undo.snapshot().matches.len(), 2);
    assert!(
        undo.on_match(&row(3), true).appended,
        "撤销应恢复旧代次的导入范围"
    );
    drop(undo);

    restore_into(&after_clear, dir.path());
    let restored = open(dir.path());
    assert!(
        !restored.on_match(&row(2), true).appended,
        "新代次的清除边界也要恢复"
    );
    assert_eq!(restored.snapshot().matches.len(), 1);
    assert!(restored.find_record("source:backup:4").is_some());
}

#[test]
fn restoring_with_pending_replays_only_the_selected_generation_and_keeps_the_other() {
    let source = tempfile::tempdir().expect("备份源");
    let service = seeded(source.path(), 2, false);
    with_blocked_wal(source.path(), || {
        assert!(service.on_match(&row(3), false).queued)
    });
    let packages = tempfile::tempdir().expect("备份包");
    let selected =
        publish(&service, packages.path(), "2023-11-14T22:13:20.000Z").expect("含待重投的备份");

    let target = tempfile::tempdir().expect("当前会话");
    let current = seeded(target.path(), 1, false);
    assert!(current
        .set_note("source:backup:1", "恢复前会话的备注")
        .expect("当前备注"));
    assert!(current.on_match(&row(90), false).appended);
    with_blocked_wal(target.path(), || {
        assert!(current.on_match(&row(91), false).queued)
    });
    current.flush().expect("退出检查点");
    drop(current);
    let previous = restore_into(&selected, target.path());
    let restored = open(target.path());
    assert_eq!(restored.replay_pending_matches().appended, 1);
    assert_rows(&restored, 1..=3, "备份前的新备注");
    assert!(restored.pending_match_writes_vm().is_none());
    drop(restored);
    let reopened = open(target.path());
    assert_eq!(reopened.replay_pending_matches().appended, 0);
    assert_rows(&reopened, 1..=3, "备份前的新备注");

    // 被换出的另一代仍是完整可恢复的包，自己的待重投不会混进选中的那一代。
    let undo_target = tempfile::tempdir().expect("恢复原会话");
    restore_into(&previous, undo_target.path());
    let undo = open(undo_target.path());
    assert_eq!(undo.replay_pending_matches().appended, 1);
    assert_rows(&undo, [1, 90, 91], "恢复前会话的备注");
    drop(undo);
    let undo_reopened = open(undo_target.path());
    assert_eq!(undo_reopened.replay_pending_matches().appended, 0);
    assert_rows(&undo_reopened, [1, 90, 91], "恢复前会话的备注");
}

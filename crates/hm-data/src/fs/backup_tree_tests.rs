//! 可淘汰回放树：分别验证正常消失、读取失败及目标丢失，不把 IO 错误当成缺文件。
use super::*;
use crate::fs::restore::{apply_pending_restore, prepare_restore, stage_restore, RestoreOutcome};
use crate::matches::snippet::{
    prune_snippets, read_snippet, save_snippet, snippet_path, CapturedSnippet, SnippetMeta,
    SnippetSaved,
};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::io::{self, Write};

type CopyHook = Box<dyn FnOnce(&Path, &Path)>;

enum Fault {
    Metadata(String),
    Entry,
    BeforeCopy(String, CopyHook),
}
thread_local! {
    static FAULT: RefCell<Option<Fault>> = const { RefCell::new(None) };
}

fn with_fault<T>(fault: Fault, action: impl FnOnce() -> T) -> T {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            FAULT.with(|slot| slot.borrow_mut().take());
        }
    }
    let _reset = Reset;
    FAULT.with(|slot| assert!(slot.replace(Some(fault)).is_none()));
    let result = action();
    FAULT.with(|slot| assert!(slot.borrow().is_none(), "故障点必须实际执行"));
    result
}

pub(super) fn metadata_result(
    rel: &str,
    result: io::Result<fs::Metadata>,
) -> io::Result<fs::Metadata> {
    let fail = FAULT.with(|slot| {
        let mut slot = slot.borrow_mut();
        let hit = matches!(slot.as_ref(), Some(Fault::Metadata(path)) if path == rel);
        if hit {
            slot.take();
        }
        hit
    });
    if fail {
        Err(io::Error::from(io::ErrorKind::PermissionDenied))
    } else {
        result
    }
}

pub(super) fn entry_result(
    rel: &str,
    result: io::Result<fs::DirEntry>,
) -> io::Result<fs::DirEntry> {
    let fail = FAULT.with(|slot| {
        let mut slot = slot.borrow_mut();
        let hit = rel == "replays"
            && matches!(slot.as_ref(), Some(Fault::Entry))
            && result
                .as_ref()
                .is_ok_and(|entry| entry.file_name() == format!("{}.log.gz", key(2)).as_str());
        if hit {
            slot.take();
        }
        hit
    });
    if fail {
        Err(io::Error::other("injected directory entry failure"))
    } else {
        result
    }
}

pub(super) fn before_copy(rel: &str, src: &Path, dest: &Path) {
    let fault = FAULT.with(|slot| {
        let mut slot = slot.borrow_mut();
        if matches!(slot.as_ref(), Some(Fault::BeforeCopy(path, _)) if path == rel) {
            slot.take()
        } else {
            None
        }
    });
    if let Some(Fault::BeforeCopy(_, action)) = fault {
        action(src, dest);
    }
}

fn key(id: u8) -> String {
    format!("{id:064x}")
}
fn rel(id: u8) -> String {
    format!("replays/{}.log.gz", key(id))
}
fn body(id: u8) -> String {
    format!("fixture replay {id}\n")
}

fn seed(user: &Path) {
    fs::create_dir_all(user.join("replays")).expect("回放目录");
    fs::write(
        user.join("matches.json"),
        json!([
            {"ts":1,"result":"WON","sourceKey":key(1)},
            {"ts":2,"result":"LOST","sourceKey":key(2)},
            {"ts":3,"result":"WON","sourceKey":key(3)}
        ])
        .to_string(),
    )
    .expect("独立战绩");
    for id in 1..=3 {
        let body = body(id);
        let meta = SnippetMeta {
            v: 1,
            source_key: key(id),
            game_type: Some("GT_RANKED".into()),
            lines: 1,
            raw_bytes: body.len() as u64,
            truncated: false,
        };
        let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        writeln!(
            gzip,
            "#HMSNIP1 {}",
            serde_json::to_string(&meta).expect("头部")
        )
        .expect("gzip 头");
        gzip.write_all(body.as_bytes()).expect("gzip 正文");
        let captured = CapturedSnippet {
            source_key: key(id),
            gz: gzip.finish().expect("gzip"),
            meta,
        };
        assert!(matches!(
            save_snippet(&user.join("replays"), &captured).expect("实际片段写入"),
            SnippetSaved::Written { .. }
        ));
        let modified =
            std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000 + u64::from(id));
        fs::File::options()
            .write(true)
            .open(user.join(rel(id)))
            .expect("片段句柄")
            .set_times(fs::FileTimes::new().set_modified(modified))
            .expect("独立淘汰顺序");
    }
    fs::write(
        user.join("replays/.partial.log.gz.123.abcdef.tmp"),
        b"partial",
    )
    .expect("未完成片段");
}

fn publish(user: &Path, parent: &Path) -> Result<(PathBuf, Vec<String>), FsError> {
    publish_backup(
        parent,
        user,
        "test",
        "2023-11-14T22:13:20.000Z",
        1_700_000_000_000,
        "",
        backup_trees(true),
        |dest| backup_copy_user_data_files(&BACKUP_USER_DATA_FILES, user, dest),
    )
}

fn verify_and_restore(package: &Path, copied: &[String], expected: &[u8]) {
    let mut names = vec!["matches.json".to_owned()];
    names.extend(expected.iter().map(|id| rel(*id)));
    assert_eq!(copied, names);
    let manifest: Value =
        serde_json::from_slice(&fs::read(package.join("manifest.json")).expect("清单"))
            .expect("JSON");
    assert_eq!(manifest["files"], json!(names));
    let entries = manifest["entries"].as_array().expect("摘要条目");
    assert_eq!(entries.len(), names.len());
    for (entry, name) in entries.iter().zip(&names) {
        let bytes = fs::read(package.join(name)).expect("被列出的文件");
        assert_eq!(entry["name"], *name);
        assert_eq!(entry["bytes"], bytes.len());
        assert_eq!(entry["sha256"], hm_core::util::sha256_hex(&bytes));
    }
    let restored = tempfile::tempdir().expect("恢复目标");
    fs::create_dir(restored.path().join("replays")).expect("原回放树");
    fs::write(
        restored.path().join("replays/old.log.gz"),
        b"old generation",
    )
    .expect("旧树文件");
    let prepared = prepare_restore(
        &BACKUP_USER_DATA_FILES,
        package,
        restored.path(),
        &crate::restore_checks::body_checkers(),
    )
    .expect("完整校验")
    .expect("有效包");
    stage_restore(prepared).expect("确认恢复");
    assert!(matches!(
        apply_pending_restore(restored.path()).expect("换入"),
        RestoreOutcome::Applied { .. }
    ));
    assert!(!restored.path().join("replays/old.log.gz").exists());
    let mut actual: Vec<_> = fs::read_dir(restored.path().join("replays"))
        .expect("恢复树")
        .map(|entry| {
            entry
                .expect("文件")
                .file_name()
                .into_string()
                .expect("名字")
        })
        .collect();
    actual.sort();
    assert_eq!(
        actual,
        expected
            .iter()
            .map(|id| format!("{}.log.gz", key(*id)))
            .collect::<Vec<_>>()
    );
    for id in expected {
        let snippet =
            read_snippet(&restored.path().join("replays"), &key(*id)).expect("恢复回放可读");
        assert_eq!(snippet.meta.source_key, key(*id));
        assert_eq!(snippet.body, body(*id));
        let modified =
            std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000 + u64::from(*id));
        assert_eq!(
            fs::metadata(snippet_path(&restored.path().join("replays"), &key(*id)))
                .expect("mtime")
                .modified()
                .expect("mtime"),
            modified
        );
    }
    let mut matches = crate::matches::MatchStore::open(
        &restored.path().join("matches.json"),
        crate::matches::MatchStoreOptions::default(),
    );
    let keys: Vec<_> = matches
        .all_records(true)
        .iter()
        .map(|record| record.source_key.clone())
        .collect();
    assert_eq!(
        keys,
        (1..=3).map(|id| Some(key(id))).collect::<Vec<_>>(),
        "回放淘汰不删除战绩"
    );
}

fn assert_no_package(parent: &Path) {
    assert_eq!(
        fs::read_dir(parent).expect("输出目录").count(),
        0,
        "失败时不留暂存或成功包"
    );
}

#[test]
fn pruning_between_metadata_and_copy_skips_only_evicted_replays_and_restores_the_rest() {
    let root = tempfile::tempdir().expect("临时目录");
    let user = root.path().join("user");
    seed(&user);
    let parent = root.path().join("backups");
    let fault = Fault::BeforeCopy(
        rel(2),
        Box::new(|src, _dest| {
            let removed = prune_snippets(src.parent().expect("片段目录"), 1, u64::MAX);
            assert_eq!(removed.len(), 2);
            assert!(!src.exists(), "第二份已由真实保留策略淘汰");
        }),
    );
    let (package, copied) =
        with_fault(fault, || publish(&user, &parent)).expect("正常淘汰不妨碍备份");
    assert!(!user.join(rel(1)).exists());
    assert!(!user.join(rel(2)).exists());
    assert!(user.join(rel(3)).exists());
    verify_and_restore(&package, &copied, &[1, 3]);
}

#[test]
fn unreadable_tree_metadata_rejects_backup_and_retry_restores_every_replay() {
    let root = tempfile::tempdir().expect("临时目录");
    let user = root.path().join("user");
    seed(&user);
    let parent = root.path().join("backups");
    let result = with_fault(Fault::Metadata(rel(2)), || publish(&user, &parent));
    assert!(
        matches!(result, Err(FsError::Io { op: "metadata", .. })),
        "读取失败不能当成不存在：{result:?}"
    );
    assert_no_package(&parent);
    let (package, copied) = publish(&user, &parent).expect("故障解除后重试");
    verify_and_restore(&package, &copied, &[1, 2, 3]);
}

#[test]
fn failed_directory_entry_rejects_backup_and_retry_restores_every_replay() {
    let root = tempfile::tempdir().expect("临时目录");
    let user = root.path().join("user");
    seed(&user);
    let parent = root.path().join("backups");
    let result = with_fault(Fault::Entry, || publish(&user, &parent));
    assert!(
        matches!(result, Err(FsError::Io { op: "readdir", .. })),
        "遍历错误不得被 flatten 丢弃：{result:?}"
    );
    assert_no_package(&parent);
    let (package, copied) = publish(&user, &parent).expect("故障解除后重试");
    verify_and_restore(&package, &copied, &[1, 2, 3]);
}

#[test]
fn missing_copy_destination_is_not_mistaken_for_an_evicted_source() {
    let root = tempfile::tempdir().expect("临时目录");
    let user = root.path().join("user");
    seed(&user);
    let parent = root.path().join("backups");
    let fault = Fault::BeforeCopy(
        rel(1),
        Box::new(|src, dest| {
            assert!(src.is_file());
            fs::remove_dir(dest.parent().expect("本次暂存树")).expect("移除仍为空的复制目标");
        }),
    );
    let result = with_fault(fault, || publish(&user, &parent));
    assert!(
        matches!(result, Err(FsError::Io { op: "copy", .. })),
        "来源仍在，不能跳过：{result:?}"
    );
    assert_no_package(&parent);
    let (package, copied) = publish(&user, &parent).expect("故障解除后重试");
    verify_and_restore(&package, &copied, &[1, 2, 3]);
}

#[cfg(windows)]
#[test]
fn sharing_locked_replay_rejects_backup_then_restores_after_unlock() {
    use std::os::windows::fs::OpenOptionsExt;
    let root = tempfile::tempdir().expect("临时目录");
    let user = root.path().join("user");
    seed(&user);
    let parent = root.path().join("backups");
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(user.join(rel(2)))
        .expect("独占文件锁");
    let result = publish(&user, &parent);
    assert!(
        matches!(result, Err(FsError::Io { op: "copy", .. })),
        "{result:?}"
    );
    assert_no_package(&parent);
    drop(held);
    let (package, copied) = publish(&user, &parent).expect("解锁后重试");
    verify_and_restore(&package, &copied, &[1, 2, 3]);
}

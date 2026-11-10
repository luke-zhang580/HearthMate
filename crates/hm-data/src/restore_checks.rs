//! 恢复前校验的判定器组装：[`body_checkers`] 把战绩 / 卡组库读取器自己的解析器装进
//! [`BodyCheckers`]，交给 [`crate::fs::restore::prepare_restore`] 透传到 `fs::backup_verify`。
//!
//! # 为什么单列一个顶层模块
//!
//! 日志 / 归档的正文校验与读取器**同口径**（同一行，读取器跳过的校验也算坏行），最直接的写法是
//! `fs::backup_verify` 直接调 `matches` / `decklib` 的解析器；但这两个存储模块本身依赖 `fs`（原子写、
//! 带重试的读），`fs` 反过来引用就成了模块环（`cargo xtask mod-cycles`）。所以 `fs` 只定义注入点
//! [`BodyCheckers`]，生产组装放在这里：本模块只有出边（→ `fs` / `matches` / `decklib`），hm-data 里的
//! 生产代码不依赖它（调用方是 hm-app 的 `restore-data`），不会成环。

use crate::fs::backup_verify::BodyCheckers;

/// 生产判定器：WAL / 归档逐行读取与 pending 元数据读取各用领域自己的解析逻辑。
#[must_use]
pub fn body_checkers() -> BodyCheckers {
    BodyCheckers {
        match_wal_line: crate::matches::store::classify_wal_line,
        deck_wal_line: crate::decklib::deck_wal_line_is_valid,
        archive_line: |raw| crate::matches::archive::parse_match_archive_line(raw).is_some(),
        pending_metadata: crate::matches::pending::classify_spill_metadata,
    }
}

#[cfg(test)]
mod tests {
    use super::body_checkers;
    use serde_json::json;

    #[test]
    fn pending_metadata_checker_agrees_with_startup_write_protection() {
        use crate::fs::backup_verify::PendingMetadata;
        use crate::matches::{
            pending::PendingMatchSpill, sanitize_match_record, CatchupClearBoundary,
        };
        let mut boundary = CatchupClearBoundary::new();
        boundary.remember(
            &sanitize_match_record(&json!({
                "ts": -1, "sourceKey":"known", "result":"WON", "oppName":"甲"
            }))
            .expect("合法记录"),
        );
        let current = json!({"v":1,"pending":[],"failed":[],"catchupClearedMatches":boundary});
        let mut with_time = current.clone();
        with_time["catchupClearedThrough"] = json!(100);
        let mut wrong_family = current.clone();
        let families = wrong_family["catchupClearedMatches"]["matches"]
            .as_object_mut()
            .expect("来源族");
        let key = families.keys().next().expect("一个族").clone();
        let entries = families.remove(&key).expect("身份");
        families.insert("wrong-family".into(), entries);
        let mut bad_hash = current.clone();
        bad_hash["catchupClearedMatches"]["matches"][&key][0]["fields"][4] = json!("not-a-sha256");
        let mut duplicate = current.clone();
        let entries = duplicate["catchupClearedMatches"]["matches"][&key]
            .as_array_mut()
            .expect("身份列表");
        entries.push(entries[0].clone());
        // (正文, 可读, 启动读取认出是旧构建的清除元数据：整份复制留底、读结果带损坏提示但不拒写)
        let cases = [
            (json!({"pending":[]}), true, false),
            (json!({"failed":[],"pending":null}), true, false),
            (
                json!({"pending":[{"unknown":"legacy tolerated row"}]}),
                false,
                false,
            ),
            (current, true, false),
            (with_time, true, false),
            (json!({}), false, false),
            (json!({"pending":null,"failed":{}}), false, false),
            (
                json!({"pending":[],"catchupClearedThrough":i64::MAX}),
                true,
                true,
            ),
            (json!({"catchupClearedThrough":100}), false, false),
            (
                json!({"pending":[],"catchupClearedThrough":null}),
                false,
                false,
            ),
            (
                json!({"pending":[],"catchupClearedThrough":1.5}),
                false,
                false,
            ),
            (
                json!({"pending":[],"catchupClearedThrough":-1}),
                false,
                false,
            ),
            (
                json!({"pending":[],"catchupClearedMatches":{"v":2,"legacyThrough":null,"matches":{}}}),
                false,
                false,
            ),
            (
                json!({"pending":[],"catchupClearedMatches":{"v":1,"legacyThrough":100,"matches":{}}}),
                true,
                true,
            ),
            (
                json!({"pending":[],"catchupClearedMatches":{"v":1,"legacyThrough":-1,"matches":{}}}),
                false,
                false,
            ),
            (wrong_family, false, false),
            (bad_hash, false, false),
            (duplicate, false, false),
        ];
        for (body, readable, set_aside) in cases {
            assert_eq!(
                (body_checkers().pending_metadata)(body.clone()),
                match (readable, set_aside) {
                    (false, _) => PendingMetadata::Reject,
                    (true, true) => PendingMetadata::SetAside,
                    (true, false) => PendingMetadata::Load,
                },
                "{body}"
            );
            let dir = tempfile::tempdir().expect("临时目录");
            let path = dir.path().join("pending-matches.json");
            let original = body.to_string();
            std::fs::write(&path, &original).expect("待重试文件");
            let mut spill = PendingMatchSpill::new(&path, crate::clock::Clock::Fixed(1));
            let read = spill.read();
            assert_eq!(!spill.write_blocked(), readable, "{body}");
            assert_eq!(read.error.is_none(), readable && !set_aside, "{body}");
            assert_eq!(
                std::fs::read_to_string(dir.path().join("pending-matches.json.corrupt-1")).ok(),
                set_aside.then(|| original.clone()),
                "{body}"
            );
            assert_eq!(std::fs::read_to_string(&path).expect("原件"), original);
        }
    }

    /// 同一份 `matches.json.wal`：恢复前校验放行的，开档后战绩库照常可写（坏行只是跳过）；开档会因认不出的检查点
    /// 拒写的，恢复前校验就拒绝整个备份包——不能恢复出一份一开就拒写的战绩库。
    #[test]
    fn match_wal_verdict_agrees_with_store_open() {
        use crate::fs::backup::{backup_manifest_json, BackupManifestEntry};
        use crate::fs::backup_verify::{verify_staged_backup, BackupDefect};
        use crate::fs::FsError;
        use crate::matches::store::{MatchStore, MatchStoreError, MatchStoreOptions};

        let append = |ts: i64| json!({ "op": "append", "rec": { "ts": ts, "sourceKey": format!("m-{ts}"), "result": "WON" } });
        let legacy_note = json!({ "op": "note", "ts": 1, "note": "旧笔记" });
        let v2_checkpoint = json!({ "op": "checkpoint", "v": 2, "count": 1, "bytes": 1 });
        let cases = [
            (vec![append(1), legacy_note.clone(), append(2)], true),
            (vec![append(1), v2_checkpoint.clone(), append(2)], false),
            (vec![v2_checkpoint, legacy_note], false),
        ];
        for (lines, writable) in cases {
            let body: String = lines.iter().map(|l| format!("\n{l}\n")).collect();
            let dir = tempfile::tempdir().expect("临时目录");
            let user_data = dir.path().join("userData");
            std::fs::create_dir_all(&user_data).expect("mkdir");
            std::fs::write(user_data.join("matches.json.wal"), &body).expect("WAL");
            let mut store = MatchStore::open(
                &user_data.join("matches.json"),
                MatchStoreOptions::default(),
            );
            let opened =
                store.append_unique(&json!({ "ts": 9, "sourceKey": "m-9", "result": "WON" }));
            assert_eq!(opened.is_ok(), writable, "{body}");
            if !writable {
                assert!(
                    matches!(opened, Err(MatchStoreError::AmbiguousWal)),
                    "{body}"
                );
            }

            let backup = dir.path().join("backup");
            let staging = dir.path().join("staging");
            std::fs::create_dir_all(&backup).expect("mkdir");
            std::fs::create_dir_all(&staging).expect("mkdir");
            std::fs::write(staging.join("matches.json.wal"), &body).expect("暂存");
            let staged = vec!["matches.json.wal".to_string()];
            let entry = BackupManifestEntry {
                name: "matches.json.wal".to_string(),
                bytes: body.len() as u64,
                sha256: hm_core::util::sha256_hex(body.as_bytes()),
            };
            let manifest =
                backup_manifest_json("9.9.9", "2026-11-07T00:00:00.000Z", &staged, &[entry], &[])
                    .expect("清单");
            std::fs::write(backup.join("manifest.json"), manifest).expect("写清单");
            let verdict = verify_staged_backup(
                &backup,
                &staging,
                &["matches.json.wal"],
                &staged,
                &[],
                &body_checkers(),
            );
            if writable {
                let verdict = verdict.unwrap_or_else(|e| panic!("{body}：{e}"));
                assert_eq!(
                    verdict.skipped_lines,
                    [("matches.json.wal".to_string(), 1)],
                    "{body}"
                );
            } else {
                assert!(
                    matches!(
                        &verdict,
                        Err(FsError::BackupInvalid(BackupDefect::Body { file, .. }))
                            if file == "matches.json.wal"
                    ),
                    "{body}：{verdict:?}"
                );
            }
        }
    }

    /// 三个判定器各给一条合法行、一条坏行（战绩 WAL 再加一条认不出的检查点）：结论符合预期，且与直接调读取器的
    /// 解析器一致。
    #[test]
    fn checkers_agree_with_readers() {
        use crate::fs::backup_verify::WalLineClass;
        let checkers = body_checkers();
        let now = 1_700_000_000_000_i64;
        for (line, class) in [
            (
                r#"{"op":"append","rec":{"ts":1,"result":"WON"}}"#,
                WalLineClass::Valid,
            ),
            (r#"{"op":"append","rec":{"ts":1}}"#, WalLineClass::Bad),
            (
                r#"{"op":"checkpoint","v":2,"count":1,"bytes":1}"#,
                WalLineClass::UnknownCheckpoint,
            ),
        ] {
            assert_eq!((checkers.match_wal_line)(line), class, "{line}");
            assert_eq!(
                (checkers.match_wal_line)(line),
                crate::matches::store::classify_wal_line(line),
                "{line}"
            );
        }
        for (line, ok) in [
            (r#"{"op":"remove","id":"d1"}"#, true),
            (r#"{"op":"rem"#, false),
        ] {
            assert_eq!((checkers.deck_wal_line)(line, now), ok, "{line}");
            assert_eq!(
                (checkers.deck_wal_line)(line, now),
                crate::decklib::deck_wal_line_is_valid(line, now),
                "{line}"
            );
        }
        for (line, ok) in [
            (r#"{"ts":1,"result":"WON"}"#, true),
            (r#"{"ts":1,"result":"DRAW"}"#, false),
        ] {
            assert_eq!((checkers.archive_line)(line.as_bytes()), ok, "{line}");
            assert_eq!(
                (checkers.archive_line)(line.as_bytes()),
                crate::matches::archive::parse_match_archive_line(line.as_bytes()).is_some(),
                "{line}"
            );
        }
    }
}

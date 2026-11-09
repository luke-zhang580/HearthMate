use super::{apply_backup_quota, delete_backups_blocking, parse_backup_names};
use hm_contract::ipc::{BackupDataReply, IpcErrorCode};
use serde_json::json;

#[test]
fn delete_backups_names_must_be_a_string_array() {
    assert_eq!(
        parse_backup_names(Some(&json!(["a", "b"]))),
        Some(vec!["a".into(), "b".into()])
    );
    assert_eq!(parse_backup_names(Some(&json!([]))), Some(Vec::new()));
    for bad in [
        json!("a"),
        json!(null),
        json!({ "a": 1 }),
        json!(["a", 1]),
        json!([null]),
    ] {
        assert_eq!(parse_backup_names(Some(&bad)), None, "{bad}");
    }
    assert_eq!(parse_backup_names(None), None);
}

#[test]
fn delete_backups_names_rejected_by_hm_data_reply_invalid() {
    let dir = tempfile::tempdir().expect("临时目录");
    // 路径穿越 / 不在清单的包名：hm-data 整体拒绝、一个都不删，回 invalid + 短因
    for name in ["../settings.json", "", "no-such-backup"] {
        let out = delete_backups_blocking(dir.path(), &[name.to_string()], 0);
        let v = serde_json::to_value(&out).expect("序列化");
        assert_eq!(v["ok"], json!(false), "{name}");
        assert_eq!(v["error"], json!("invalid"), "{name}");
        assert!(v.get("reason").is_some(), "{name}：{v}");
        assert!(
            v.get("deleted").is_none() && v.get("usage").is_none(),
            "{v}"
        );
    }
    // 空名单：删 0 个，照常回统计（error: null）
    let v = serde_json::to_value(delete_backups_blocking(dir.path(), &[], 0)).expect("序列化");
    assert_eq!(
        (v["ok"].clone(), v["error"].clone()),
        (json!(true), json!(null))
    );
    assert_eq!(v["deleted"], json!([]));
    assert_eq!(v["usage"]["capBytes"], json!(0));
    assert_eq!(v["usage"]["packages"], json!([]));
}

#[test]
fn backup_reply_carries_over_cap_and_pruned() {
    let dir = tempfile::tempdir().expect("临时目录");
    // 失败的回包原样返回，不清理；默认值（overCap false / pruned 0）不写出，线上字节与加字段前相同
    let failed = apply_backup_quota(BackupDataReply::failed(IpcErrorCode::Write), dir.path(), 1);
    let v = serde_json::to_value(&failed).expect("序列化");
    assert_eq!(v, json!({ "ok": false, "copied": [], "error": "write" }));
    // 成功：空目录下不限额 = 不超限、没清理，同样不写这两个键
    let ok = BackupDataReply::published("p".into(), vec!["matches.json".into()]);
    let v = serde_json::to_value(apply_backup_quota(ok, dir.path(), 0)).expect("序列化");
    assert_eq!(
        v,
        json!({ "ok": true, "copied": ["matches.json"], "path": "p" })
    );
    // serde 缺省：老形状（没有 overCap / pruned）照读
    let old: BackupDataReply =
        serde_json::from_value(json!({ "ok": true, "copied": [], "path": "p" })).expect("读回");
    assert!(!old.over_cap && old.pruned == 0);
}

/// 超限：自动清理较旧的自动备份后仍超上限，回包追加 `"overCap":true,"pruned":n`（键在 `path` 之后）。
#[test]
fn backup_reply_over_cap_writes_over_cap_and_pruned() {
    let dir = tempfile::tempdir().expect("临时目录");
    let root = hm_data::fs::backup::backups_dir(dir.path());
    // 三份恢复前自动备份（同一类，旧 → 新）各 10 字节；上限 1 字节：最新一份按「每类留最新」不删 → 删 2 份仍超限
    for day in ["01", "02", "03"] {
        let pkg = root.join(format!(
            "hearthmate-backup-2026-10-{day}T00-00-00-000Z-pre-restore"
        ));
        std::fs::create_dir_all(&pkg).expect("建备份包");
        std::fs::write(pkg.join("matches.json"), [b'x'; 10]).expect("写数据文件");
    }
    let ok = BackupDataReply::published("p".into(), vec!["matches.json".into()]);
    let reply = apply_backup_quota(ok, dir.path(), 1);
    assert!(reply.over_cap && reply.pruned == 2, "{reply:?}");
    assert_eq!(
        serde_json::to_string(&reply).expect("序列化"),
        r#"{"ok":true,"copied":["matches.json"],"path":"p","overCap":true,"pruned":2}"#
    );
    let back: BackupDataReply =
        serde_json::from_value(serde_json::to_value(&reply).expect("序列化")).expect("读回");
    assert_eq!(back, reply);
}

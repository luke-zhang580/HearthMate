use super::{
    decode_base64, decode_share_png, filter_of, find_match_record, png_size, run_backup,
    run_backup_replays, share_saved_reply,
};
use crate::stores::{test_stores, Stores};
use hm_contract::ipc::{
    ArchiveSummaryReply, ArenaModeSetResult, BackupDataReply, ClearMatchesReply, IpcErrorCode,
    IpcReply, IpcSavedPath, MatchPageReply, RestoreDataReply,
};
use hm_domain::ipc_validate as validate;
use serde_json::json;

#[cfg(windows)]
#[test]
fn backup_rejects_readable_but_write_locked_settings_then_retries() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().expect("临时目录");
    let ctx = crate::context::test_context(dir.path());
    let file = &ctx.paths().settings_file;
    let original = std::fs::read(file).expect("原设置");
    let geometry = json!({"x": 31, "y": 47, "anchor": {"h": "left", "x": 0.25, "y": 0.5}});
    let patch = json!({"overlayPosDeck": geometry});
    ctx.with_settings_mut(|c| {
        c.settings.set_deferred(patch.as_object().expect("补丁"));
    });
    // FILE_SHARE_READ：备份仍能读取旧文件，但原子替换被文件锁拒绝。
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(file)
        .expect("只允许共享读取");
    let denied = super::backup_context_reply(&ctx, false);
    assert!(!denied.ok, "设置未写出时不能发布成功备份：{denied:?}");
    assert_eq!(denied.error.as_deref(), Some("write"));
    assert!(denied.copied.is_empty());
    assert!(denied.path.is_none());
    assert_eq!(std::fs::read(file).expect("旧文件仍可读"), original);
    assert!(!hm_data::fs::backup::backups_dir(dir.path()).exists());
    assert!(ctx.read_settings(|c| c.settings.deferred_pending()));
    drop(lock);

    // 没有新的设置操作；再次备份先重试 Flush，再复制最新设置。
    let saved = super::backup_context_reply(&ctx, false);
    assert!(saved.ok, "解除文件锁后应可重试：{saved:?}");
    let destination = std::path::PathBuf::from(saved.path.expect("备份路径"));
    let settings: serde_json::Value = serde_json::from_slice(
        &std::fs::read(destination.join("settings.json")).expect("备份设置"),
    )
    .expect("JSON");
    assert_eq!(settings["overlayPosDeck"], geometry);
    assert!(!ctx.read_settings(|c| c.settings.deferred_pending()));
}

/// 分享图落盘成功即成功形状；没复制进剪贴板只多一个 `error: "clipboard"` 附注，`ok` / `path` 不变。
#[test]
fn share_saved_reply_marks_clipboard_failure_only() {
    let path = std::path::Path::new("/tmp/hm-share.png");
    assert_eq!(
        wire(&share_saved_reply(path, true)),
        json!({ "ok": true, "path": "/tmp/hm-share.png" })
    );
    assert_eq!(
        wire(&share_saved_reply(path, false)),
        json!({ "ok": true, "path": "/tmp/hm-share.png", "error": "clipboard" })
    );
}

/// 回包的线上形状（命令经 Tauri 序列化出去的就是它）。
fn wire<T: serde::Serialize>(x: &T) -> serde_json::Value {
    serde_json::to_value(x).expect("序列化")
}

/// 线上字节（键序敏感）。
fn wire_text<T: serde::Serialize>(x: &T) -> String {
    serde_json::to_string(x).expect("序列化")
}

fn keys(v: &serde_json::Value) -> Vec<&str> {
    v.as_object()
        .expect("对象")
        .keys()
        .map(String::as_str)
        .collect()
}

/// `get-match-page` 的线上形状（回包类型化后照旧按 JSON 断言）。
fn match_page_payload(
    s: &Stores,
    q: &validate::MatchPageQuery,
    include_archived: bool,
    mask: Option<&str>,
) -> serde_json::Value {
    wire(&super::match_page_payload(s, q, include_archived, mask))
}

/// `get-archive-summary` 的线上形状。
fn archive_summary_payload(s: &Stores) -> serde_json::Value {
    wire(&super::archive_summary_payload(s))
}

/// `restore-data` 落盘那一半的线上形状。
fn restore_staged(dir: &std::path::Path, user_data: &std::path::Path) -> serde_json::Value {
    wire(&restore_backup_blocking(dir, user_data))
}

/// 既有恢复/回滚用例先预览再确认，两步均走生产实现。
fn restore_backup_blocking(dir: &std::path::Path, user_data: &std::path::Path) -> RestoreDataReply {
    match super::prepare_restore_blocking(dir, user_data) {
        Ok(prepared) => super::confirm_restore_blocking(prepared),
        Err(reply) => *reply,
    }
}

fn record(ts: i64, result: &str, opp: &str) -> serde_json::Value {
    json!({
        "ts": ts,
        "result": result,
        "gameType": "GT_RANKED",
        "myClass": "MAGE",
        "oppClass": "DRUID",
        "oppName": opp,
        "formatType": "FT_STANDARD",
        "sourceKey": format!("test:{ts}"),
    })
}

fn seeded(dir: &std::path::Path) -> std::sync::Arc<Stores> {
    let s = test_stores(dir);
    assert!(
        s.on_match(&record(1_700_000_000_000, "WON", "Alice#1"), false)
            .appended
    );
    assert!(
        s.on_match(&record(1_700_000_060_000, "LOST", "Bob#2"), false)
            .appended
    );
    s
}

/// 分页形状：`{ total, records[recordKey], archived }`；`archived` 只在不含归档时出现。
#[test]
fn match_page_shape_matches_ts() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = seeded(dir.path());
    let q = validate::parse_match_page_query(None);
    let page = match_page_payload(&s, &q, false, None);
    assert_eq!(page["total"], json!(2));
    let rows = page["records"].as_array().expect("records");
    assert_eq!(rows.len(), 2);
    assert!(rows[0]["recordKey"].as_str().is_some_and(|k| !k.is_empty()));
    assert!(page.get("archived").is_some(), "不含归档时必须给归档局数");

    let all = match_page_payload(
        &s,
        &validate::parse_match_page_query(Some(&json!({ "includeArchived": true }))),
        true,
        None,
    );
    assert!(all.get("archived").is_none(), "含归档时不下发 archived");
}

/// 「含归档」时归档行带 `archived: true`（活动集的行、不含归档的分页都不带）；
/// 导入对手卡组 / 导出回放共用的按键查找能取到归档行（旧实现只查活动集，必回 notFound）。
#[test]
fn archived_rows_are_flagged_and_still_resolvable() {
    let dir = tempfile::tempdir().expect("临时目录");
    let old = hm_data::matches::sanitize_match_record(&record(1_600_000_000_000, "WON", "Old#1"))
        .expect("清洗");
    hm_data::matches::append_match_archive(
        &hm_data::matches::match_archive_path(&dir.path().join("matches.json")),
        &[old],
    )
    .expect("归档");
    let s = seeded(dir.path());
    let all = match_page_payload(
        &s,
        &validate::parse_match_page_query(Some(&json!({ "includeArchived": true }))),
        true,
        None,
    );
    let rows = all["records"].as_array().expect("records");
    assert_eq!(rows.len(), 3, "{all}");
    let archived: Vec<&serde_json::Value> = rows
        .iter()
        .filter(|r| r["archived"] == json!(true))
        .collect();
    assert_eq!(archived.len(), 1, "只有归档那一行带标记：{all}");
    assert_eq!(archived[0]["oppName"], json!("Old#1"));
    let key = archived[0]["recordKey"]
        .as_str()
        .expect("recordKey")
        .to_string();
    assert_eq!(
        find_match_record(&s, &key).map(|r| r.opp_name),
        Some(Some("Old#1".to_string())),
        "归档行按键取得到"
    );
    assert!(!s.with_matches(|m| m.set_note(&key, "x").unwrap_or(false)));

    let active = match_page_payload(&s, &validate::parse_match_page_query(None), false, None);
    assert!(active["records"]
        .as_array()
        .expect("records")
        .iter()
        .all(|r| r.get("archived").is_none()));
}

/// `myName` / `scenarioId` / `bgLastCombat` 照常落盘，但渲染层零读者，不随分页下发。
#[test]
fn match_page_rows_drop_unread_persisted_fields() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = test_stores(dir.path());
    let mut rec = record(1_700_000_000_000, "WON", "Alice#1");
    rec["myName"] = json!("Me#1001");
    rec["scenarioId"] = json!(2);
    rec["bgLastCombat"] = json!({
        "mine": [{ "cardId": "BG_X", "atk": 2, "health": 3 }],
        "opp": [],
    });
    assert!(s.on_match(&rec, false).appended);
    let page = match_page_payload(&s, &validate::parse_match_page_query(None), false, None);
    let row = &page["records"][0];
    for key in ["myName", "scenarioId", "bgLastCombat"] {
        assert!(row.get(key).is_none(), "{key} 不该随分页下发：{row}");
    }
    assert_eq!(row["oppName"], json!("Alice#1"), "其余字段照旧");
    let stored = s.with_matches(|m| m.list());
    assert_eq!(
        stored[0].my_name.as_deref(),
        Some("Me#1001"),
        "存储里照旧保留"
    );
    assert_eq!(stored[0].scenario_id, Some(2));
    assert!(stored[0].bg_last_combat.is_some());
}

/// 主播模式只改 `oppName`，`recordKey` 仍取自未脱敏记录。
#[test]
fn match_page_masking_keeps_record_key() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = seeded(dir.path());
    let q = validate::parse_match_page_query(None);
    let plain = match_page_payload(&s, &q, false, None);
    let masked = match_page_payload(&s, &q, false, Some("对手"));
    let plain_rows = plain["records"].as_array().expect("records");
    let masked_rows = masked["records"].as_array().expect("records");
    assert_eq!(masked_rows[0]["oppName"], json!("对手"));
    assert_ne!(plain_rows[0]["oppName"], json!("对手"));
    assert_eq!(masked_rows[0]["recordKey"], plain_rows[0]["recordKey"]);
}

/// 筛选逐字段接进 `MatchFilter`；空串 = 不筛。
#[test]
fn filter_maps_every_field() {
    let q = validate::parse_match_filter(Some(&json!({
        "gameType": "GT_RANKED",
        "myClass": "MAGE",
        "result": "WON",
        "oppName": " Alice ",
        "formatType": "FT_WILD",
        "month": "2026-09",
        "oppClass": "DRUID",
        "note": " 笔记 ",
        "coinPlay": "coin",
        "duration": "short",
        "rankTier": "diamond",
    })));
    let f = filter_of(&q);
    assert_eq!(f.game_type.as_deref(), Some("GT_RANKED"));
    assert_eq!(f.my_class.as_deref(), Some("MAGE"));
    assert_eq!(f.result.as_deref(), Some("WON"));
    assert_eq!(f.opp_name.as_deref(), Some("Alice"));
    assert_eq!(f.format_type.as_deref(), Some("FT_WILD"));
    assert_eq!(f.month.as_deref(), Some("2026-09"));
    assert_eq!(f.opp_class.as_deref(), Some("DRUID"));
    assert_eq!(f.note.as_deref(), Some("笔记"));
    assert_eq!(f.coin_play.as_deref(), Some("coin"));
    assert_eq!(f.duration.as_deref(), Some("short"));
    assert_eq!(f.rank_tier.as_deref(), Some("diamond"));
    assert!(filter_of(&validate::parse_match_filter(None)).is_empty());
    // 非字符串、白名单外、全空白一律不筛
    let junk = filter_of(&validate::parse_match_filter(Some(&json!({
        "gameType": 1, "myClass": null, "result": "won", "oppName": "   ",
        "formatType": [], "month": "2026-9", "oppClass": {}, "note": " ",
        "coinPlay": "first", "duration": "", "rankTier": "mythic",
    }))));
    assert!(junk.is_empty(), "{junk:?}");
}

/// 分页入参逐项接到存储：条数（夹紧、缺省）、偏移、排序（未知回落最新）、向前翻页游标与修订号、增量起点。
#[test]
fn match_page_query_fields_reach_the_store() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = seeded(dir.path());
    let page = |raw: serde_json::Value| {
        super::match_page_payload(
            &s,
            &validate::parse_match_page_query(Some(&raw)),
            false,
            None,
        )
    };
    let names = |p: &MatchPageReply| {
        p.records
            .iter()
            .map(|r| r.opp_name.clone().unwrap_or_default())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&page(json!({ "limit": 1 }))), ["Bob#2"]);
    assert_eq!(names(&page(json!({ "limit": 0 }))), ["Bob#2"]);
    assert_eq!(names(&page(json!({ "limit": "x" }))), ["Alice#1", "Bob#2"]);
    assert_eq!(
        names(&page(json!({ "offset": 1, "limit": 1 }))),
        ["Alice#1"]
    );
    assert_eq!(
        names(&page(json!({ "sort": "oldest", "limit": 1 }))),
        ["Alice#1"]
    );
    assert_eq!(
        names(&page(json!({ "sort": "bogus", "limit": 1 }))),
        ["Bob#2"]
    );
    let first = page(json!({ "limit": 1 }));
    let bob = first.records[0].record_key.clone();
    let older = page(json!({ "limit": 5, "before": bob, "baseRevision": first.revision }));
    assert!(!older.reset);
    assert_eq!(names(&older), ["Alice#1"]);
    let stale = page(json!({ "limit": 5, "before": bob, "baseRevision": first.revision + 1 }));
    assert!(stale.reset, "跨版本翻页同包回首页");
    assert_eq!(names(&stale), ["Alice#1", "Bob#2"]);
    assert!(
        s.on_match(&record(1_700_000_120_000, "WON", "Cat#3"), false)
            .appended
    );
    let delta = page(json!({ "limit": 1, "sinceRevision": first.revision, "oldestKey": bob }));
    assert!(!delta.reset);
    assert_eq!(names(&delta), ["Cat#3"]);
}

/// 筛选真的作用到分页上。
#[test]
fn match_page_applies_filter() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = seeded(dir.path());
    let q = validate::parse_match_page_query(Some(&json!({ "result": "WON" })));
    let page = match_page_payload(&s, &q, false, None);
    assert_eq!(page["total"], json!(1));
}

#[test]
fn archive_summary_is_bare_total_and_months() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = seeded(dir.path());
    let out = archive_summary_payload(&s);
    assert_eq!(out["total"], json!(0));
    assert!(out["months"].is_object());
    assert!(out.get("ok").is_none(), "这一条没有 ok 信封");
    // 没有归档时派生字段照给 0、月份范围缺省
    assert_eq!(out["nonBgTotal"], json!(0));
    assert_eq!(out["bgTotal"], json!(0));
    assert!(
        out.get("firstMonth").is_none() && out.get("lastMonth").is_none(),
        "{out}"
    );
}

/// 往归档文件里追加几局（清洗后写 JSONL，与滚动归档同一个写入口）。
fn archive(dir: &std::path::Path, rows: &[serde_json::Value]) {
    let recs: Vec<_> = rows
        .iter()
        .map(|r| hm_data::matches::sanitize_match_record(r).expect("清洗"))
        .collect();
    hm_data::matches::append_match_archive(
        &hm_data::matches::match_archive_path(&dir.join("matches.json")),
        &recs,
    )
    .expect("归档");
}

/// 一局战棋（单人 / Duo 按 `game_type` 区分）。
fn bg_record(ts: i64, game_type: &str, place: i64) -> serde_json::Value {
    let result = if place <= 4 { "WON" } else { "LOST" };
    json!({
        "ts": ts,
        "result": result,
        "gameType": game_type,
        "bgPlace": place,
        "sourceKey": format!("bg:{ts}"),
    })
}

/// `get-archive-summary` 回
/// `ArchiveSummaryReply`——原有 `total`（含战棋）/ `months`（只算非战棋，升序）不变，另给非战棋 /
/// 战棋局数与非战棋的月份范围；只有战棋归档时 `months` 为空、范围缺省。月中 12:00 UTC 的时间戳在
/// 任何时区都落在同一个自然月。
#[test]
fn archive_summary_reply_splits_battlegrounds_and_gives_month_range() {
    const DEC: i64 = 1_765_800_000_000; // 2025-12-15T12:00:00Z
    const JAN: i64 = 1_768_478_400_000; // 2026-01-15T12:00:00Z
    const FEB: i64 = 1_771_156_800_000; // 2026-02-15T12:00:00Z
    const MIN: i64 = 60_000;

    // ① 混合归档：天梯 / 平局 / 单人战棋 / Duo 战棋，二月只有战棋
    let dir = tempfile::tempdir().expect("临时目录");
    archive(
        dir.path(),
        &[
            record(JAN, "WON", "A#1"),
            record(JAN + MIN, "LOST", "B#2"),
            record(DEC, "TIED", "C#3"),
            bg_record(JAN + 2 * MIN, "GT_BATTLEGROUNDS", 2),
            bg_record(FEB, "GT_BATTLEGROUNDS_DUO", 3),
        ],
    );
    let s = seeded(dir.path());
    let out = archive_summary_payload(&s);
    assert!(out.get("ok").is_none(), "裸回包，没有 ok 信封：{out}");
    assert_eq!(out["total"], json!(5), "total 含战棋：{out}");
    assert_eq!(out["nonBgTotal"], json!(3));
    assert_eq!(out["bgTotal"], json!(2));
    assert_eq!(
        out["months"],
        json!({
            "2025-12": { "w": 0, "l": 0, "tied": 1, "total": 1 },
            "2026-01": { "w": 1, "l": 1, "tied": 0, "total": 2 },
        }),
        "months 只算非战棋，只打了战棋的二月不出现：{out}"
    );
    let month_keys: Vec<&str> = out["months"]
        .as_object()
        .expect("months")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(month_keys, vec!["2025-12", "2026-01"], "月份升序");
    assert_eq!(out["firstMonth"], json!("2025-12"));
    assert_eq!(out["lastMonth"], json!("2026-01"));
    // 总胜率（1 胜 1 负 1 平 → 50%）、胜负平合计、按月横条新 → 旧
    assert_eq!(out["rate"], json!(50));
    assert_eq!(
        out["nonBgWl"],
        json!({ "w": 1, "l": 1, "tied": 1, "total": 3 })
    );
    let month_rows: Vec<&str> = out["monthRows"]
        .as_array()
        .expect("monthRows")
        .iter()
        .filter_map(|r| r["key"].as_str())
        .collect();
    assert_eq!(month_rows, vec!["2026-01", "2025-12"], "按月条新 → 旧");
    assert_eq!(out["monthRows"][0]["rateTone"], json!("wr-mid"));
    // 与「含归档」范围、分页回报的归档局数同口径（不含归档的分页带 archived）
    let page = match_page_payload(&s, &validate::parse_match_page_query(None), false, None);
    assert_eq!(page["archived"], out["total"]);
    // 形状由契约类型定义：能按 ArchiveSummaryReply 反序列化回来
    let typed: hm_contract::ipc::ArchiveSummaryReply =
        serde_json::from_value(out.clone()).expect("契约形状");
    assert_eq!(typed.bg_total, 2);

    // ② 只有战棋归档：months 为空、范围缺省，全部记作战棋
    let dir = tempfile::tempdir().expect("临时目录");
    archive(
        dir.path(),
        &[
            bg_record(JAN, "GT_BATTLEGROUNDS", 5),
            bg_record(FEB, "GT_BATTLEGROUNDS", 1),
        ],
    );
    let s = seeded(dir.path());
    let out = archive_summary_payload(&s);
    assert_eq!(out["total"], json!(2));
    assert_eq!(out["nonBgTotal"], json!(0));
    assert_eq!(out["bgTotal"], json!(2));
    assert_eq!(out["months"], json!({}));
    assert!(
        out.get("firstMonth").is_none() && out.get("lastMonth").is_none(),
        "索引不记战棋的月份，只有战棋时不给范围：{out}"
    );
    assert!(out.get("rate").is_none(), "没有决出局：不给胜率：{out}");
    assert_eq!(out["monthRows"], json!([]));
}

/// 备注写入与查不到的区别（裸 bool）。
#[test]
fn set_note_returns_bare_bool_semantics() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = seeded(dir.path());
    let key = s.with_matches(|m| hm_data::matches::record::match_record_key(&m.list()[0]));
    let before = s.matches_revision();
    assert!(s.with_matches(|m| m.set_note(&key, "笔记").unwrap_or(false)));
    assert!(s.matches_revision() > before, "备注与列表广播版本同源");
    assert!(!s.with_matches(|m| m.set_note("no-such-key", "x").unwrap_or(false)));
    let q = validate::parse_match_page_query(None);
    let page = match_page_payload(&s, &q, false, None);
    assert_eq!(page["records"][0]["hasNote"], json!(true));
    assert!(page["records"][0].get("note").is_none());
    assert_eq!(
        super::match_detail_payload(&s, &key)
            .expect("明细")
            .note
            .as_deref(),
        Some("笔记")
    );
}

/// CSV 导出走全量（不脱敏），且带 BOM。
#[test]
fn csv_export_includes_every_record() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = seeded(dir.path());
    let csv = s.with_matches(|m| {
        let rows = m.all_records(false);
        hm_data::matches::csv::matches_to_csv(&rows, Default::default())
    });
    assert!(csv.starts_with('\u{feff}'), "TS 侧写 BOM");
    assert!(csv.contains("Alice#1"), "导出不做主播模式脱敏");
    assert_eq!(csv.lines().count(), 3, "表头 + 两条");
}

/// 导出正文锁外拼装——含归档时归档行在前（去重）、筛选与脱敏照旧；
/// 与直接读取 all_records 的参照计算逐字节一致。
#[test]
fn csv_text_with_archive_matches_the_locked_path() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = seeded(dir.path());
    let mut archived =
        hm_data::matches::record::sanitize_match_record(&record(1_600_000_000_000, "WON", "Old#9"))
            .expect("清洗");
    archived.rank = Some(hm_contract::types::RankMedal {
        legend: Some(123),
        ..Default::default()
    });
    hm_data::matches::archive::append_match_archive(
        &hm_data::matches::archive::match_archive_path(&dir.path().join("matches.json")),
        &[archived],
    )
    .expect("归档");
    let locked = s.with_matches(|m| {
        hm_data::matches::csv::matches_to_csv(&m.all_records(true), Default::default())
    });
    let text = super::matches_csv_text(&s, None, true, None);
    assert_eq!(text, locked);
    assert_eq!(text.lines().count(), 4, "表头 + 归档 1 + 活动集 2");
    assert!(text.contains("Old#9"));
    let active_only = super::matches_csv_text(&s, None, false, None);
    assert_eq!(active_only.lines().count(), 3);
    let masked = super::matches_csv_text(&s, None, true, Some("对手"));
    assert!(
        !masked.contains("Alice#1") && !masked.contains("Old#9"),
        "脱敏覆盖归档行"
    );
    let won = hm_data::matches::filter::MatchFilter {
        result: Some("WON".to_string()),
        ..hm_data::matches::filter::MatchFilter::default()
    };
    let filtered = super::matches_csv_text(&s, Some(&won), true, None);
    assert_eq!(
        filtered.lines().count(),
        3,
        "表头 + 两局胜（归档 1 + 活动集 1）"
    );
    let ranked = filter_of(&validate::parse_match_filter(Some(
        &json!({ "rankTier": "legend" }),
    )));
    let filtered = super::matches_csv_text(&s, Some(&ranked), true, None);
    assert_eq!(filtered.lines().count(), 2);
    assert!(filtered.contains("Old#9"));
    assert_eq!(
        super::matches_csv_text(&s, Some(&ranked), false, None)
            .lines()
            .count(),
        1
    );
}

/// CSV 不导出出牌，但两局只在出牌上不同仍是不同旧记录；先去重 / 排序 / 筛选，最后脱敏。
#[test]
fn csv_legacy_identity_survives_projection_and_masking() {
    use hm_data::matches::{archive::append_match_archive, record::sanitize_match_record};
    let dir = tempfile::tempdir().expect("临时目录");
    let s = seeded(dir.path());
    let mut raw = record(1_600_000_000_000, "WON", "Legacy#9");
    raw.as_object_mut().unwrap().remove("sourceKey");
    raw["myPlayed"] = json!([{ "cardId": "A", "name": "甲", "count": 1 }]);
    raw["note"] = json!("旧备注");
    let first = sanitize_match_record(&raw).expect("旧记录 A");
    raw["myPlayed"][0]["cardId"] = json!("B");
    raw["note"] = json!("保留,\"乙\"");
    let second = sanitize_match_record(&raw).expect("旧记录 B");
    let mut latest = first.clone();
    latest.note = Some("保留 =SUM(A1)".to_string());
    let archive = hm_data::matches::archive::match_archive_path(&dir.path().join("matches.json"));
    append_match_archive(&archive, &[first, second, latest]).expect("归档");
    let filter = hm_data::matches::filter::MatchFilter {
        opp_name: Some("Legacy#9".to_string()),
        note: Some("保留".to_string()),
        ..Default::default()
    };
    let mut full = s.with_matches(|m| m.all_records(true));
    full.retain(|r| hm_data::matches::filter::matches_filter(r, Some(&filter), Default::default()));
    assert_eq!(full.len(), 2, "出牌不同的两局都要保留，同键只取最后版本");
    hm_domain::streamer::mask_match_opponent_names(&mut full, "对手");
    let expected = hm_data::matches::csv::matches_to_csv(&full, Default::default());
    let actual = super::matches_csv_text(&s, Some(&filter), true, Some("对手"));
    assert_eq!(actual, expected, "排序、转义和脱敏保持逐字节一致");
    assert_eq!(actual.lines().count(), 3);
    assert!(!actual.contains("Legacy#9") && !actual.contains("旧备注"));
    assert!(actual.contains("保留 =SUM(A1)") && actual.contains("保留,\"\"乙\"\""));
    assert_eq!(
        super::matches_csv_text(&s, Some(&filter), false, Some("对手"))
            .lines()
            .count(),
        1,
        "不含归档时只有表头"
    );
}

/// 清除战绩：先备份、后清空，journal 不残留，版本号抬起。
#[test]
fn clear_matches_backs_up_then_clears() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = seeded(dir.path());
    let before = s.matches_revision();
    let out = s.clear_matches();
    assert!(out.ok, "应当成功：{out:?}");
    assert_eq!(out.cleared, 2);
    assert!(out.backup_path.is_some(), "清除前必须留一份备份");
    assert_eq!(s.with_matches(|m| m.len()), 0);
    assert!(s.matches_revision() > before);
    assert!(
        !dir.path().join("matches.clear-journal.json").exists(),
        "事务日志成功后必须删掉，否则下次启动会回滚"
    );
}

/// 每次清除只留一份用户可见备份（标准包，按 keep=3 修剪）——不再在 userData 根目录
/// 另写 `matches.pre-clear-<ts>.json(.wal)`（旧实现每次都写、永不修剪）；结果里的「备份」路径
/// 就是「撤销」要恢复的那个包。
#[test]
fn repeated_clears_leave_no_legacy_root_copies() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = seeded(dir.path());
    for i in 0..5_i64 {
        if i > 0 {
            // 备份包目录名到毫秒：错开一点，免得同名
            std::thread::sleep(std::time::Duration::from_millis(5));
            assert!(
                s.on_match(&record(1_700_000_120_000 + i, "WON", "Carol#3"), false)
                    .appended
            );
        }
        let out = s.clear_matches();
        assert!(out.ok, "{out:?}");
        assert_eq!(
            out.backup_path, out.undo_backup,
            "界面「备份」与「撤销」必须是同一份"
        );
        assert_eq!(out.backups.as_ref().map(Vec::len), Some(1), "{out:?}");
    }
    let legacy: Vec<String> = std::fs::read_dir(dir.path())
        .expect("readdir")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|name| name.starts_with("matches.pre-clear-"))
        .collect();
    assert!(legacy.is_empty(), "根目录不该再有旧式副本：{legacy:?}");
    let packages = hm_data::fs::backup::discover_backup_dirs(dir.path())
        .into_iter()
        .filter(|d| d.to_string_lossy().ends_with("-pre-clear"))
        .count();
    assert_eq!(packages, hm_data::fs::backup::PRE_CLEAR_BACKUP_KEEP);
}

/// 清除前另写一份标准备份包，「从备份恢复」认得出、能一键撤销——
/// 旧实现只写 userData 根下的改名文件，恢复入口认不出，撤销只能手工改名。
#[test]
fn clear_matches_writes_a_restorable_pre_clear_backup_and_undo_restores_it() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = seeded(dir.path());
    let out = s.clear_matches();
    assert!(out.ok, "{out:?}");
    let undo = out.undo_backup.clone().expect("带撤销用的备份包");
    assert_eq!(
        hm_data::fs::backup::latest_pre_clear_backup(dir.path()).as_deref(),
        Some(undo.as_path()),
        "「从备份恢复」认得出"
    );
    assert!(undo.join("manifest.json").is_file());
    assert_eq!(s.with_matches(|m| m.len()), 0);
    s.shutdown();
    // 撤销 = 两段式恢复这个备份包：暂存 → 下次启动换入 → 两局回来
    let staged = restore_staged(&undo, dir.path());
    assert_eq!(staged["ok"], json!(true), "{staged}");
    drop(s);
    hm_data::fs::restore::apply_pending_restore(dir.path()).expect("换入");
    let reopened = test_stores(dir.path());
    assert_eq!(
        reopened.with_matches(|m| m.len()),
        2,
        "撤销后清除前的两局回来"
    );
}

/// 用户裁决（ROADMAP D7）：清除全部战绩时竞技场轮次的胜负固化快照（`ArenaRun.tally`）一并清零——
/// 轮次行（走增量缓存，指纹含 tally）立刻变 0-0；撤销清除（换回清除前备份包，包里带 arena.json）
/// 一并恢复原值。
#[test]
fn clearing_matches_zeroes_arena_run_tallies_and_undo_restores_them() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = seeded(dir.path());
    let tally = hm_contract::types::ArenaRunTally {
        normal_wins: 3,
        normal_losses: 1,
        underground_wins: 0,
        underground_losses: 0,
    };
    s.with_arena(|a| {
        a.begin_run(Some("draft:1"), Some(1_699_990_000_000), false);
        let id = a.current().map(|r| r.id.clone()).expect("轮次");
        assert!(a.set_run_tally(&id, tally.clone()));
    });
    s.bump_arena_revision();
    let wl = |s: &std::sync::Arc<Stores>| {
        let view = s.arena_runs_view(false);
        assert_eq!(view.rows.len(), 1);
        (view.rows[0].wins, view.rows[0].losses)
    };
    // 首次构建把行放进增量缓存；天梯两局不归这一轮，胜负全来自固化快照
    assert_eq!(wl(&s), (3, 1), "前提：固化快照 3-1");
    let out = s.clear_matches();
    assert!(out.ok, "{out:?}");
    assert!(
        s.with_arena(|a| a.list().iter().all(|r| r.tally.is_none())),
        "清除战绩时轮次胜负快照一并清零"
    );
    assert_eq!(wl(&s), (0, 0), "轮次行（缓存重建）随之 0-0");
    let undo = out.undo_backup.clone().expect("带撤销用的备份包");
    assert!(
        undo.join("arena.json").is_file(),
        "清除前备份包带着竞技场轮次档"
    );
    s.shutdown();
    let staged = restore_staged(&undo, dir.path());
    assert_eq!(staged["ok"], json!(true), "{staged}");
    drop(s);
    hm_data::fs::restore::apply_pending_restore(dir.path()).expect("换入");
    let reopened = test_stores(dir.path());
    assert_eq!(reopened.with_matches(|m| m.len()), 2, "战绩回来");
    assert_eq!(
        reopened.with_arena(|a| a.list().first().and_then(|r| r.tally.clone())),
        Some(tally),
        "撤销清除时轮次胜负快照一并恢复"
    );
    assert_eq!(wl(&reopened), (3, 1));
}

#[test]
fn png_size_reads_ihdr_and_rejects_garbage() {
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    png.extend_from_slice(&13u32.to_be_bytes());
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&800u32.to_be_bytes());
    png.extend_from_slice(&600u32.to_be_bytes());
    png.extend_from_slice(&[0u8; 9]);
    assert_eq!(png_size(&png), Some((800.0, 600.0)));
    assert_eq!(png_size(b"not a png at all, really not one here"), None);
}

#[test]
fn base64_roundtrip_and_reject() {
    assert_eq!(decode_base64("aGVsbG8=").as_deref(), Some(&b"hello"[..]));
    assert!(decode_base64("!!!!").is_none());
}

#[test]
fn share_png_data_url_reaches_save_with_exact_image_bytes() {
    use base64::Engine as _;
    let expected = include_bytes!("../../icons/32x32.png");
    let data_url = json!(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(expected)
    ));
    let validated = validate::parse_share_image_data_url(Some(&data_url)).expect("PNG URL");
    let decoded = decode_share_png(&validated).expect("合法分享图必须能进入保存窗口");
    assert_eq!(decoded, expected);
    let image = tauri::image::Image::from_bytes(&decoded).expect("剪贴板可解码");
    assert_eq!((image.width(), image.height()), (32, 32));
}

#[test]
fn share_png_rejects_invalid_payload_and_oversized_dimensions_before_save() {
    use base64::Engine as _;
    for invalid in [
        "",
        "data:image/jpeg;base64,AAAA",
        "data:image/png;base64,!!!!",
        "data:image/png;base64,aGVsbG8=",
    ] {
        assert!(decode_share_png(invalid).is_none(), "{invalid}");
    }
    let mut png = include_bytes!("../../icons/32x32.png").to_vec();
    for (width, height) in [(0u32, 32u32), (9000, 32), (8000, 8000)] {
        png[16..20].copy_from_slice(&width.to_be_bytes());
        png[20..24].copy_from_slice(&height.to_be_bytes());
        let data_url = format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&png)
        );
        assert!(decode_share_png(&data_url).is_none(), "{width}×{height}");
    }
}

/// 备份：白名单文件进包 + manifest 带逐文件摘要，且是原子发布（暂存目录不留）。
#[test]
fn backup_writes_manifest_and_publishes_atomically() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = seeded(dir.path());
    s.shutdown();
    let out_dir = tempfile::tempdir().expect("目标目录");
    let out = run_backup(out_dir.path(), dir.path(), "9.9.9");
    assert_eq!(out["ok"], json!(true), "备份应当成功：{out}");
    let copied: Vec<&str> = out["copied"]
        .as_array()
        .expect("copied")
        .iter()
        .filter_map(serde_json::Value::as_str)
        .collect();
    // 两条战绩还没触发快照压缩，盘上只有 WAL——备份必须把它带上，
    // 否则「备份后恢复」会丢掉尚未进快照的那几局。
    assert!(
        copied.contains(&"matches.json.wal") || copied.contains(&"matches.json"),
        "战绩文件必须进备份包：{copied:?}"
    );
    // 只搬白名单：目录里别的文件（如 cards/ 缓存）一律不进包
    for name in &copied {
        assert!(
            hm_data::fs::backup::BACKUP_USER_DATA_FILES.contains(name)
                || name.starts_with("skins/")
                || name.starts_with("replays/"),
            "{name} 不在备份白名单里"
        );
    }
    let dest = std::path::PathBuf::from(out["path"].as_str().expect("path"));
    let manifest: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(dest.join("manifest.json")).expect("manifest"),
    )
    .expect("manifest json");
    assert_eq!(manifest["format"], json!(2));
    assert_eq!(manifest["version"], json!("9.9.9"));
    assert!(manifest["entries"]
        .as_array()
        .is_some_and(|e| !e.is_empty()));
    // 暂存目录不得残留
    let leftovers: Vec<String> = std::fs::read_dir(out_dir.path())
        .expect("readdir")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with(".hearthmate-backup-"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "暂存目录应当已 rename 走：{leftovers:?}"
    );
}

/// 完整战绩文件组复制后再写入 50 局触发 compact，备份仍精确对应捕获时的 150 局。
/// 这里的宿主回调已在整个文件组之后；归档锁外复制中的交错由 MatchService 回归覆盖。
#[test]
fn backup_group_excludes_writes_after_its_capture() {
    use hm_data::matches::store::{MatchStore, MatchStoreOptions};
    let dir = tempfile::tempdir().expect("临时目录");
    let s = test_stores(dir.path());
    for i in 0..150 {
        assert!(
            s.on_match(&record(1_700_000_000_000 + i * 60_000, "WON", "A"), false)
                .appended
        );
    }
    let staging = tempfile::tempdir().expect("暂存");
    let mut wrote = false;
    let copied = s
        .backup_copy_into(staging.path(), &mut |name| {
            if name != "matches.json" || wrote {
                return;
            }
            wrote = true;
            for i in 150..200 {
                assert!(
                    s.on_match(&record(1_700_000_000_000 + i * 60_000, "WON", "A"), false)
                        .appended
                );
            }
        })
        .expect("复制");
    assert!(wrote, "已在文件组复制后落库");
    assert!(copied.contains(&"matches.json".to_string()), "{copied:?}");
    let restored = MatchStore::open(
        &staging.path().join("matches.json"),
        MatchStoreOptions::default(),
    );
    assert_eq!(
        restored.list().iter().map(|r| r.ts).collect::<Vec<_>>(),
        (0..150)
            .map(|i| 1_700_000_000_000 + i * 60_000)
            .collect::<Vec<_>>(),
        "备份必须精确包含捕获时的 150 局"
    );
    assert_eq!(s.with_matches(|m| m.len()), 200, "备份之后那 50 局照常落库");
}

/// 备份前冲刷口径——重试队列 spill 写不出时必须回 `write`，
/// 否则正在重试的战绩不进备份包，界面却显示成功。
#[test]
fn backup_fails_when_pending_spill_cannot_be_written() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = seeded(dir.path());
    // pending-matches.json 被一个同名目录占住：spill 必失败
    std::fs::create_dir(dir.path().join("pending-matches.json")).expect("占位目录");
    let out_dir = tempfile::tempdir().expect("目标目录");
    let out = super::backup_stores_into(&s, out_dir.path(), "9.9.9");
    assert_eq!(out["ok"], json!(false), "{out}");
    assert_eq!(out["error"], json!("write"));
    let published: Vec<_> = std::fs::read_dir(out_dir.path())
        .expect("readdir")
        .flatten()
        .collect();
    assert!(published.is_empty(), "失败不得留下备份包 / 暂存目录");
}

/// 新复制路径与旧的整表复制产物一致（白名单顺序、目录树、manifest）。
#[test]
fn backup_stores_into_publishes_whitelisted_files_in_order() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = seeded(dir.path());
    std::fs::write(dir.path().join("settings.json"), "{}").expect("写设置");
    std::fs::write(dir.path().join("decks.json"), "[]").expect("写卡组库");
    let out_dir = tempfile::tempdir().expect("目标目录");
    let out = super::backup_stores_into(&s, out_dir.path(), "9.9.9");
    assert_eq!(out["ok"], json!(true), "{out}");
    let copied: Vec<&str> = out["copied"]
        .as_array()
        .expect("copied")
        .iter()
        .filter_map(serde_json::Value::as_str)
        .collect();
    let order: Vec<usize> = copied
        .iter()
        .map(|n| {
            hm_data::fs::backup::BACKUP_USER_DATA_FILES
                .iter()
                .position(|w| w == n)
                .expect("白名单内")
        })
        .collect();
    let mut sorted = order.clone();
    sorted.sort_unstable();
    assert_eq!(order, sorted, "manifest 按白名单顺序：{copied:?}");
    assert!(copied.contains(&"settings.json") && copied.contains(&"decks.json"));
}

/// 恢复：只搬白名单；没有清单的目录是 `invalid`，空 userData 的备份回 `empty`。原先打的是只在测试里用的
/// `backup::restore_user_data_files` 副本（拿掉生产 `stage_restore` 的白名单它照样绿）；
/// 改打生产入口 `restore_backup_blocking`（→ `stage_restore`）→ `apply_pending_restore`。
#[test]
fn restore_copies_whitelisted_files_only() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = seeded(dir.path());
    s.shutdown();
    let backup = tempfile::tempdir().expect("备份目录");
    let out = run_backup(backup.path(), dir.path(), "9.9.9");
    let src = std::path::PathBuf::from(out["path"].as_str().expect("path"));
    std::fs::write(src.join("not-in-whitelist.json"), "{}").expect("写干扰文件");
    let target = tempfile::tempdir().expect("恢复目标");
    let staged = restore_staged(&src, target.path());
    assert_eq!(staged["ok"], json!(true), "{staged}");
    let restored: Vec<String> =
        serde_json::from_value(staged["restored"].clone()).expect("restored 是文件名列表");
    assert!(
        restored
            .iter()
            .any(|n| n == "matches.json.wal" || n == "matches.json"),
        "战绩文件必须被搬回：{restored:?}"
    );
    assert!(
        !restored.iter().any(|n| n == "not-in-whitelist.json"),
        "白名单外的文件不暂存：{restored:?}"
    );
    assert!(matches!(
        hm_data::fs::restore::apply_pending_restore(target.path()).expect("换入"),
        hm_data::fs::restore::RestoreOutcome::Applied { .. }
    ));
    assert!(!target.path().join("not-in-whitelist.json").exists());
    let empty = tempfile::tempdir().expect("空目录");
    let none = restore_staged(empty.path(), target.path());
    assert_eq!(
        none,
        json!({ "ok": false, "error": "invalid", "reason": { "key": "restore.defect.manifest" } }),
        "没有清单的目录 → error:'invalid'"
    );
    let blank = tempfile::tempdir().expect("空 userData");
    let blank_out = tempfile::tempdir().expect("空备份");
    let published = run_backup(blank_out.path(), blank.path(), "9.9.9");
    let blank_pkg = std::path::PathBuf::from(published["path"].as_str().expect("path"));
    assert_eq!(
        restore_staged(&blank_pkg, target.path()),
        json!({ "ok": false, "error": "empty" }),
        "空 userData 的备份 → error:'empty'"
    );
}

#[test]
fn restore_confirmation_counts_recoverable_files_separately_from_legacy_pending() {
    for with_arena in [false, true] {
        let root = tempfile::tempdir().expect("临时目录");
        let src = root.path().join("src");
        std::fs::create_dir(&src).expect("备份源");
        std::fs::write(
            src.join("pending-matches.json"),
            r#"{"v":1,"pending":[],"failed":[],"catchupClearedThrough":100}"#,
        )
        .expect("旧待重投队列");
        if with_arena {
            std::fs::write(src.join("arena.json"), r#"{"runs":[]}"#).expect("竞技场记录");
        }
        let published = run_backup(&root.path().join("backup"), &src, "9.9.9");
        let package = std::path::Path::new(published["path"].as_str().expect("path"));
        let target = root.path().join("userData");
        std::fs::create_dir(&target).expect("恢复目标");
        let reply = restore_staged(package, &target);
        let restored = if with_arena {
            json!(["arena.json"])
        } else {
            json!([])
        };
        assert_eq!(
            reply,
            json!({
                "ok": true, "restored": restored, "restarting": true, "legacyPendingSetAside": true
            })
        );
    }
}

/// 战棋记录的 `bgLastCombat`（最后一战双方阵容）不随分页下发，它唯一的出口是
/// 单局「导出回放」——按键取整条记录（`find_match_record`，活动集 / 归档都取完整行），导出件的
/// `record.bgLastCombat` 就是外部模拟器要粘的盘面。锁住「分页不带、整条记录带」：谁把整条记录也
/// 轻量化，这个每局都写的字段就彻底无人可读了。
#[test]
fn bg_last_combat_reaches_the_replay_export_but_not_the_page() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = test_stores(dir.path());
    let mut rec = record(1_700_000_000_000, "WON", "Carol#3");
    rec["gameType"] = json!("GT_BATTLEGROUNDS");
    rec["bgPlace"] = json!(1);
    rec["bgLastCombat"] = json!({
        "mine": [{ "cardId": "BG_TEST_1", "atk": 3, "health": 4 }],
        "opp": [{ "cardId": "BG_TEST_2", "atk": 2, "health": 2 }],
        "myHero": "TB_BaconShop_HERO_01",
    });
    assert!(s.on_match(&rec, false).appended);
    let q = validate::parse_match_page_query(None);
    let page = match_page_payload(&s, &q, false, None);
    let row = &page["records"][0];
    assert!(row.get("bgLastCombat").is_none(), "分页不下发盘面：{row}");
    let key = row["recordKey"].as_str().expect("recordKey").to_string();
    let full = find_match_record(&s, &key).expect("按键取整条记录");
    let board = full
        .bg_last_combat
        .expect("导出回放取的整条记录带最后一战阵容");
    assert_eq!((board.mine.len(), board.opp.len()), (1, 1));
    assert_eq!(board.my_hero.as_deref(), Some("TB_BaconShop_HERO_01"));
}

/// 恢复只暂存 + 写标记，**不动** userData——内存里的旧 store 在重启前的任何回写
/// （退出 flush / 设置变更 / 下一局落库）都写不到恢复结果上；下次启动 store 打开前才换入。
#[test]
fn restore_stages_and_swaps_in_before_stores_open() {
    let root = tempfile::tempdir().expect("临时目录");
    let ud = root.path().join("userData");
    let src = root.path().join("src");
    std::fs::create_dir_all(&ud).expect("mkdir");
    std::fs::create_dir_all(&src).expect("mkdir");
    std::fs::write(src.join("arena.json"), "{\"runs\":[],\"restored\":true}").expect("写备份源");
    let published = run_backup(&root.path().join("backup"), &src, "9.9.9");
    let bk = std::path::PathBuf::from(published["path"].as_str().expect("path"));
    std::fs::write(ud.join("arena.json"), "{\"current\":true}").expect("写当前");
    let out = restore_staged(&bk, &ud);
    assert_eq!(out["ok"], json!(true), "{out}");
    assert_eq!(out["restored"], json!(["arena.json"]));
    assert_eq!(
        std::fs::read_to_string(ud.join("arena.json")).expect("读"),
        "{\"current\":true}",
        "重启前 userData 不得被改写"
    );
    assert_eq!(out["restarting"], json!(true), "成功后要自动重启");
    // 下次启动：Stores::open 之前换入
    assert!(matches!(
        hm_data::fs::restore::apply_pending_restore(&ud).expect("换入"),
        hm_data::fs::restore::RestoreOutcome::Applied { .. }
    ));
    assert_eq!(
        std::fs::read_to_string(ud.join("arena.json")).expect("读"),
        "{\"runs\":[],\"restored\":true}"
    );
    // 没有清单的目录：不暂存、不重启
    let empty = root.path().join("empty");
    std::fs::create_dir_all(&empty).expect("mkdir");
    let out = restore_staged(&empty, &ud);
    assert_eq!(
        out,
        json!({ "ok": false, "error": "invalid", "reason": { "key": "restore.defect.manifest" } })
    );
}

/// 用户裁定 2026-11-07：确认恢复后的重启排期——toast 时长内不发起（回复先回渲染层），
/// 到点经注入的重启入口发起**一次**，原因串 `restore-data`（`[shutdown] 发起整应用重启（restore-data）`）。
/// 生产接的是 `restart_guard::request_restart`（先起看门狗）：MockRuntime 的 `request_exit` 未实现、看门狗
/// 也不能在测试进程里起（到点会拉起新进程并结束本进程），所以这里只能接记录型替身；那一行胶水见
/// `restore_data` 末尾的注释。
#[test]
fn restore_confirm_schedules_one_restart_with_the_restore_reason_after_the_toast_delay() {
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::time::{Duration, Instant};
    let (tx, rx) = mpsc::channel();
    let delay = Duration::from_millis(300);
    let started = Instant::now();
    super::schedule_restore_restart(delay, move |reason| {
        tx.send((reason.to_string(), started.elapsed()))
            .expect("用例还在等");
    });
    assert_eq!(
        rx.recv_timeout(Duration::from_millis(100)),
        Err(RecvTimeoutError::Timeout),
        "toast 时长内不得发起重启（回复要先回到渲染层）"
    );
    let (reason, at) = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("到点要发起重启");
    assert_eq!(reason, "restore-data", "原因串是看门狗日志里认的那一个");
    assert!(at >= delay, "提前发起：{at:?} < {delay:?}");
    // 替身随任务结束被丢弃（Disconnected）；万一丢弃得晚就是 Timeout——两者都是「没有第二次」
    assert!(
        rx.recv_timeout(Duration::from_millis(200)).is_err(),
        "只发起一次"
    );
}

/// 旧调用也只进入预览，确认消费已选中的 pre-clear 副本，不重新取最新包。
#[test]
fn undo_clear_restore_waits_for_confirmation_of_the_selected_package() {
    use super::{begin_restore, RestoreDataAction, RestoreState};
    let opts = validate::parse_restore_opts(Some(&json!({"preClear": true}))).expect("旧调用");
    assert_eq!(opts.action, RestoreDataAction::Preview);
    assert!(opts.pre_clear);
    assert_eq!(
        validate::parse_restore_opts(None).expect("缺省").action,
        RestoreDataAction::Preview
    );
    assert!(validate::parse_restore_opts(Some(&json!({"action":"unknown"}))).is_none());
    let mut state = RestoreState::Idle;
    assert_eq!(
        begin_restore(&mut state, RestoreDataAction::Confirm).expect_err("尚未选择"),
        IpcErrorCode::NotPrepared
    );
    assert!(begin_restore(&mut state, opts.action)
        .expect("开始预览")
        .is_none());
    assert_eq!(
        begin_restore(&mut state, opts.action).expect_err("预览单飞"),
        IpcErrorCode::Busy
    );
    let root = tempfile::tempdir().expect("目录");
    let ud = root.path();
    let publish = |stamp: &str, ms: i64, selected: i64| {
        use hm_data::fs::backup::*;
        std::fs::write(
            ud.join("arena.json"),
            format!(r#"{{"runs":[],"selected":{selected}}}"#),
        )
        .expect("当前轮次");
        publish_backup(
            &backups_dir(ud),
            ud,
            "0.9.0",
            stamp,
            ms,
            PRE_CLEAR_BACKUP_SUFFIX,
            &[],
            |staging| backup_copy_user_data_files(&["arena.json"], ud, staging),
        )
        .expect("发布清除前备份")
        .0
    };
    let first = publish("2026-10-01T00:00:00.000Z", 1, 1);
    let selected = hm_data::fs::backup::latest_pre_clear_backup(ud).expect("最新清除包");
    let prepared = super::prepare_restore_blocking(&selected, ud).expect("校验");
    assert!(!ud.join(hm_data::fs::restore::RESTORE_MARKER_FILE).exists());
    state = RestoreState::Ready(Box::new(prepared));
    let resumed = begin_restore(&mut state, RestoreDataAction::Preview)
        .expect("重载后续接")
        .expect("原副本");
    assert_eq!(
        resumed.preview().source_name,
        first.file_name().expect("包名").to_string_lossy()
    );
    assert!(
        !ud.join(hm_data::fs::restore::RESTORE_MARKER_FILE).exists(),
        "续接仍不排期"
    );
    state = RestoreState::Ready(resumed);
    let newer = publish("2026-10-02T00:00:00.000Z", 2, 2);
    assert_eq!(
        hm_data::fs::backup::latest_pre_clear_backup(ud),
        Some(newer)
    );
    let prepared = begin_restore(&mut state, RestoreDataAction::Confirm)
        .expect("确认")
        .expect("有副本");
    assert_eq!(
        begin_restore(&mut state, RestoreDataAction::Confirm).expect_err("不能重复排期"),
        IpcErrorCode::Busy
    );
    assert!(super::confirm_restore_blocking(*prepared).ok);
    hm_data::fs::restore::apply_pending_restore(ud).expect("重启换入");
    assert_eq!(
        std::fs::read_to_string(ud.join("arena.json")).expect("读取"),
        r#"{"runs":[],"selected":1}"#
    );
}

/* ─────────── 回包类型化后的线上形状对拍 ─────────── */

/// `get-match-page` / `get-match-summary` / `get-archive-summary`：回包 `IpcReply<契约类型>` 的 `Data` 与契约类型
/// 本体同字节（原命令就是 `to_value(契约类型)`），读回再写出不变。
#[test]
fn match_readers_reply_with_the_contract_types_unchanged() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = seeded(dir.path());
    let page = super::match_page_payload(&s, &validate::parse_match_page_query(None), false, None);
    let text = wire_text(&page);
    let reply = IpcReply::Data(page);
    assert_eq!(wire_text(&reply), text);
    let back: IpcReply<MatchPageReply> = serde_json::from_str(&text).expect("读回");
    assert_eq!(back, reply);
    assert_eq!(
        keys(&wire(&reply)),
        [
            "total",
            "records",
            "revision",
            "reset",
            "removedKeys",
            "archived"
        ]
    );

    let summary = s.with_matches(|m| m.summary(None, false));
    let legacy = wire_text(&wire(&summary));
    let reply = IpcReply::Data(summary);
    assert_eq!(wire_text(&reply), legacy, "与原 to_value(summary) 同字节");
    let back: IpcReply<hm_contract::types::MatchSummary> =
        serde_json::from_str(&legacy).expect("读回");
    assert_eq!(back, reply);

    let archive = super::archive_summary_payload(&s);
    let text = wire_text(&archive);
    let reply = IpcReply::Data(archive);
    assert_eq!(wire_text(&reply), text);
    let back: IpcReply<ArchiveSummaryReply> = serde_json::from_str(&text).expect("读回");
    assert_eq!(back, reply);
    let failed: IpcReply<ArchiveSummaryReply> =
        serde_json::from_str(r#"{"ok":false,"error":"forbidden"}"#).expect("读回");
    assert_eq!(
        failed,
        IpcReply::failed(IpcErrorCode::Forbidden),
        "越权信封不会被读成数据"
    );
}

/// 摘要为唯一口径：`get-match-summary` 回包附段位折线 / MMR 曲线 / 月度趋势 / 筛选选项
/// （与分享图数字一样恒给），只有战棋局时附战棋四格；存储层的摘要本体（金标口径）照旧不带。
/// `get-match-detail` 附单局留牌对比（只在有调度记录的那局）。
#[test]
fn match_summary_reply_and_page_rows_carry_the_host_views() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = test_stores(dir.path());
    let mut low = record(1_700_000_000_000, "WON", "Alice#1");
    low["rank"] = json!({ "league": 5, "stars": 26, "starScale": 50 });
    let mut high = record(1_700_000_060_000, "LOST", "Bob#2");
    high["rank"] = json!({ "league": 5, "stars": 46, "starScale": 50 });
    high["mulligan"] = json!({
        "initial": [
            { "cardId": "A", "name": "甲", "advice": "keep" },
            { "cardId": "B", "name": "乙" },
        ],
        "replaced": [{ "cardId": "B", "name": "乙" }],
        "final": [{ "cardId": "A", "name": "甲" }, { "cardId": "C", "name": "丙" }],
        "coin": false,
    });
    let mut bg = record(1_700_000_120_000, "WON", "Carol#3");
    bg["gameType"] = json!("GT_BATTLEGROUNDS");
    bg["bgPlace"] = json!(3);
    bg["bgRating"] = json!(6000);
    bg["bgHeroCardId"] = json!("TB_BaconShop_HERO_01_SKIN_A");
    for rec in [&low, &high, &bg] {
        assert!(s.on_match(rec, false).appended, "{rec}");
    }

    let reply = super::match_summary_payload(&s, None);
    let rank = reply.rank_series.as_ref().expect("段位折线恒给");
    let scores: Vec<i64> = rank.points.iter().map(|p| p.score).collect();
    assert_eq!(scores, [26, 46], "StarLevel 口径（IR2-C-01）：升段折线上升");
    assert_eq!(
        rank.last.as_ref().map(|l| (l.tier, l.n)),
        Some((Some(hm_contract::types::RankTier::Diamond), Some(5))),
        "末点「钻石 5」"
    );
    let mmr = reply.bg_rating_series.as_ref().expect("MMR 曲线恒给");
    assert_eq!(mmr.solo.points.len(), 1);
    assert!(mmr.duo.points.is_empty());
    assert_eq!(reply.month_trend.as_ref().map(|t| t.bars.len()), Some(1));
    assert!(reply.share_card.is_some());
    assert!(reply.bg_only_metrics.is_none(), "有构筑局：不换战棋四格");
    // 四宫格行 / 战棋统计卡 / 留牌百分比随回包附上
    assert_eq!(
        reply
            .bar_rows
            .as_ref()
            .map(|r| r.by_class.iter().map(|b| b.total).sum::<i64>()),
        Some(2),
        "四宫格只算非战棋局"
    );
    assert_eq!(
        reply
            .bg_stats
            .as_ref()
            .and_then(|b| b.solo.as_ref())
            .map(|s| (s.games, s.avg)),
        Some((1, Some(3.0))),
        "战棋统计卡：单人 1 局、场均第 3 名"
    );
    assert_eq!(
        reply
            .mulligan
            .as_ref()
            .and_then(|m| m.groups.first())
            .map(|g| (g.win_rate, g.advice_rate)),
        Some((Some(0), Some(100))),
        "留牌统计：那一局输了、建议留且留下"
    );

    // 选中一个全集里没有的职业：筛选选项照样留着它，筛完没有天梯局
    let picked = super::match_summary_payload(&s, Some(&json!({ "myClass": "PRIEST" })));
    assert_eq!(
        picked.filter_options.as_ref().map(|f| f.my_classes.clone()),
        Some(vec!["MAGE".to_string(), "PRIEST".to_string()])
    );
    assert!(picked
        .rank_series
        .as_ref()
        .is_some_and(|r| r.points.is_empty()));

    // 只看战棋：顶部换战棋四格（局数 1、最佳第 3 名）
    let bg_only =
        super::match_summary_payload(&s, Some(&json!({ "gameType": "GT_BATTLEGROUNDS" })));
    assert_eq!(
        bg_only
            .bg_only_metrics
            .as_ref()
            .map(|m| (m.duo, m.games, m.best)),
        Some((false, 1, Some(3)))
    );

    // 摘要本体（存储层缓存 / fixtures/golden/matches）不带任何派生字段
    let body = s.with_matches(|m| m.summary(None, false));
    assert!(body.share_card.is_none() && body.rank_series.is_none());
    assert!(body.bg_rating_series.is_none() && body.month_trend.is_none());
    assert!(body.filter_options.is_none() && body.bg_only_metrics.is_none());
    assert!(body.bar_rows.is_none() && body.bg_stats.is_none());
    assert_eq!(
        body.mulligan
            .as_ref()
            .and_then(|m| m.groups.first())
            .map(|g| g.win_rate),
        Some(None),
        "留牌统计本体只带计数"
    );

    let page = super::match_page_payload(&s, &validate::parse_match_page_query(None), false, None);
    let details: Vec<_> = page
        .records
        .iter()
        .map(|r| super::match_detail_payload(&s, &r.record_key).expect("按需明细"))
        .collect();
    let has_view: Vec<bool> = details.iter().map(|r| r.mulligan_view.is_some()).collect();
    assert_eq!(has_view, [false, true, false], "只有带调度记录的那局");
    let view = details[1].mulligan_view.as_ref().expect("留牌对比");
    let drawn: Vec<&str> = view.drawn.iter().map(|c| c.card_id.as_str()).collect();
    assert_eq!(drawn, ["C"]);
    assert_eq!((view.advice_agree, view.advice_n), (1, 1));
    assert!(
        wire(&page.records[0]).get("mulliganView").is_none(),
        "没有调度记录的行不写这个键"
    );
    // 战棋行带基础英雄 id（去 `_SKIN_*`），构筑行不写这个键
    let hero_ids: Vec<Option<&str>> = page
        .records
        .iter()
        .map(|r| r.bg_hero_base_id.as_deref())
        .collect();
    assert_eq!(
        hero_ids.iter().flatten().collect::<Vec<_>>(),
        [&"TB_BaconShop_HERO_01"],
        "{hero_ids:?}"
    );
    assert!(page
        .records
        .iter()
        .filter(|r| r.game_type.as_deref() != Some("GT_BATTLEGROUNDS"))
        .all(|r| wire(r).get("bgHeroBaseId").is_none()));
}

/// `set-match-note` 的裸 `bool`、`set-arena-mode` 的裸三态串（`ok` / `unchanged` / `notFound`）。
#[test]
fn bare_value_replies_keep_their_wire_form() {
    use hm_data::arena::store::SetRunModeResult as R;
    assert_eq!(wire_text(&IpcReply::Data(true)), "true");
    assert_eq!(wire_text(&IpcReply::Data(false)), "false");
    for (result, text) in [
        (R::Ok, r#""ok""#),
        (R::Unchanged, r#""unchanged""#),
        (R::NotFound, r#""notFound""#),
    ] {
        let reply = IpcReply::Data(super::arena_mode_reply(result));
        assert_eq!(wire_text(&reply), text);
        let back: IpcReply<ArenaModeSetResult> = serde_json::from_str(text).expect("读回");
        assert_eq!(back, reply);
    }
}

/// `import-opp-from-match` 的前半：失败信封是 `{"ok":false,"error":"notFound"}`。
#[test]
fn opp_deck_from_match_failures_are_not_found_envelopes() {
    let dir = tempfile::tempdir().expect("临时目录");
    let s = seeded(dir.path());
    let key = s.with_matches(|m| hm_data::matches::record::match_record_key(&m.list()[0]));
    for k in ["", "no-such-key", key.as_str()] {
        let err = super::opp_deck_code_from_match(&s, k).expect_err("拼不出卡组码");
        assert_eq!(
            wire_text(&err),
            r#"{"ok":false,"error":"notFound"}"#,
            "{k:?}：没有对手打出记录也是 notFound"
        );
    }
}

#[test]
fn opponent_deck_import_preserves_the_record_format() {
    let dir = tempfile::tempdir().expect("临时目录");
    let stores = test_stores(dir.path());
    crate::stores::test_load_cards(
        &stores,
        &json!([
            {"id": "HERO_06", "dbfId": 274, "name": "Malfurion", "cost": 0, "type": "HERO", "cardClass": "DRUID"},
            {"id": "CS2_029", "dbfId": 315, "name": "Fireball", "cost": 4, "type": "SPELL", "cardClass": "MAGE"}
        ]),
    );
    for (index, (format, expected)) in [
        ("FT_STANDARD", 2),
        ("FT_WILD", 1),
        ("FT_CLASSIC", 3),
        ("FT_TWIST", 4),
    ]
    .into_iter()
    .enumerate()
    {
        let mut row = record(1_700_000_000_000 + index as i64, "WON", "opponent");
        row["formatType"] = json!(format);
        row["oppPlayed"] = json!([{"cardId": "CS2_029", "name": "Fireball", "count": 2}]);
        assert!(stores.on_match(&row, false).appended);
        let key = format!(
            "source:{}",
            row["sourceKey"].as_str().expect("测试记录来源键")
        );
        let code = super::opp_deck_code_from_match(&stores, &key).expect("对手卡组");
        let decoded = hm_core::deckstring::decode_deckstring(&code).expect("解码");
        assert_eq!(decoded.format, expected, "{format}");
    }
}

/// 三条存盘命令的 `IpcSavedPath`：成功只带 `path`、不写 `error`；取消 / 写盘 / 坏数据 / 找不到 / 越权等
/// 失败只带各自的 `error` 码、不写 `path`；读回不变。
#[test]
fn saved_path_replies_keep_the_legacy_bytes() {
    let cases = [
        (
            IpcSavedPath::saved("/tmp/a.csv"),
            r#"{"ok":true,"path":"/tmp/a.csv"}"#,
        ),
        (
            IpcSavedPath::failure(IpcErrorCode::Cancel),
            r#"{"ok":false,"error":"cancel"}"#,
        ),
        (
            IpcSavedPath::failure(IpcErrorCode::Write),
            r#"{"ok":false,"error":"write"}"#,
        ),
        (
            IpcSavedPath::failure(IpcErrorCode::BadData),
            r#"{"ok":false,"error":"badData"}"#,
        ),
        (
            IpcSavedPath::failure(IpcErrorCode::NotFound),
            r#"{"ok":false,"error":"notFound"}"#,
        ),
        (
            IpcSavedPath::failure(IpcErrorCode::Error),
            r#"{"ok":false,"error":"error"}"#,
        ),
        (
            IpcSavedPath::from(hm_contract::ipc::IpcResult::failure(
                IpcErrorCode::Forbidden,
            )),
            r#"{"ok":false,"error":"forbidden"}"#,
        ),
    ];
    for (typed, legacy) in cases {
        assert_eq!(wire_text(&typed), legacy);
        let back: IpcSavedPath = serde_json::from_str(legacy).expect("读回");
        assert_eq!(back, typed);
    }
}

/// `backup-data`：成功 `{ ok, copied, path }`、失败 `{ ok: false, copied: [], error: "write" }`，键序与原 `json!` 同。
#[test]
fn backup_reply_matches_the_hand_built_json() {
    assert_eq!(
        wire_text(&BackupDataReply::failed(IpcErrorCode::Write)),
        wire_text(&json!({ "ok": false, "copied": [], "error": "write" }))
    );
    let dir = tempfile::tempdir().expect("临时目录");
    let s = seeded(dir.path());
    s.shutdown();
    let out_dir = tempfile::tempdir().expect("目标目录");
    let out = run_backup(out_dir.path(), dir.path(), "9.9.9");
    assert_eq!(keys(&out), ["ok", "copied", "path"], "{out}");
    let reply: IpcReply<BackupDataReply> = serde_json::from_value(out.clone()).expect("读回");
    assert!(matches!(reply, IpcReply::Data(ref r) if r.ok), "{out}");
    assert_eq!(wire(&reply), out);
}

/// `restore-data`：成功 `{ ok: true, restored, restarting: true }`、失败 `{ ok: false, error }`，键序与原 `json!` 同。
#[test]
fn restore_reply_matches_the_hand_built_json() {
    let root = tempfile::tempdir().expect("临时目录");
    let ud = root.path().join("userData");
    let src = root.path().join("src");
    std::fs::create_dir_all(&ud).expect("mkdir");
    std::fs::create_dir_all(&src).expect("mkdir");
    std::fs::write(src.join("arena.json"), "{\"runs\":[]}").expect("写备份源");
    let published = run_backup(&root.path().join("backup"), &src, "9.9.9");
    let bk = std::path::PathBuf::from(published["path"].as_str().expect("path"));
    let prepared = super::prepare_restore_blocking(&bk, &ud).expect("预览");
    let preview = RestoreDataReply::prepared(prepared.preview().clone());
    let value = wire(&preview);
    assert_eq!(
        value["preview"]["sourceName"],
        json!(bk.file_name().expect("包名").to_string_lossy())
    );
    assert_eq!(value["preview"]["entries"][0]["kind"], json!("file"));
    assert!(value.get("restarting").is_none());
    assert_eq!(
        serde_json::from_value::<RestoreDataReply>(value).expect("预览读回"),
        preview
    );
    let staged = super::confirm_restore_blocking(prepared);
    assert_eq!(
        wire_text(&staged),
        r#"{"ok":true,"restored":["arena.json"],"restarting":true}"#
    );
    let back: RestoreDataReply = serde_json::from_value(wire(&staged)).expect("读回");
    assert_eq!(back, staged);
    let blank = root.path().join("blank");
    std::fs::create_dir_all(&blank).expect("mkdir");
    let blank_out = run_backup(&root.path().join("blank-backup"), &blank, "9.9.9");
    let blank_pkg = std::path::PathBuf::from(blank_out["path"].as_str().expect("path"));
    assert_eq!(
        wire_text(&restore_backup_blocking(&blank_pkg, &ud)),
        r#"{"ok":false,"error":"empty"}"#
    );
    // 取消 / 越权：`{ ok: false, error: "cancel" | "forbidden" }` 的字节
    assert_eq!(
        wire_text(&RestoreDataReply::from(
            hm_contract::ipc::IpcResult::failure(IpcErrorCode::Cancel)
        )),
        r#"{"ok":false,"error":"cancel"}"#
    );
}

/// 暂存失败（`write`）带上按 IO 错误类别写的短因（`status_page::err_text`），
/// 其余失败（`empty` / `cancel` / `forbidden`）照旧不带——线上字节不变。
#[test]
fn restore_write_failure_carries_the_short_reason() {
    use hm_data::fs::FsError;
    let io = |kind: std::io::ErrorKind, path: &str| FsError::Io {
        op: "rename",
        path: std::path::PathBuf::from(path),
        source: std::io::Error::from(kind),
    };
    assert_eq!(
        wire(&super::restore_write_failed(&io(
            std::io::ErrorKind::PermissionDenied,
            "/ud/.restore-staging/matches.json"
        ))),
        json!({ "ok": false, "error": "write", "reason": { "key": "err.kind.perm" } })
    );
    assert_eq!(
        wire(&super::restore_write_failed(&io(
            std::io::ErrorKind::TimedOut,
            "/ud/backup/arena.json"
        )))["reason"],
        json!({ "key": "err.kind.timeout" })
    );
    // 认不出种类、但带 Windows 路径（像系统错误串）→ 通用「发生错误」，路径不上屏
    assert_eq!(
        wire(&super::restore_write_failed(&io(
            std::io::ErrorKind::Other,
            "C:\\Users\\x\\AppData\\matches.json"
        )))["reason"],
        json!({ "key": "err.kind.other" })
    );
    let back: RestoreDataReply = serde_json::from_value(wire(&super::restore_write_failed(&io(
        std::io::ErrorKind::PermissionDenied,
        "/x",
    ))))
    .expect("读回");
    assert_eq!(
        back.reason,
        Some(hm_contract::presentation::UiText::key("err.kind.perm"))
    );
}

/// `includeReplays: false`（设置页取消勾选「备份包含回放片段」）的备份包不含 `replays/`；
/// 缺省（`true`）照旧带上回放片段。
#[test]
fn backup_without_replays_leaves_the_replays_tree_out() {
    let dir = tempfile::tempdir().expect("临时目录");
    std::fs::create_dir_all(dir.path().join("replays")).expect("mkdir");
    std::fs::write(dir.path().join("replays").join("a.log.gz"), b"gz-a").expect("写片段");
    std::fs::write(dir.path().join("arena.json"), "{\"runs\":[]}").expect("写");
    let copied = |v: &serde_json::Value| -> Vec<String> {
        v["copied"]
            .as_array()
            .expect("copied")
            .iter()
            .filter_map(serde_json::Value::as_str)
            .map(str::to_owned)
            .collect()
    };
    let out_dir = tempfile::tempdir().expect("目标目录");
    let without = run_backup_replays(out_dir.path(), dir.path(), "9.9.9", false);
    assert_eq!(without["ok"], json!(true), "{without}");
    assert!(
        copied(&without).iter().any(|n| n == "arena.json"),
        "{without}"
    );
    assert!(
        copied(&without).iter().all(|n| !n.starts_with("replays")),
        "不带回放片段：{without}"
    );
    let pkg = std::path::PathBuf::from(without["path"].as_str().expect("path"));
    assert!(pkg.join("arena.json").is_file(), "{}", pkg.display());
    assert!(!pkg.join("replays").exists(), "包里没有回放目录");
    // 缺省照旧带（另起目标目录，免得同一毫秒的包名相撞）
    let out_dir = tempfile::tempdir().expect("目标目录");
    let with = run_backup_replays(out_dir.path(), dir.path(), "9.9.9", true);
    assert!(
        copied(&with).iter().any(|n| n == "replays/a.log.gz"),
        "缺省带回放片段：{with}"
    );
}

/// 整树里的链接（Windows 上是目录联接，不需要提权）不进包：回包的 `skippedLinks` 列出它的相对路径，
/// 渲染层据此在「备份完成」里提一句；没有链接时不写这个键（见 `backup_reply_matches_the_hand_built_json`）。
#[cfg(any(windows, unix))]
#[test]
fn backup_reply_lists_links_left_out_of_the_trees() {
    let root = tempfile::tempdir().expect("临时目录");
    let user_data = root.path().join("userData");
    let outside = root.path().join("outside");
    std::fs::create_dir_all(user_data.join("skins")).expect("mkdir");
    std::fs::create_dir_all(&outside).expect("mkdir");
    std::fs::write(outside.join("bg.png"), b"elsewhere").expect("写");
    std::fs::write(user_data.join("arena.json"), "{\"runs\":[]}").expect("写");
    let link = user_data.join("skins").join("external");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, &link).expect("符号链接");
    #[cfg(windows)]
    {
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&outside)
            .output()
            .expect("mklink");
        assert!(
            made.status.success(),
            "{}",
            String::from_utf8_lossy(&made.stderr)
        );
    }
    let out = run_backup(&root.path().join("backup"), &user_data, "9.9.9");
    assert_eq!(out["ok"], json!(true), "{out}");
    assert_eq!(out["skippedLinks"], json!(["skins/external"]), "{out}");
    let pkg = std::path::PathBuf::from(out["path"].as_str().expect("path"));
    assert!(!pkg.join("skins/external").exists(), "链接不进包");
    #[cfg(windows)]
    std::fs::remove_dir(&link).expect("删联接");
    #[cfg(unix)]
    std::fs::remove_file(&link).expect("删链接");
}

/// 坏备份目录（正文解析不了 / 清单读不懂）→ `{ ok: false, error: "invalid", reason }`，不是 `write`；
/// `reason` 按缺陷类别给 `restore.defect.*`、带出问题文件名；不排重启、不留暂存与标记。
#[test]
fn restore_rejects_a_corrupt_backup_as_invalid() {
    let root = tempfile::tempdir().expect("临时目录");
    let ud = root.path().join("userData");
    let src = root.path().join("src");
    std::fs::create_dir_all(&ud).expect("mkdir");
    std::fs::create_dir_all(&src).expect("mkdir");
    std::fs::write(src.join("matches.json"), "{not json").expect("写坏正文");
    let published = run_backup(&root.path().join("backup"), &src, "9.9.9");
    let bk = std::path::PathBuf::from(published["path"].as_str().expect("path"));
    let out = restore_backup_blocking(&bk, &ud);
    assert_eq!(
        wire(&out),
        json!({
            "ok": false,
            "error": "invalid",
            "reason": {
                "key": "restore.defect.body",
                "vars": { "file": { "raw": "matches.json" } }
            }
        })
    );
    assert_eq!(out.restarting, None, "校验不过不排重启");
    assert!(
        !ud.join(hm_data::fs::restore::RESTORE_MARKER_FILE).exists(),
        "校验不过不写恢复标记"
    );
    assert!(
        !ud.join(hm_data::fs::restore::RESTORE_STAGING_DIR).exists(),
        "校验不过不留暂存"
    );
    let back: RestoreDataReply = serde_json::from_value(wire(&out)).expect("读回");
    assert_eq!(back, out);
    // 清单读不懂 → manifest 类，不带文件名
    std::fs::write(bk.join("matches.json"), "[]").expect("改好正文");
    std::fs::write(bk.join("manifest.json"), "not json").expect("写坏清单");
    assert_eq!(
        wire(&restore_backup_blocking(&bk, &ud)),
        json!({ "ok": false, "error": "invalid", "reason": { "key": "restore.defect.manifest" } })
    );
}

/// 四类缺陷各有各的短因键；带得出文件名的（缺失 / 不配套 / 正文损坏）都带 `{file}`。
#[test]
fn restore_invalid_reason_names_the_defect_and_the_file() {
    use hm_data::fs::backup_verify::BackupDefect;
    let reason = |d: BackupDefect| wire(&super::restore_invalid(&d))["reason"].clone();
    let file = |key: &str, f: &str| json!({ "key": key, "vars": { "file": { "raw": f } } });
    assert_eq!(
        reason(BackupDefect::Manifest {
            detail: "format 缺失".into()
        }),
        json!({ "key": "restore.defect.manifest" })
    );
    assert_eq!(
        reason(BackupDefect::Missing {
            file: "decks.json".into()
        }),
        file("restore.defect.missing", "decks.json")
    );
    assert_eq!(
        reason(BackupDefect::Mismatch {
            file: "skins/a/bg.png".into(),
            detail: "sha256 不符".into()
        }),
        file("restore.defect.mismatch", "skins/a/bg.png")
    );
    assert_eq!(
        reason(BackupDefect::Body {
            file: "arena.json".into(),
            detail: "顶层不是数组".into()
        }),
        file("restore.defect.body", "arena.json")
    );
    assert_eq!(
        wire(&super::restore_invalid(&BackupDefect::Manifest {
            detail: String::new()
        }))["error"],
        "invalid"
    );
}

/// `clear-matches`：契约回包与原 `serde_json::to_value(ClearMatchesResult)` **逐字节**相同（成功 / 失败两种、
/// 每个可选字段都有值与都缺省两种）。
#[test]
fn clear_matches_reply_is_byte_identical_to_the_store_result() {
    use hm_data::matches::clear::{ClearMatchesError, ClearMatchesResult};
    // 以 `failed()` 打底：存储层给结果加字段时这里照样编得过，逐字节比对会因新键没搬进回包而红
    let full = ClearMatchesResult {
        backup_path: Some(std::path::PathBuf::from("/ud/backups/a")),
        backups: Some(vec![
            std::path::PathBuf::from("/ud/backups/a"),
            std::path::PathBuf::from("/ud/matches.json.wal"),
        ]),
        steps: Some(vec!["backup".to_string(), "clear".to_string()]),
        detail: Some("boom".to_string()),
        undo_backup: Some(std::path::PathBuf::from("/ud/backups/a")),
        ..ClearMatchesResult::failed(ClearMatchesError::Write)
    };
    let ok = ClearMatchesResult {
        ok: true,
        cleared: 2,
        error: None,
        ..ClearMatchesResult::failed(ClearMatchesError::Write)
    };
    let cases = [
        full,
        ok,
        ClearMatchesResult::failed(ClearMatchesError::Backup),
        ClearMatchesResult::failed(ClearMatchesError::Flush),
    ];
    for result in cases {
        let legacy = wire_text(&result);
        let reply = IpcReply::Data(super::clear_matches_reply(result));
        assert_eq!(wire_text(&reply), legacy);
        let back: IpcReply<ClearMatchesReply> = serde_json::from_str(&legacy).expect("读回");
        assert_eq!(back, reply);
    }
}

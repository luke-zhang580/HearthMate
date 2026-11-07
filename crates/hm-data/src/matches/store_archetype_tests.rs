//! WP-4A（F1-03，R2）：战绩里的对手原型——旧文件兼容、旧战绩按现行口径重判（含归档、可中断重跑）、
//! 重放合并不冲掉已有原型、对阵矩阵的范围与筛选。
//!
//! 挂在 `store` 模块下（`#[path]`），可直接用 `MatchStore` 的私有字段核对磁盘状态。

use super::*;
use crate::archetypes::classify::rejudge_opp_archetype;
use crate::archetypes::db::ArchetypeDb;
use crate::matches::read_match_archive;

fn opts() -> MatchStoreOptions {
    MatchStoreOptions {
        clock: Clock::Fixed(1_700_000_000_000),
        tz: LocalTz::Fixed(0),
        ..MatchStoreOptions::default()
    }
}

/// 原型表：猎人快攻（A/B/C/D 取 2）、法师（M1/M2/M3 取 2）。
fn db() -> ArchetypeDb {
    let mut db = ArchetypeDb::new();
    db.load_from_values(&[json!({ "patch": "36.6", "archetypes": [
        {
            "id": "hunter-face",
            "klass": "HUNTER",
            "name": { "zh": "快攻猎", "en": "Face Hunter" },
            "cloudId": 815,
            "coreCards": ["A", "B", "C", "D"],
            "minMatches": 2,
            "evidencePatch": "36.6",
            "signatureCards": ["A", "B", "C", "D"]
        },
        {
            "id": "mage-x",
            "klass": "MAGE",
            "name": { "zh": "法", "en": "Mage" },
            "coreCards": ["M1", "M2", "M3"],
            "minMatches": 2,
            "evidencePatch": "36.6",
            "signatureCards": ["M1", "M2", "M3"]
        }
    ] })]);
    db
}

fn played(ids: &[&str]) -> Value {
    Value::Array(
        ids.iter()
            .map(|id| json!({ "cardId": id, "name": id, "count": 1 }))
            .collect(),
    )
}

/// 旧版本（WP-4A 之前）写出的一条战绩：没有 `oppArchetype`。
fn old_rec(ts: i64, game_type: &str, opp_class: &str, opp: &[&str]) -> Value {
    json!({
        "ts": ts,
        "sourceKey": format!("s-{ts}"),
        "gameType": game_type,
        "formatType": "FT_STANDARD",
        "myClass": "MAGE",
        "oppClass": opp_class,
        "result": "WON",
        "turns": 9,
        "deckName": "我的法",
        "deckCode": "AAECAf0EAA==",
        "durationSec": 420,
        "myPlayed": played(&["M1"]),
        "oppPlayed": played(opp),
        "note": "笔记要原样保留"
    })
}

/// 去掉 `oppArchetype` 后的记录（核对「回填不改写其它字段」）。
fn without_archetype(rec: &MatchRecord) -> Value {
    let mut v = serde_json::to_value(rec).expect("序列化");
    if let Some(o) = v.as_object_mut() {
        o.remove("oppArchetype");
    }
    v
}

fn write_old_snapshot(path: &Path, recs: &[Value]) {
    std::fs::write(
        path,
        serde_json::to_string_pretty(&Value::Array(recs.to_vec())).expect("json"),
    )
    .expect("写旧快照");
}

#[test]
fn missing_classes_backfill_preserves_backup_notes_and_rekeys_legacy_records() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let mut old = old_rec(1, "GT_RANKED", "", &["A"]);
    old.as_object_mut().expect("记录").remove("sourceKey");
    write_old_snapshot(&file, &[old]);
    let mut store = MatchStore::open(&file, opts());
    let before = store.records()[0].clone();
    let old_key = store.active_key_set().into_iter().next().expect("键");
    let rev = store.revision;
    assert_eq!(
        store
            .backfill_classes(|_| (Some("WARRIOR".into()), Some("HUNTER".into())))
            .expect("回填"),
        1
    );
    assert_eq!(store.records()[0].my_class.as_deref(), Some("MAGE"));
    assert_eq!(store.records()[0].opp_class.as_deref(), Some("HUNTER"));
    assert_eq!(store.records()[0].note, before.note);
    assert!(store.revision > rev);
    assert!(!store.active_key_set().contains(&old_key));
    let reset = store.page_view(MatchListQuery {
        limit: 200,
        since_revision: Some(rev),
        oldest_key: Some(&old_key),
        ..MatchListQuery::default()
    });
    assert!(reset.reset, "职业回填可能改变身份和筛选，旧游标同包重置");
    assert_eq!(reset.records[0].opp_class.as_deref(), Some("HUNTER"));
    let backup = append_suffix(&file, ".pre-class-backfill-1700000000000");
    let saved: Vec<MatchRecord> =
        serde_json::from_slice(&fs::read(backup).expect("备份")).expect("JSON");
    assert_eq!(saved, vec![before]);
    drop(store);
    let mut reopened = MatchStore::open(&file, opts());
    assert_eq!(reopened.records()[0].opp_class.as_deref(), Some("HUNTER"));
    assert_eq!(
        reopened
            .backfill_classes(|_| panic!("完整记录无需查表"))
            .expect("幂等"),
        0
    );
}

#[test]
fn failed_class_backfill_does_not_publish_uncommitted_classes() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    write_old_snapshot(&file, &[old_rec(1, "GT_RANKED", "", &["A"])]);
    let mut store = MatchStore::open(&file, opts());
    let before = store.records().to_vec();
    let rev = store.revision;
    store.compact_stop_after = Some("backfill-checkpoint");
    assert!(store
        .backfill_classes(|_| (None, Some("HUNTER".into())))
        .is_err());
    assert_eq!(store.records(), before);
    assert_eq!(store.revision, rev);
    drop(store);
    assert_eq!(MatchStore::open(&file, opts()).records(), before);
}

fn rejudge(db: &ArchetypeDb) -> impl Fn(&MatchRecord) -> Option<Option<MatchOppArchetype>> + '_ {
    move |r| rejudge_opp_archetype(db, r)
}

#[test]
fn old_matches_json_is_rejudged_by_the_current_rules() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let mut kept = old_rec(3, "GT_RANKED", "HUNTER", &["A", "B", "C"]);
    kept["oppArchetype"] = json!({ "id": "old-face", "confidence": 0.5, "ambiguous": true });
    let mut few = old_rec(5, "GT_RANKED", "HUNTER", &["A"]);
    few["oppArchetype"] = json!({ "id": "hunter-face", "confidence": 0.4 });
    let mut wild = old_rec(6, "GT_RANKED", "HUNTER", &["A", "B", "C"]);
    wild["formatType"] = json!("FT_WILD");
    wild["oppArchetype"] = json!({ "id": "hunter-face", "confidence": 0.9 });
    let mut arena = old_rec(2, "GT_ARENA", "HUNTER", &["A", "B", "C"]);
    arena["oppArchetype"] = json!({ "id": "arena-left-alone" });
    write_old_snapshot(
        &file,
        &[
            old_rec(1, "GT_RANKED", "HUNTER", &["A", "B", "C"]),
            arena,
            kept,
            old_rec(4, "GT_RANKED", "HUNTER", &["A"]),
            few,
            wild,
        ],
    );

    let mut store = MatchStore::open(&file, opts());
    let before: Vec<Value> = store.records().iter().map(without_archetype).collect();
    let rev_before = store.revision;
    let db = db();
    let counts = store
        .rejudge_opp_archetypes(rejudge(&db), false)
        .expect("重判");
    assert_eq!(
        counts,
        ArchetypeRejudge {
            judged: 5,
            changed: 4,
            unidentified: 2
        },
        "竞技场不判；第 4 条本来就未识别"
    );
    assert!(
        store.revision > rev_before,
        "有改动要抬版本号（汇总缓存作废）"
    );
    let check = |store: &MatchStore| {
        let recs = store.records();
        let id = |i: usize| recs[i].opp_archetype.as_ref().map(|a| a.id.as_str());
        assert_eq!(id(0), Some("hunter-face"));
        let a = recs[0].opp_archetype.as_ref().expect("第 1 条判出");
        assert_eq!(a.cloud_id, Some(815));
        assert_eq!(a.backfilled, Some(true), "重判得出的标 backfilled");
        assert_eq!(id(1), Some("arena-left-alone"), "竞技场原样不动");
        assert_eq!(id(2), Some("hunter-face"), "旧标签按现行口径改写");
        assert_eq!(
            recs[2].opp_archetype.as_ref().and_then(|a| a.backfilled),
            Some(true),
            "旧的置信与存疑一并换掉"
        );
        assert_eq!(id(3), None);
        assert_eq!(id(4), None, "判不出：改记未识别");
        assert_eq!(id(5), None, "狂野：改记未识别");
        let after: Vec<Value> = recs.iter().map(without_archetype).collect();
        assert_eq!(after, before, "其它字段一个都不动（含笔记、出牌）");
    };
    check(&store);
    drop(store);
    let mut store = MatchStore::open(&file, opts());
    check(&store);

    // 重跑：没有改动，不写盘
    let bytes = std::fs::read(&file).expect("读快照");
    let again = store
        .rejudge_opp_archetypes(rejudge(&db), false)
        .expect("重跑");
    assert_eq!(again.changed, 0);
    assert_eq!(
        std::fs::read(&file).expect("读快照"),
        bytes,
        "没有改动不重写快照"
    );
}

#[test]
fn dry_run_only_counts() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    write_old_snapshot(&file, &[old_rec(1, "GT_RANKED", "HUNTER", &["A", "B"])]);
    let mut store = MatchStore::open(&file, opts());
    let bytes = std::fs::read(&file).expect("读快照");
    let rev = store.revision;
    let db = db();
    let counts = store
        .rejudge_opp_archetypes(rejudge(&db), true)
        .expect("试算");
    assert_eq!(counts.changed, 1);
    assert!(store.records()[0].opp_archetype.is_none());
    assert_eq!(store.revision, rev);
    assert_eq!(std::fs::read(&file).expect("读快照"), bytes);
}

#[test]
fn interrupted_rejudge_leaves_no_partial_state_and_can_be_rerun() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    write_old_snapshot(
        &file,
        &[
            old_rec(1, "GT_RANKED", "HUNTER", &["A", "B"]),
            old_rec(2, "GT_CASUAL", "HUNTER", &["B", "C", "D"]),
            old_rec(3, "GT_VS_FRIEND", "MAGE", &["M1", "M2"]),
        ],
    );
    let db = db();
    {
        let mut store = MatchStore::open(&file, opts());
        let mut calls = 0usize;
        let crashed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            store.rejudge_opp_archetypes(
                |r| {
                    calls += 1;
                    assert!(calls < 3, "模拟：判到第 3 条时进程崩溃");
                    rejudge_opp_archetype(&db, r)
                },
                false,
            )
        }));
        assert!(crashed.is_err(), "用例前提：中途崩了");
    }
    let mut store = MatchStore::open(&file, opts());
    assert!(
        store.records().iter().all(|r| r.opp_archetype.is_none()),
        "崩溃前没落盘：没有半截状态"
    );
    let counts = store
        .rejudge_opp_archetypes(rejudge(&db), false)
        .expect("重跑");
    assert_eq!(counts.changed, 3);
    drop(store);
    let store = MatchStore::open(&file, opts());
    let ids: Vec<Option<&str>> = store
        .records()
        .iter()
        .map(|r| r.opp_archetype.as_ref().map(|a| a.id.as_str()))
        .collect();
    assert_eq!(
        ids,
        vec![Some("hunter-face"), Some("hunter-face"), Some("mage-x")]
    );
}

/// 归档平时只追加；重判是一次性迁移，整份重写：只改字段有变化的行，坏行原样保留，索引作废重建。
#[test]
fn rejudge_rewrites_archived_records_too() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let archive = match_archive_path(&file);
    let to_rec = |v: Value| sanitize_match_record(&v).expect("合法记录");
    let mut old_label = old_rec(1, "GT_RANKED", "HUNTER", &["A"]);
    old_label["oppArchetype"] = json!({ "id": "hunter-face", "confidence": 0.4 });
    append_match_archive(
        &archive,
        &[
            to_rec(old_label),
            to_rec(old_rec(2, "GT_RANKED", "HUNTER", &["A", "B", "C"])),
            to_rec(old_rec(3, "GT_ARENA", "HUNTER", &["A", "B", "C"])),
        ],
    )
    .expect("写归档");
    let mut raw = std::fs::read(&archive).expect("读归档");
    raw.extend_from_slice(b"\n{not json");
    std::fs::write(&archive, &raw).expect("加一行坏行");
    let untouched_arena = raw.split(|b| *b == b'\n').nth(2).expect("第 3 行").to_vec();
    write_old_snapshot(&file, &[old_rec(10, "GT_RANKED", "MAGE", &["M1", "M2"])]);

    let mut store = MatchStore::open(&file, opts());
    let _ = store.archive_index();
    let db = db();
    let counts = store
        .rejudge_opp_archetypes(rejudge(&db), false)
        .expect("重判");
    assert_eq!(
        counts,
        ArchetypeRejudge {
            judged: 3,
            changed: 3,
            unidentified: 1
        }
    );
    let archived = read_match_archive(&archive);
    let ids: Vec<Option<&str>> = archived
        .iter()
        .map(|r| r.opp_archetype.as_ref().map(|a| a.id.as_str()))
        .collect();
    assert_eq!(ids, vec![None, Some("hunter-face"), None]);
    let after = std::fs::read(&archive).expect("读归档");
    let lines: Vec<&[u8]> = after.split(|b| *b == b'\n').collect();
    assert_eq!(
        lines.len(),
        raw.split(|b| *b == b'\n').count(),
        "行数不变（空行也留着）"
    );
    assert_eq!(lines[2], untouched_arena.as_slice(), "没变的行逐字节保留");
    assert_eq!(
        lines.last().copied(),
        Some(&b"{not json"[..]),
        "坏行原样保留"
    );
    assert_eq!(
        store.records()[0]
            .opp_archetype
            .as_ref()
            .map(|a| a.id.as_str()),
        Some("mage-x")
    );
    let label = |id: &str| db.label_of(id, "zh");
    let m = store.archetype_matrix(None, true, &label);
    assert_eq!(
        (m.total, m.identified),
        (3, 2),
        "含归档：读到的是重判后的结果"
    );
}

/// 重判（归档行整行重写 + 快照压缩）与职业回填（快照整份重写）写出的记录都带着英雄身份。
#[test]
fn whole_record_rewrites_keep_heroes() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let archive = match_archive_path(&file);
    let with_heroes = |mut v: Value, my: &str, opp: &str| {
        v["myHero"] = json!(my);
        v["oppHero"] = json!(opp);
        v
    };
    append_match_archive(
        &archive,
        &[sanitize_match_record(&with_heroes(
            old_rec(1, "GT_RANKED", "HUNTER", &["A", "B", "C"]),
            "HERO_08",
            "HERO_05",
        ))
        .expect("合法记录")],
    )
    .expect("写归档");
    write_old_snapshot(
        &file,
        &[
            with_heroes(
                old_rec(10, "GT_RANKED", "MAGE", &["M1", "M2"]),
                "HERO_08",
                "HERO_04",
            ),
            with_heroes(old_rec(11, "GT_RANKED", "", &["X"]), "HERO_08", "HERO_05"),
        ],
    );
    let heroes_of = |rows: &[Value], ts: i64| {
        let row = rows.iter().find(|r| r["ts"] == json!(ts)).expect("有这条");
        (row["myHero"].clone(), row["oppHero"].clone())
    };
    let snapshot_rows = || -> Vec<Value> {
        serde_json::from_slice(&std::fs::read(&file).expect("读快照")).expect("JSON")
    };

    let mut store = MatchStore::open(&file, opts());
    let db = db();
    let counts = store
        .rejudge_opp_archetypes(rejudge(&db), false)
        .expect("重判");
    assert_eq!(counts.changed, 2);
    let archive_rows: Vec<Value> = std::fs::read_to_string(&archive)
        .expect("读归档")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("JSON"))
        .collect();
    assert_eq!(archive_rows.len(), 1);
    assert_eq!(archive_rows[0]["oppArchetype"]["id"], json!("hunter-face"));
    assert_eq!(
        heroes_of(&archive_rows, 1),
        (json!("HERO_08"), json!("HERO_05")),
        "归档行重写"
    );
    let rows = snapshot_rows();
    let mage = rows.iter().find(|r| r["ts"] == json!(10)).expect("有这条");
    assert_eq!(mage["oppArchetype"]["id"], json!("mage-x"));
    assert_eq!(
        heroes_of(&rows, 10),
        (json!("HERO_08"), json!("HERO_04")),
        "重判后的快照"
    );

    assert_eq!(
        store
            .backfill_classes(|_| (None, Some("HUNTER".into())))
            .expect("回填"),
        1
    );
    let rows = snapshot_rows();
    let filled = rows.iter().find(|r| r["ts"] == json!(11)).expect("有这条");
    assert_eq!(filled["oppClass"], json!("HUNTER"));
    assert_eq!(heroes_of(&rows, 11), (json!("HERO_08"), json!("HERO_05")));
    assert_eq!(heroes_of(&rows, 10), (json!("HERO_08"), json!("HERO_04")));
    drop(store);

    let mut store = MatchStore::open(&file, opts());
    for (key, opp) in [("s-1", "HERO_05"), ("s-10", "HERO_04"), ("s-11", "HERO_05")] {
        let rec = store
            .find_record(&format!("source:{key}"), true)
            .expect("读得回");
        assert_eq!(
            (rec.my_hero.as_deref(), rec.opp_hero.as_deref()),
            (Some("HERO_08"), Some(opp)),
            "{key}"
        );
    }
}

/// 冷启动重放同一局（这次没判出原型）不得冲掉已有 / 回填的原型。
#[test]
fn replay_merge_keeps_existing_archetype() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let mut store = MatchStore::open(&file, opts());
    let mut first = old_rec(10, "GT_RANKED", "HUNTER", &["A", "B"]);
    first["oppArchetype"] = json!({ "id": "hunter-face", "backfilled": true });
    assert!(store.append_unique(&first).expect("首次写入"));
    // 重放：同一 sourceKey、同一局，但出牌多记了一张（指纹不同 → 走合并），且没有原型
    let replay = old_rec(10, "GT_RANKED", "HUNTER", &["A", "B", "C"]);
    assert!(!store.append_unique(&replay).expect("重放合并"));
    let check = |store: &MatchStore| {
        let r = &store.records()[0];
        assert_eq!(store.len(), 1);
        assert_eq!(
            r.opp_played.as_ref().map(Vec::len),
            Some(3),
            "重放的新字段生效"
        );
        assert_eq!(
            r.opp_archetype.as_ref().map(|a| a.id.as_str()),
            Some("hunter-face"),
            "已有原型保留"
        );
    };
    check(&store);
    drop(store);
    check(&MatchStore::open(&file, opts()));
}

#[test]
fn matrix_respects_scope_filter_and_eligibility() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let mut store = MatchStore::open(&file, opts());
    let mut a = old_rec(1, "GT_RANKED", "HUNTER", &["A", "B"]);
    a["oppArchetype"] = json!({ "id": "hunter-face" });
    let mut b = old_rec(2, "GT_RANKED", "HUNTER", &["A", "B"]);
    b["oppArchetype"] = json!({ "id": "hunter-face", "backfilled": true });
    b["result"] = json!("LOST");
    let c = old_rec(3, "GT_RANKED", "MAGE", &["X"]);
    let mut arena = old_rec(4, "GT_ARENA", "HUNTER", &["A", "B"]);
    arena["oppArchetype"] = json!({ "id": "hunter-face" });
    let mut wild = old_rec(5, "GT_RANKED", "HUNTER", &["A", "B"]);
    wild["formatType"] = json!("FT_WILD");
    for r in [&a, &b, &c, &arena, &wild] {
        store.append_unique(r).expect("写入");
    }
    let db = db();
    let label = |id: &str| db.label_of(id, "zh");
    let m = store.archetype_matrix(None, false, &label);
    assert_eq!(m.scope, "active");
    assert_eq!(m.total, 3, "竞技场、狂野不进矩阵");
    assert_eq!(m.identified, 2);
    assert_eq!(m.backfilled, 1);
    assert_eq!(m.decks.len(), 1, "同一卡组码合成一列");
    assert_eq!(m.decks[0].name.as_deref(), Some("我的法"));
    assert_eq!(m.rows[0].name, "快攻猎");
    assert_eq!((m.rows[0].total.w, m.rows[0].total.l), (1, 1));
    assert_eq!(m.rows[1].id, "", "未识别一行");

    // 筛选同战绩页：只看对阵猎人
    let f = MatchFilter {
        opp_class: Some("HUNTER".into()),
        ..MatchFilter::default()
    };
    let m = store.archetype_matrix(Some(&f), false, &label);
    assert_eq!(m.total, 2);
    assert_eq!(m.rows.len(), 1);
    let m = store.archetype_matrix(None, true, &label);
    assert_eq!(m.scope, "all");
}

//! WP-4A（F1-03，R2）：战绩里的对手原型——旧文件兼容、离线回填（只补缺、可中断重跑）、
//! 重放合并不冲掉已有原型、对阵矩阵的范围与筛选。
//!
//! 挂在 `store` 模块下（`#[path]`），可直接用 `MatchStore` 的私有字段核对磁盘状态。

use super::*;
use crate::archetypes::classify::backfill_opp_archetype;
use crate::archetypes::db::ArchetypeDb;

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

#[test]
fn old_matches_json_reads_and_backfills_only_missing() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    let mut kept = old_rec(3, "GT_RANKED", "HUNTER", &["A", "B", "C"]);
    kept["oppArchetype"] = json!({ "id": "keep-me", "confidence": 0.5 });
    write_old_snapshot(
        &file,
        &[
            old_rec(1, "GT_RANKED", "HUNTER", &["A", "B", "C"]),
            old_rec(2, "GT_ARENA", "HUNTER", &["A", "B", "C"]),
            kept,
            old_rec(4, "GT_RANKED", "HUNTER", &["A"]),
        ],
    );

    // 1. 旧文件照读：没有字段的是 None，已有的保留
    let mut store = MatchStore::open(&file, opts());
    assert_eq!(store.len(), 4);
    assert!(store.records()[0].opp_archetype.is_none());
    assert_eq!(
        store.records()[2]
            .opp_archetype
            .as_ref()
            .map(|a| a.id.as_str()),
        Some("keep-me")
    );
    let before: Vec<Value> = store.records().iter().map(without_archetype).collect();
    let rev_before = store.revision;

    // 2. 回填：只补第 1 条（竞技场不适用、第 3 条已有、第 4 条牌太少判不出）
    let db = db();
    let filled = store
        .backfill_opp_archetypes(|r| backfill_opp_archetype(&db, r), usize::MAX)
        .expect("回填");
    assert_eq!(filled, 1);
    assert!(
        store.revision > rev_before,
        "有改动要抬版本号（汇总缓存作废）"
    );
    let check = |store: &MatchStore| {
        let recs = store.records();
        let a = recs[0].opp_archetype.as_ref().expect("第 1 条补上");
        assert_eq!(a.id, "hunter-face");
        assert_eq!(a.cloud_id, Some(815));
        assert_eq!(a.backfilled, Some(true), "标「回填」");
        assert!(recs[1].opp_archetype.is_none(), "竞技场不回填");
        let k = recs[2].opp_archetype.as_ref().expect("已有字段");
        assert_eq!(k.id, "keep-me", "已有字段不改写");
        assert_eq!(k.backfilled, None);
        assert!(recs[3].opp_archetype.is_none(), "证据不足不写");
        let after: Vec<Value> = recs.iter().map(without_archetype).collect();
        assert_eq!(after, before, "其它字段一个都不动（含笔记、出牌）");
    };
    check(&store);

    // 3. 已经落盘：重开读回同样的状态
    drop(store);
    let mut store = MatchStore::open(&file, opts());
    check(&store);

    // 4. 重跑：没有可补的，不写盘
    let bytes = std::fs::read(&file).expect("读快照");
    let again = store
        .backfill_opp_archetypes(|r| backfill_opp_archetype(&db, r), usize::MAX)
        .expect("重跑");
    assert_eq!(again, 0);
    assert_eq!(
        std::fs::read(&file).expect("读快照"),
        bytes,
        "没有改动不重写快照"
    );
}

#[test]
fn interrupted_backfill_can_be_rerun() {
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

    // ① 在判定途中崩溃（panic）：内存里补了一半，但还没落盘——磁盘仍是旧快照
    {
        let mut store = MatchStore::open(&file, opts());
        let mut calls = 0usize;
        let crashed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            store.backfill_opp_archetypes(
                |r| {
                    calls += 1;
                    assert!(calls < 3, "模拟：判到第 3 条时进程崩溃");
                    backfill_opp_archetype(&db, r)
                },
                usize::MAX,
            )
        }));
        assert!(crashed.is_err(), "用例前提：中途崩了");
    }
    let store = MatchStore::open(&file, opts());
    assert!(
        store.records().iter().all(|r| r.opp_archetype.is_none()),
        "崩溃前没落盘：没有半截状态"
    );
    drop(store);

    // ② 分批：第一批只补 1 条就「退出」
    {
        let mut store = MatchStore::open(&file, opts());
        let n = store
            .backfill_opp_archetypes(|r| backfill_opp_archetype(&db, r), 1)
            .expect("第一批");
        assert_eq!(n, 1);
    }
    let mut store = MatchStore::open(&file, opts());
    let first = store.records()[0]
        .opp_archetype
        .clone()
        .expect("第一批已落盘");
    assert!(store.records()[1].opp_archetype.is_none());

    // ③ 重跑：只处理还缺的，已补的那条不再进判定、也不被改写
    let mut seen_ts: Vec<i64> = Vec::new();
    let n = store
        .backfill_opp_archetypes(
            |r| {
                seen_ts.push(r.ts);
                backfill_opp_archetype(&db, r)
            },
            usize::MAX,
        )
        .expect("重跑");
    assert_eq!(n, 2);
    assert_eq!(seen_ts, vec![2, 3], "已补的第 1 条不再判定");
    drop(store);
    let store = MatchStore::open(&file, opts());
    let recs = store.records();
    assert_eq!(
        recs[0].opp_archetype.as_ref(),
        Some(&first),
        "已补的不被改写"
    );
    assert_eq!(
        recs[1].opp_archetype.as_ref().map(|a| a.id.as_str()),
        Some("hunter-face")
    );
    assert_eq!(
        recs[2].opp_archetype.as_ref().map(|a| a.id.as_str()),
        Some("mage-x")
    );
    assert!(recs.iter().all(|r| r
        .opp_archetype
        .as_ref()
        .is_some_and(|a| a.backfilled == Some(true))));
}

#[test]
fn backfill_with_zero_budget_is_a_no_op() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = dir.path().join("matches.json");
    write_old_snapshot(&file, &[old_rec(1, "GT_RANKED", "HUNTER", &["A", "B"])]);
    let mut store = MatchStore::open(&file, opts());
    let db = db();
    let n = store
        .backfill_opp_archetypes(|r| backfill_opp_archetype(&db, r), 0)
        .expect("0 条预算");
    assert_eq!(n, 0);
    assert!(store.records()[0].opp_archetype.is_none());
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
    for r in [&a, &b, &c, &arena] {
        store.append(r).expect("写入");
    }
    let db = db();
    let label = |id: &str| db.label_of(id, "zh");
    let m = store.archetype_matrix(None, false, &label);
    assert_eq!(m.scope, "active");
    assert_eq!(m.total, 3, "竞技场不进矩阵");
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

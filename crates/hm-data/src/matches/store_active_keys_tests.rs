//! M-09 / NEW-r13-host-02：活动集去重键的内存记忆（[`ActiveKeys`]）。
//!
//! - ① 新旧算法对同一组记录逐条相等（表驱动）：无 `sourceKey` / 空 `sourceKey` 的旧记录、活动集与归档同键、
//!   归档内同键多行、活动集内同键两条、同刻多条的 `ts:` 游标、空活动集 / 空归档；
//! - ② 增量维护 = 全量重算（固定脚本 + 伪随机操作序列）：落库（最新 / 晚到插中间 / 旧记录 / 旧记录那一局
//!   带 `sourceKey` 另记一条）、滚动归档、重放合并、改笔记、补侧车分数、离线回填原型；
//! - ③ 失效条件逐条：开档 / 重放、漏同步的写入点、只推代次、条数对不上、写失败、清除被拒 / 中途失败 / 成功；
//! - ④ 旧记录路径：落库、改笔记、换筛选、分页、对阵矩阵、归档行查找之后都不再整份重建。
//!
//! 挂在 `store` 模块下（`#[path]`），可直接读私有字段与私有方法。单元测试构建里
//! [`MatchStore::live_active_keys`] 每次都与全量重算对拍，这里另外显式核对。

use std::collections::HashSet;

use super::*;

fn opts() -> MatchStoreOptions {
    MatchStoreOptions {
        clock: Clock::Fixed(1_700_000_000_000),
        tz: LocalTz::Fixed(0),
        ..MatchStoreOptions::default()
    }
}

/// 基准时刻；记录按分钟排开（同刻 / 晚到的另行构造）。
const T0: i64 = 1_690_000_000_000;
const MIN: i64 = 60_000;

/// 带 `sourceKey` 的新记录（键 = `source:m-<ts>`）。
fn sourced(ts: i64) -> Value {
    json!({
        "ts": ts,
        "sourceKey": format!("m-{ts}"),
        "result": "WON",
        "turns": 8,
        "durationSec": 300,
        "gameType": "GT_RANKED",
        "formatType": "FT_STANDARD",
        "oppClass": "PRIEST",
    })
}

/// 没有 `sourceKey` 的旧记录（键 = `legacy:` + SHA-256(身份载荷)，身份载荷含双方出牌）。
fn legacy(ts: i64, tag: &str) -> Value {
    json!({
        "ts": ts,
        "result": if ts % 2 == 0 { "WON" } else { "LOST" },
        "turns": 9,
        "durationSec": 420,
        "gameType": "GT_RANKED",
        "formatType": "FT_STANDARD",
        "oppClass": "PRIEST",
        "oppName": format!("对手{tag}"),
        "myPlayed": [{ "cardId": format!("CORE_{tag}"), "name": "火球术", "count": 1 }],
        "oppPlayed": [{ "cardId": "CORE_X", "name": "暗言术：灭", "count": 2 }],
    })
}

/// `sourceKey` 是空串：同样按旧记录算键、同样接受 `ts:` 游标。
fn empty_source(ts: i64, tag: &str) -> Value {
    let mut v = legacy(ts, tag);
    v["sourceKey"] = json!("");
    v
}

fn clean(v: &Value) -> MatchRecord {
    sanitize_match_record(v).expect("清洗")
}

/// 在 `dir` 下写快照（活动集）与归档（JSONL），返回快照路径。
fn seed(dir: &Path, active: &[Value], archived: &[Value]) -> PathBuf {
    let file = dir.join("matches.json");
    let recs: Vec<MatchRecord> = active.iter().map(clean).collect();
    fs::write(&file, to_json_bytes(&recs, Some(1)).expect("json")).expect("写快照");
    if !archived.is_empty() {
        let mut body = String::new();
        for v in archived {
            body.push_str(&serde_json::to_string(&clean(v)).expect("json"));
            body.push('\n');
        }
        fs::write(match_archive_path(&file), body).expect("写归档");
    }
    file
}

/* ─────────────── 旧算法（r13 及以前：每次为活动集逐条现算键），作对拍基准 ─────────────── */

fn old_scope(store: &mut MatchStore, include_archived: bool) -> Vec<Slot> {
    let archived = include_archived && store.ensure_archive_cache();
    let mut out = Vec::new();
    if archived {
        if let Some(cache) = store
            .archive_cache
            .as_ref()
            .filter(|c| !c.entries.is_empty())
        {
            let active: HashSet<String> = store.records.iter().map(match_record_key).collect();
            for (i, entry) in cache.entries.iter().enumerate() {
                if cache.kept.get(&entry.key) == Some(&i) && !active.contains(&entry.key) {
                    out.push(Slot::Archived(i));
                }
            }
        }
    }
    out.extend((0..store.records.len()).map(Slot::Active));
    // H05 的全局顺序是 (ts, recordKey)；去重基准仍直接从记录重算，不读取键缓存。
    out.sort_by_cached_key(|slot| match *slot {
        Slot::Active(i) => (store.records[i].ts, match_record_key(&store.records[i])),
        Slot::Archived(i) => {
            let entry = &store.archive_cache.as_ref().expect("已加载归档").entries[i];
            (entry.lite.ts, entry.key.clone())
        }
    });
    out
}

fn old_slot_hits(store: &MatchStore, slot: Slot, key: &str) -> bool {
    match slot {
        Slot::Active(i) => record_matches_key(&store.records[i], key),
        Slot::Archived(i) => store.archive_cache.as_ref().is_some_and(|cache| {
            let entry = &cache.entries[i];
            entry.key == key
                || (entry.lite.source_key.as_ref().is_none_or(String::is_empty)
                    && key == format!("ts:{}", entry.lite.ts))
        }),
    }
}

/// 旧算法下列表 IPC 的游标分页：`before` 第一次作为行键出现之前 `limit` 条的行键；不是任何行的键为 `None`。
fn old_page_keys(
    store: &mut MatchStore,
    limit: usize,
    before: &str,
    include_archived: bool,
) -> Option<Vec<String>> {
    let hits = old_scope(store, include_archived);
    let keys: Vec<String> = store
        .materialize(&hits)
        .iter()
        .map(match_record_key)
        .collect();
    let end = keys.iter().position(|key| key == before)?;
    Some(keys[end.saturating_sub(limit)..end].to_vec())
}

/// 旧算法的 `find_record`。
fn old_find(store: &mut MatchStore, key: &str, include_archived: bool) -> Option<MatchRecord> {
    if let Some(found) = store.records.iter().find(|r| record_matches_key(r, key)) {
        return Some(found.clone());
    }
    if !include_archived || key.is_empty() {
        return None;
    }
    let slots = old_scope(store, true);
    let hit = slots
        .into_iter()
        .rev()
        .find(|slot| matches!(slot, Slot::Archived(_)) && old_slot_hits(store, *slot, key))?;
    store.materialize(&[hit]).into_iter().next()
}

fn old_position(store: &MatchStore, key: &str) -> Option<usize> {
    store
        .records
        .iter()
        .position(|r| record_matches_key(r, key))
}

fn slot_ids(slots: &[Slot]) -> Vec<(bool, usize)> {
    slots
        .iter()
        .map(|slot| match *slot {
            Slot::Active(i) => (false, i),
            Slot::Archived(i) => (true, i),
        })
        .collect()
}

/// 要探的键：活动集 / 归档每条的稳定键与 `ts:` 键，外加几条谁都不命中的。
fn probe_keys(store: &mut MatchStore) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for r in &store.records {
        keys.push(match_record_key(r));
        keys.push(format!("ts:{}", r.ts));
    }
    store.ensure_archive_cache();
    if let Some(cache) = store.archive_cache.as_ref() {
        for e in &cache.entries {
            keys.push(e.key.clone());
            keys.push(format!("ts:{}", e.lite.ts));
        }
    }
    keys.push("source:nope".to_string());
    keys.push(format!("legacy:{}", "0".repeat(64)));
    keys.push("ts:1".to_string());
    keys.push(String::new());
    keys
}

/// 记忆在、对齐到当前代次、且与全量重算逐条相同。
fn assert_memo_matches_recompute(store: &MatchStore, label: &str) {
    let memo = store
        .active_keys
        .as_ref()
        .unwrap_or_else(|| panic!("{label}：记忆不该被作废"));
    assert_eq!(memo.rev, store.revision, "{label}：记忆的代次");
    let full: Vec<String> = store.records.iter().map(match_record_key).collect();
    assert_eq!(memo.keys, full, "{label}：增量维护 ≠ 全量重算");
}

/* ───────────────────────────── ① 新旧算法逐条相等 ───────────────────────────── */

struct Case {
    name: &'static str,
    active: Vec<Value>,
    archived: Vec<Value>,
}

fn cases() -> Vec<Case> {
    vec![
        Case {
            name: "全是新记录、归档不相交",
            active: (10..15).map(|i| sourced(T0 + i * MIN)).collect(),
            archived: (1..4).map(|i| sourced(T0 + i * MIN)).collect(),
        },
        Case {
            name: "全是旧记录、归档里两条与活动集同键",
            active: (10..15)
                .map(|i| legacy(T0 + i * MIN, &format!("a{i}")))
                .collect(),
            archived: [5, 6, 10, 11]
                .iter()
                .map(|&i| legacy(T0 + i * MIN, &format!("a{i}")))
                .collect(),
        },
        Case {
            name: "新旧混合、归档内同键多行、两侧都有交叠",
            active: vec![
                legacy(T0 + 10 * MIN, "a"),
                sourced(T0 + 11 * MIN),
                empty_source(T0 + 12 * MIN, "e"),
                sourced(T0 + 13 * MIN),
                legacy(T0 + 14 * MIN, "b"),
            ],
            archived: vec![
                sourced(T0 + MIN),
                sourced(T0 + MIN),
                legacy(T0 + 2 * MIN, "x"),
                legacy(T0 + 2 * MIN, "x"),
                sourced(T0 + 11 * MIN),
                empty_source(T0 + 12 * MIN, "e"),
                legacy(T0 + 3 * MIN, "y"),
            ],
        },
        Case {
            name: "活动集内同一局旧记录重复两条",
            active: vec![
                legacy(T0 + 10 * MIN, "d"),
                legacy(T0 + 10 * MIN, "d"),
                sourced(T0 + 11 * MIN),
            ],
            archived: vec![legacy(T0 + 10 * MIN, "d"), legacy(T0 + 9 * MIN, "z")],
        },
        Case {
            name: "同刻多条：ts 游标命中第一条旧记录，带 sourceKey 的不认 ts 游标",
            active: vec![
                legacy(T0 + 5 * MIN, "s1"),
                legacy(T0 + 5 * MIN, "s2"),
                sourced(T0 + 5 * MIN),
                empty_source(T0 + 6 * MIN, "s4"),
            ],
            archived: vec![legacy(T0 + 5 * MIN, "s3"), sourced(T0 + 4 * MIN)],
        },
        Case {
            name: "活动集为空、归档非空",
            active: Vec::new(),
            archived: vec![legacy(T0 + MIN, "q"), sourced(T0 + 2 * MIN)],
        },
        Case {
            name: "归档为空",
            active: vec![legacy(T0 + MIN, "r"), sourced(T0 + 2 * MIN)],
            archived: Vec::new(),
        },
    ]
}

/// ①：范围（去重）、游标分页、按键定位、归档行查找、归档局数、摘要——记忆版与旧算法逐条相等；
/// 一整轮读下来记忆只建一次。
#[test]
fn active_key_memo_matches_old_algorithm_for_table_of_record_sets() {
    for case in cases() {
        let dir = tempfile::tempdir().expect("临时目录");
        let file = seed(dir.path(), &case.active, &case.archived);
        let mut store = MatchStore::open(&file, opts());
        let name = case.name;
        for include in [false, true] {
            let new_slots = store.scope(include);
            let old_slots = old_scope(&mut store, include);
            assert_eq!(
                slot_ids(&new_slots),
                slot_ids(&old_slots),
                "{name}：scope({include})"
            );
            let old_summary = store.compute_summary(&old_slots, None, include);
            assert_eq!(
                store.summary(None, include),
                old_summary,
                "{name}：summary({include})"
            );
        }
        for key in probe_keys(&mut store) {
            assert_eq!(
                store.active_position(&key),
                old_position(&store, &key),
                "{name}：活动集定位 {key:?}"
            );
            for include in [false, true] {
                let reply = store.view_page_before(2, &key, include);
                let expected = old_page_keys(&mut store, 2, &key, include);
                assert_eq!(
                    !reply.reset,
                    expected.is_some(),
                    "{name}：游标 {key:?} 只按行键定位（含归档 {include}）"
                );
                if let Some(expected) = expected {
                    assert_eq!(
                        reply
                            .records
                            .iter()
                            .map(|row| row.record_key.clone())
                            .collect::<Vec<_>>(),
                        expected,
                        "{name}：游标分页 {key:?}（含归档 {include}）"
                    );
                }
                assert_eq!(
                    store.find_record(&key, include),
                    old_find(&mut store, &key, include),
                    "{name}：find_record {key:?}（含归档 {include}）"
                );
            }
        }
        let old_archived = old_scope(&mut store, true)
            .iter()
            .filter(|slot| matches!(slot, Slot::Archived(_)))
            .count();
        assert_eq!(
            store.archive_index().total,
            old_archived as i64,
            "{name}：归档局数（IR-C-07 去重口径）"
        );
        assert_eq!(
            store.active_key_set(),
            store
                .records
                .iter()
                .map(match_record_key)
                .collect::<HashSet<String>>(),
            "{name}：active_key_set"
        );
        assert_eq!(store.active_keys_builds, 1, "{name}：一轮只读只建一次记忆");
        assert_memo_matches_recompute(&store, name);
    }
}

/* ──────────────────────────── ② 增量维护 = 全量重算 ──────────────────────────── */

/// 确定性伪随机（xorshift64*；不加依赖）。
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n.max(1) as u64) as usize
    }
}

/// 满 2000 条的活动集（每 40 条一条旧记录）+ 几条归档。
fn full_store(dir: &Path) -> MatchStore {
    let active: Vec<Value> = (0..MATCH_ACTIVE_RECORDS_MAX as i64)
        .map(|i| {
            if i % 40 == 0 {
                legacy(T0 + i * MIN, &format!("L{i}"))
            } else {
                sourced(T0 + i * MIN)
            }
        })
        .collect();
    let archived = vec![
        sourced(T0 - 3 * MIN),
        sourced(T0 - 2 * MIN),
        legacy(T0 - MIN, "A"),
        // 与活动集第 1 条同键（「归档已写、Trim WAL 未写」的崩溃窗口）
        sourced(T0 + MIN),
    ];
    let file = seed(dir, &active, &archived);
    MatchStore::open(&file, opts())
}

/// 第 `index` 条的一份「重放」：带 sourceKey 的同一局，换了卡组名（进身份载荷 → 指纹变、要写 WAL）。
fn replay_of(record: &MatchRecord, n: usize) -> Value {
    let mut v = serde_json::to_value(record).expect("序列化");
    v["deckName"] = json!(format!("重放{n}"));
    v
}

/// 第 `index` 条旧记录那一局带上 sourceKey 再来一次（±30 s、同结果同回合）：另记一条，不顶替旧记录。
fn upgrade_of(record: &MatchRecord, n: usize, shift_ms: i64) -> Value {
    let mut v = serde_json::to_value(record).expect("序列化");
    v["sourceKey"] = json!(format!("up-{n}"));
    v["ts"] = json!(record.ts + shift_ms);
    v
}

fn legacy_indices(store: &MatchStore) -> Vec<usize> {
    store
        .records
        .iter()
        .enumerate()
        .filter(|(_, r)| r.source_key.as_ref().is_none_or(String::is_empty))
        .map(|(i, _)| i)
        .collect()
}

fn archetype() -> MatchOppArchetype {
    MatchOppArchetype {
        id: "priest-control".to_string(),
        cloud_id: None,
        confidence: Some(0.9),
        ambiguous: None,
        backfilled: Some(true),
    }
}

/// ②-a 固定脚本：每一种写入点各走一遍（含滚动归档、旧记录顶替后**挪位**），每步之后记忆都与全量重算相同，
/// 且整段只建一次。
#[test]
fn active_key_memo_follows_every_write_site_without_rebuild() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut store = full_store(dir.path());
    assert!(store.active_keys.is_none(), "开档不建记忆");
    let _ = store.scope(true);
    assert_eq!(store.active_keys_builds, 1);
    assert_memo_matches_recompute(&store, "第一次含归档");

    // 落库最新一局：插在末尾，随即滚掉最旧一条（旧记录 L0）
    let newest = T0 + 3000 * MIN;
    store.append_unique(&sourced(newest)).expect("落库");
    assert_eq!(store.len(), MATCH_ACTIVE_RECORDS_MAX);
    assert_memo_matches_recompute(&store, "落库 + 滚动");

    // 晚到的旧局：插在中间（紧跟第一条旧记录之后 1 ms），再滚一条
    let first_legacy = legacy_indices(&store)[0];
    let legacy_ts = store.records[first_legacy].ts;
    let mut late = sourced(legacy_ts + 1);
    late["sourceKey"] = json!("late-1");
    store.append_unique(&late).expect("晚到");
    assert_memo_matches_recompute(&store, "晚到插中间");

    // 旧记录那一局带 sourceKey 再来（+20 s，越过刚插进来的那条）：另记一条插在中间（随即滚掉一条），
    // 旧记录原样留着
    let index = legacy_indices(&store)[0];
    let record = store.records[index].clone();
    assert!(store
        .append_unique(&upgrade_of(&record, 1, 20_000))
        .expect("另记一条"));
    let at = store
        .records
        .iter()
        .position(|r| r.source_key.as_deref() == Some("up-1"))
        .expect("新记录");
    assert_eq!(
        store.records[at - 1].source_key.as_deref(),
        Some("late-1"),
        "插在晚到的那条之后"
    );
    assert_eq!(store.records[at - 2], record, "旧记录原样留着");
    assert_memo_matches_recompute(&store, "旧记录那一局另记一条");

    // 重放合并（同 sourceKey、指纹变）：整条换掉、下标不变
    let index = store
        .records
        .iter()
        .position(|r| r.source_key.as_deref() == Some(format!("m-{newest}").as_str()))
        .expect("最新一局");
    let record = store.records[index].clone();
    assert!(!store.append_unique(&replay_of(&record, 1)).expect("重放"));
    assert_eq!(
        store.records[index].deck_name.as_deref(),
        Some("重放1"),
        "重放合并生效"
    );
    assert_memo_matches_recompute(&store, "重放合并");

    // 改笔记（旧记录用 ts: 键）、补侧车分数、离线回填原型：键都不变
    let legacy_ts = store.records[legacy_indices(&store)[0]].ts;
    assert!(store
        .set_note(&format!("ts:{legacy_ts}"), "复盘")
        .expect("笔记"));
    assert_memo_matches_recompute(&store, "改笔记");
    let key = match_record_key(&store.records[5]);
    assert!(store
        .patch_missing_sidecar(&key, Some(7200.0), None)
        .expect("侧车"));
    assert_memo_matches_recompute(&store, "补侧车分数");
    let rejudged = store
        .rejudge_opp_archetypes(
            |r| r.opp_archetype.is_none().then(|| Some(archetype())),
            false,
        )
        .expect("重判");
    assert!(rejudged.changed > 0);
    assert_memo_matches_recompute(&store, "重判原型");

    // 读路径照常与旧算法一致
    assert_eq!(
        slot_ids(&store.scope(true)),
        slot_ids(&old_scope(&mut store, true))
    );
    assert_eq!(
        store.active_keys_builds, 1,
        "整段写入都是增量维护，没有重建"
    );
}

/// ②-b 伪随机操作序列（固定种子）：写入与读取交错，每步之后记忆 = 全量重算、范围 = 旧算法；整段只建一次。
#[test]
fn active_key_memo_equals_full_recompute_under_random_operations() {
    let dir = tempfile::tempdir().expect("临时目录");
    let mut store = full_store(dir.path());
    let _ = store.scope(true);
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut next_ts = T0 + 5000 * MIN;
    for n in 0..64usize {
        let len = store.records.len();
        let pick = rng.below(len);
        let op = rng.below(9);
        let label = format!("第 {n} 步（op {op}）");
        match op {
            0 => {
                next_ts += MIN;
                store.append_unique(&sourced(next_ts)).expect("落库");
            }
            1 => {
                let mut late = sourced(store.records[pick].ts + 1);
                late["sourceKey"] = json!(format!("late-{n}"));
                store.append_unique(&late).expect("晚到");
            }
            2 => {
                next_ts += MIN;
                store
                    .append_unique(&legacy(next_ts, &format!("N{n}")))
                    .expect("旧记录落库");
            }
            3 => {
                let record = store.records[pick].clone();
                if record.source_key.as_ref().is_some_and(|k| !k.is_empty()) {
                    store.append_unique(&replay_of(&record, n)).expect("重放");
                }
            }
            4 => {
                let legacies = legacy_indices(&store);
                if !legacies.is_empty() {
                    let index = legacies[rng.below(legacies.len())];
                    let record = store.records[index].clone();
                    let shift = [-20_000, 0, 20_000][rng.below(3)];
                    store
                        .append_unique(&upgrade_of(&record, n, shift))
                        .expect("另记一条");
                }
            }
            5 => {
                let record = &store.records[pick];
                let key = if record.source_key.as_ref().is_none_or(String::is_empty) {
                    format!("ts:{}", record.ts)
                } else {
                    match_record_key(record)
                };
                assert!(store.set_note(&key, &format!("笔记{n}")).expect("笔记"));
            }
            6 => {
                let key = match_record_key(&store.records[pick]);
                store
                    .patch_missing_sidecar(&key, Some(6000.0 + n as f64), None)
                    .expect("侧车");
            }
            7 => {
                store
                    .rejudge_opp_archetypes(
                        |r| r.opp_archetype.is_none().then(|| Some(archetype())),
                        false,
                    )
                    .expect("重判");
            }
            _ => {
                let key = match_record_key(&store.records[pick]);
                let _ = store.view_page_before(50, &key, true);
                let _ = store.summary_reply(None, true);
                let _ = store.find_record(&key, true);
            }
        }
        assert_memo_matches_recompute(&store, &label);
        assert_eq!(
            slot_ids(&store.scope(true)),
            slot_ids(&old_scope(&mut store, true)),
            "{label}：范围"
        );
        let archived = old_scope(&mut store, true)
            .into_iter()
            .filter(|slot| matches!(slot, Slot::Archived(_)))
            .collect::<Vec<_>>();
        let expected = archive_index_from_iter(
            archived.iter().map(|slot| store.slot_record(*slot)),
            archive_size(&store.archive_file).expect("stat"),
            store.tz,
        );
        assert_eq!(store.archive_index(), expected, "{label}：归档聚合");
    }
    assert!(store.len() <= MATCH_ACTIVE_RECORDS_MAX);
    assert_eq!(store.active_keys_builds, 1, "整段操作序列只现建一次");
}

/* ──────────────────────────────── ③ 失效条件 ──────────────────────────────── */

/// ③：每一条失效条件——该作废的作废（下次现建、结果仍对），不该作废的原样保留。
#[test]
fn active_key_memo_invalidation_conditions() {
    let dir = tempfile::tempdir().expect("临时目录");
    let file = seed(
        dir.path(),
        &[legacy(T0 + 10 * MIN, "a"), sourced(T0 + 11 * MIN)],
        &[legacy(T0 + MIN, "z"), legacy(T0 + 10 * MIN, "a")],
    );
    let mut store = MatchStore::open(&file, opts());

    // 开档：不建
    assert!(store.active_keys.is_none());
    assert_eq!(store.active_keys_builds, 0);
    // 第一次含归档的范围：建一次
    let _ = store.scope(true);
    assert_eq!(store.active_keys_builds, 1);

    // 写入点已同步：保留，代次跟上
    store
        .append_unique(&legacy(T0 + 12 * MIN, "b"))
        .expect("落库");
    assert_memo_matches_recompute(&store, "已同步的写入");
    assert_eq!(store.active_keys_builds, 1);

    // 漏了同步的写入点（模拟）：bump_revision 见不到 synced → 整份作废，下次现建
    store.records.push(clean(&legacy(T0 + 13 * MIN, "c")));
    store.bump_revision(None);
    assert!(store.active_keys.is_none(), "漏同步的写入：作废");
    let _ = store.scope(true);
    assert_eq!(store.active_keys_builds, 2);
    assert_memo_matches_recompute(&store, "漏同步后现建");

    // 只推代次、没有写入点同步：同样作废
    store.bump_revision(None);
    assert!(store.active_keys.is_none(), "代次推进而未同步：作废");
    let _ = store.view_page_before(10, "ts:1", false);
    assert_eq!(store.active_keys_builds, 3, "游标分页同样走记忆");

    // 条数对不上（绕过代次的改动，模拟）：用之前核条数，不拿旧键
    store.records.push(clean(&sourced(T0 + 14 * MIN)));
    assert!(store.live_active_keys().is_none(), "条数不符：不算数");
    let _ = store.scope(true);
    assert_eq!(store.active_keys_builds, 4);
    store.records.pop();
    store.bump_revision(None);
    let _ = store.scope(true);
    assert_eq!(store.active_keys_builds, 5);
    assert_memo_matches_recompute(&store, "条数核对后现建");

    // WAL 写失败：内存不变、记忆不动
    let wal = store.wal_file.clone();
    let _ = fs::remove_file(&wal);
    fs::create_dir(&wal).expect("WAL 路径被目录占住");
    let before = store.records.len();
    assert!(store.append_unique(&sourced(T0 + 15 * MIN)).is_err());
    assert_eq!(store.records.len(), before);
    assert_memo_matches_recompute(&store, "WAL 写失败");

    // 清除中途失败（WAL 备份读不出：目录）：内存仍是原样，记忆不动
    assert!(store.clear_all().is_err(), "WAL 是目录：备份失败");
    assert_eq!(store.records.len(), before);
    assert_memo_matches_recompute(&store, "清除中途失败");
    fs::remove_dir(&wal).expect("恢复 WAL 路径");

    // 清除被拒（磁盘可能有没备份的历史）：同样不动
    store.snapshot_unprotected = true;
    assert!(store.clear_all().is_err());
    store.snapshot_unprotected = false;
    assert_memo_matches_recompute(&store, "清除被拒");
    assert_eq!(store.active_keys_builds, 5);

    // 清除成功：随活动集一起清空，下次现建（空表）
    store.clear_all().expect("清除");
    assert!(store.active_keys.is_none(), "清除成功：作废");
    assert!(store.scope(true).is_empty());
    assert_eq!(
        store.active_keys_builds, 6,
        "全局排序也使用键缓存；空表只建一次"
    );
    assert!(store.active_key_set().is_empty());
    assert_eq!(store.active_keys_builds, 6);

    // 重开（WAL 重放）：从没有记忆起，第一次用到时现建
    store
        .append_unique(&legacy(T0 + 20 * MIN, "r"))
        .expect("落库");
    assert!(store
        .set_note(&format!("ts:{}", T0 + 20 * MIN), "复盘")
        .expect("笔记"));
    drop(store);
    let mut reopened = MatchStore::open(&file, opts());
    assert!(reopened.active_keys.is_none(), "重放不维护记忆");
    assert_eq!(reopened.len(), 1);
    assert_eq!(
        reopened.active_key_set(),
        HashSet::from([match_record_key(&reopened.records[0])])
    );
    assert_eq!(reopened.active_keys_builds, 1);
}

/* ─────────────────────────── ④ 旧记录路径不再每次重建 ─────────────────────────── */

/// ④：活动集全是旧记录（M-09 的 255–279 ms 路径）。换筛选、分页、对阵矩阵、归档行查找、落库后的摘要、
/// 改笔记、补侧车分数之后都不再整份重建——旧实现每一步都要为活动集逐条算一遍 SHA-256。
#[test]
fn legacy_records_keys_are_built_once_across_filters_reads_and_writes() {
    let dir = tempfile::tempdir().expect("临时目录");
    let active: Vec<Value> = (10..16)
        .map(|i| legacy(T0 + i * MIN, &format!("a{i}")))
        .collect();
    let archived = vec![
        legacy(T0 + MIN, "old1"),
        legacy(T0 + 2 * MIN, "old2"),
        // 与活动集第一条同键：范围里以活动集为准
        legacy(T0 + 10 * MIN, "a10"),
    ];
    let file = seed(dir.path(), &active, &archived);
    let mut store = MatchStore::open(&file, opts());
    let won = MatchFilter {
        result: Some("WON".to_string()),
        ..MatchFilter::default()
    };
    let label_of = |_: &str| -> Option<crate::archetypes::db::ArchetypeLabel> { None };

    let reply = store.summary_reply(None, true);
    assert_eq!(reply.total, 8, "6 条活动 + 2 条只在归档");
    let _ = store.summary_reply(Some(&won), true);
    let _ = store.summary(Some(&won), true);
    let _ = store.view_page(2, None, true);
    let cursor = format!("ts:{}", T0 + 12 * MIN);
    let _ = store.view_page_before(2, &cursor, true);
    let matrix = store.archetype_matrix(None, true, &label_of);
    assert_eq!(matrix.scope, "all");
    let archived_only = match_record_key(&clean(&legacy(T0 + MIN, "old1")));
    assert!(
        store.find_record(&archived_only, true).is_some(),
        "归档行可查"
    );
    assert_eq!(
        store.active_keys_builds, 1,
        "换筛选 / 分页 / 矩阵 / 查找：只建一次"
    );

    store
        .append_unique(&legacy(T0 + 16 * MIN, "a16"))
        .expect("落库");
    let after = store.summary_reply(None, true);
    assert_eq!(after.total, 9);
    assert!(store
        .set_note(&format!("ts:{}", T0 + 11 * MIN), "复盘")
        .expect("笔记"));
    let key = match_record_key(&store.records[0]);
    assert!(store
        .patch_missing_sidecar(&key, Some(7100.0), None)
        .expect("侧车"));
    let _ = store.summary_reply(None, true);
    let _ = store.view_page(50, None, false);
    assert_eq!(
        store.active_keys_builds, 1,
        "落库 / 改笔记 / 补侧车之后仍是增量维护"
    );
    assert_eq!(
        slot_ids(&store.scope(true)),
        slot_ids(&old_scope(&mut store, true))
    );
    assert_memo_matches_recompute(&store, "旧记录路径");
}

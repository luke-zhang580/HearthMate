//! W1-tracker 的金标对拍：把 `fixtures/golden/power/<case>/events.jsonl` 喂进
//! [`hm_core::tracker::Tracker`]，与 `vm.json` 逐字段比对。
//!
//! # 掩码（MASK）
//!
//! 本波的规则表（W1-rules）与战棋（W1-bg）还是空实现（`NoRules` / `NoBg`），
//! 依赖它们的 VM 字段必然对不上。这些字段**从严格比对中剔除**，单独统计：
//! 测试打印「掩码外 / 掩码内」两个通过率，**掩码外必须 100%**。波次 2 去掩码。
//!
//! | 掩码键 | 为什么 | 谁来解掩 |
//! | --- | --- | --- |
//! | `bg`、`bgPool`（整键） | `NoBg` 的两个 VM getter 恒 `None` | W1-bg |
//! | `secrets.candidates`（整数组） | 每项的 `possible` 来自 `secretsEliminatedBy` 的排除集，`triggers`/`manualOnly`/`conditional` 来自 `secretTriggerInfo`；空规则表下全为「未排除、无触发信息」 | W1-rules |
//! | `counters.*Synergy`（全部 86 个协同位） | `idsTouchCounter` 查 43 张 `counterTable`，空表恒 false | W1-rules |
//! | `counters` 的 12 组计数（见 [`MASKED_COUNTER_FIELDS`]） | 值本身由 `countPlayedAgainst` / `countDiedAgainst` / `libramReductionTotal` / `ABYSSAL_CURSE_TOKENS` 按规则表累加 | W1-rules |
//! | `counters` 的 15 组玩家标签计数（同表） | 经 `PLAYER_COUNTER_TAGS[tag]` 落账；空表下 `playerTag` 事件全被丢弃 | W1-rules |
//! | 战棋局的 `opp` 整键与 `counters.opp*` | `resolveOppPid` 在 `bgMode` 下走 `BgOps.isBgTeammate` + `bg.heroesBg`／`bgNextOppPid`，`NoBg` 下恒解析不出对手 | W1-bg |
//!
//! # 两个**不算入**「掩码外必须 100%」的 case 桶
//!
//! 它们不是实现对不上，而是**输入本身无法复现**，各自单独统计并列出差异：
//!
//! 1. `输入未完整导出`（1 个：`real-arena-underground-2026-09-10`）——
//!    `meta.feedsDecksLog` / `feedsArenaLog` 为真，该 case 还喂了 Decks.log / Arena.log，
//!    而金标只导出了 Power 侧输入。没有 Decks.log 就没有卡组绑定，`deck` 与
//!    一切由「牌在不在卡组里」派生的字段（`counters.myNotInDeck` 等）都失真。
//! 2. `分块归属未知`（7 个）——见下。
//!
//! 未进掩码、因此必须逐字节相等的：`game` / `deck` / `opp` / `grave`（含 `pools`）/
//! `board` / `effects` / `discover`、`secrets.count` / `secrets.known`，
//! 以及 `counters` 里其余 60 余个字段。
//!
//! # 已知未覆盖：分块追赶的事件归属
//!
//! `meta.json.chunks` 按**行数**切批，而本波没有解析器（W1-parser 并行），
//! 只有事件流；`events.jsonl` 不带「这条事件属第几批」。批次边界只在
//! `catchup` 标志变化时才有语义（`catchup=false` 的批只多一次 `onChange`，
//! 对 VM 无影响），所以：
//!
//! - 全部批 `catchup` 相同 → 按该值整串喂，语义等价；
//! - 批间 `catchup` 不同（本次金标 7 个 case）→ 无法还原切点。本测试按**首批**的
//!   标志整串喂（`catchup` 的 VM 影响全在 `gameStart` / 首个 `turn` 的时间锚与思考计时，
//!   它们必然落在首批），这 7 个 case 单独统计、不计入「掩码外必须 100%」。
//!   波次 2 接上解析器后按真实行数切批，本桶消失。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use hm_core::events::PowerEvent;
use hm_core::tracker::Tracker;
use hm_golden::cards_fixture::{FixtureCardsDb, SharedCardsDb};
use serde_json::{json, Value};

/// `counters` 里由规则表累加的计数（值本身不可比）。
const MASKED_COUNTER_FIELDS: [&str; 24] = [
    "myPogo",
    "oppPogo",
    "myWatchPost",
    "oppWatchPost",
    "myLibram",
    "oppLibram",
    "myRelic",
    "oppRelic",
    "myTreants",
    "oppTreants",
    "myTreantsDead",
    "oppTreantsDead",
    "myEarthenGolems",
    "oppEarthenGolems",
    "myVolatileSkeletons",
    "oppVolatileSkeletons",
    "myElwynnBoars",
    "oppElwynnBoars",
    "myChaoticTendrils",
    "oppChaoticTendrils",
    "myLibramReduction",
    "oppLibramReduction",
    "myAbyssalCurse",
    "oppAbyssalCurse",
];

/// `counters` 里经 `PLAYER_COUNTER_TAGS` 落账的计数（空表下 `playerTag` 全被丢弃）。
const MASKED_PLAYER_TAG_FIELDS: [&str; 30] = [
    "myCorpses",
    "oppCorpses",
    "myCorpsesSpent",
    "oppCorpsesSpent",
    "myExcavate",
    "oppExcavate",
    "myMaxResources",
    "oppMaxResources",
    "myOverloadOwed",
    "oppOverloadOwed",
    "myOverloadLocked",
    "oppOverloadLocked",
    "myOverloadGame",
    "oppOverloadGame",
    "myHeroPower",
    "oppHeroPower",
    "myJade",
    "oppJade",
    "myGalakrond",
    "oppGalakrond",
    "myCthunAtk",
    "myCthunHp",
    "oppCthunAtk",
    "oppCthunHp",
    "myCthunPieces",
    "oppCthunPieces",
    "myImbue",
    "oppImbue",
    "myStarship",
    "oppStarship",
];

/// 一个 case 的元信息（`meta.json` 里本测试用到的那些键）。
#[derive(Debug)]
struct CaseMeta {
    cards_db: String,
    now_ms: i64,
    has_vm: bool,
    chunks: Vec<Chunk>,
    /// 该 case 的输入不止 Power.log（金标未导出另外那部分）。
    feeds_other_logs: bool,
}

#[derive(Debug, Clone, Copy)]
struct Chunk {
    catchup: bool,
    catchup_final: bool,
}

fn read_meta(dir: &Path) -> CaseMeta {
    let raw = std::fs::read_to_string(dir.join("meta.json")).expect("读 meta.json");
    let v: Value = serde_json::from_str(&raw).expect("解析 meta.json");
    CaseMeta {
        cards_db: v["cardsDb"].as_str().unwrap_or("snapshot").to_string(),
        now_ms: v["nowMs"].as_i64().unwrap_or(0),
        has_vm: v["hasVm"].as_bool().unwrap_or(true),
        feeds_other_logs: v["feedsDecksLog"].as_bool().unwrap_or(false)
            || v["feedsArenaLog"].as_bool().unwrap_or(false),
        chunks: v["chunks"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|c| Chunk {
                        catchup: c["catchup"].as_bool().unwrap_or(false),
                        catchup_final: c["catchupFinal"].as_bool().unwrap_or(true),
                    })
                    .collect()
            })
            .unwrap_or_default(),
    }
}

fn read_events(dir: &Path) -> Result<Vec<PowerEvent>, String> {
    let raw = std::fs::read_to_string(dir.join("events.jsonl"))
        .map_err(|e| format!("读 events.jsonl: {e}"))?;
    raw.lines()
        .filter(|l| !l.trim().is_empty())
        .enumerate()
        .map(|(i, line)| {
            serde_json::from_str::<PowerEvent>(line).map_err(|e| format!("第 {} 行: {e}", i + 1))
        })
        .collect()
}

/// zhCN 快照只建一次。
fn snapshot_db() -> Arc<FixtureCardsDb> {
    use std::sync::OnceLock;
    static CELL: OnceLock<Arc<FixtureCardsDb>> = OnceLock::new();
    CELL.get_or_init(|| {
        let path = hm_golden::repo_root()
            .join("data")
            .join("cards-snapshot-zhCN.json.gz");
        Arc::new(FixtureCardsDb::from_snapshot(&path).expect("读 zhCN 快照"))
    })
    .clone()
}

/// 跑一个 case，返回它的 VM 快照。
fn run_case(dir: &Path, meta: &CaseMeta) -> Result<Value, String> {
    let events = read_events(dir)?;
    let cards: Box<dyn hm_core::CardsDb> = match meta.cards_db.as_str() {
        "fake" => Box::new(FixtureCardsDb::from_seed_file(&dir.join("cards.json"))?),
        "snapshot" => Box::new(SharedCardsDb(snapshot_db())),
        other => return Err(format!("未知 cardsDb 口径 {other}")),
    };
    let now_ms = meta.now_ms;
    let mut tracker = Tracker::new(cards).with_now(Box::new(move || now_ms));

    // 批次标志一致时语义等价；混批时按**首批**的标志整串喂 —— `catchup` 的 VM 影响
    // 全在 `gameStart` / 首个 `turn`（时间锚与思考计时），它们必然落在首批。
    let default_chunk = Chunk {
        catchup: false,
        catchup_final: true,
    };
    let first = meta.chunks.first().copied().unwrap_or(default_chunk);
    let last = meta.chunks.last().copied().unwrap_or(default_chunk);
    tracker.feed_power_events(&events, first.catchup, last.catchup_final);
    if !first.catchup && last.catchup && last.catchup_final {
        tracker.finish_power_catchup();
    }

    Ok(json!({
        "game": tracker.game_vm(),
        "deck": tracker.deck_vm(),
        "opp": tracker.opp_vm(),
        "secrets": tracker.secrets_vm(),
        "grave": tracker.grave_vm(),
        "board": tracker.board_vm(),
        "counters": tracker.counters_vm(),
        "effects": tracker.effects_vm(),
        "discover": tracker.discover_vm(),
        "bg": tracker.bg_vm(),
        "bgPool": tracker.bg_pool_vm(),
    }))
}

/// 掩码后的 `counters`：去掉协同位与两组规则表计数。
fn mask_counters(v: &Value) -> Value {
    let Value::Object(map) = v else {
        return v.clone();
    };
    let mut out = serde_json::Map::new();
    for (k, val) in map {
        if k.ends_with("Synergy")
            || MASKED_COUNTER_FIELDS.contains(&k.as_str())
            || MASKED_PLAYER_TAG_FIELDS.contains(&k.as_str())
        {
            continue;
        }
        out.insert(k.clone(), val.clone());
    }
    Value::Object(out)
}

/// 掩码后的 `secrets`：去掉 `candidates`。
fn mask_secrets(v: &Value) -> Value {
    let Value::Object(map) = v else {
        return v.clone();
    };
    let mut out = map.clone();
    out.remove("candidates");
    Value::Object(out)
}

/// `counters` 的 null / 非 null 之差是否**完全**由掩码字段解释。
///
/// TS 的 `allZero` 会把一整张全零计数表判成 `null`；掩码字段在 Rust 侧恒为 0，
/// 所以「TS 有对象、Rust 是 null」只要对象里**非掩码**字段也全为零/空，
/// 差异就只出在掩码内。
fn nullness_explained_by_mask(present: &Value, bg: bool) -> bool {
    let masked = mask_counters_for(present, bg);
    let Value::Object(map) = masked else {
        return false;
    };
    map.values().all(|v| match v {
        Value::Null => true,
        Value::Array(a) => a.is_empty(),
        Value::Number(n) => n.as_f64().is_some_and(|x| x == 0.0),
        _ => false,
    })
}

/// 战棋局：`resolveOppPid` 的结论来自 `BgOps`。
fn is_bg_case(expected: &Value) -> bool {
    expected["game"]["gameType"]
        .as_str()
        .is_some_and(|gt| gt.starts_with("GT_BATTLEGROUNDS"))
}

/// 掩码后的 `counters`：战棋局再去掉全部 `opp*`。
fn mask_counters_for(v: &Value, bg: bool) -> Value {
    let masked = mask_counters(v);
    if !bg {
        return masked;
    }
    let Value::Object(map) = masked else {
        return Value::Null;
    };
    Value::Object(
        map.into_iter()
            .filter(|(k, _)| !k.starts_with("opp"))
            .collect(),
    )
}

/// 返回 `(掩码外第一处不符, 掩码内是否有不符)`。
fn compare(expected: &Value, actual: &Value, meta: &CaseMeta) -> (Option<String>, bool) {
    let bg = is_bg_case(expected);
    let keys = [
        "game", "deck", "opp", "secrets", "grave", "board", "counters", "effects", "discover",
    ];
    let mut masked_diff = false;
    // 整键掩码
    for k in ["bg", "bgPool"] {
        if !hm_golden::json_eq_canonical(&expected[k], &actual[k]) {
            masked_diff = true;
        }
    }
    for k in keys {
        let (e, a) = (&expected[k], &actual[k]);
        // 整键掩码：战棋局的 opp（对手身份由 BgOps 定），以及喂过别的日志的 case 的 deck
        if (k == "opp" && bg) || (k == "deck" && meta.feeds_other_logs) {
            if !hm_golden::json_eq_canonical(e, a) {
                masked_diff = true;
            }
            continue;
        }
        let (e2, a2) = match k {
            "counters" => {
                if e.is_null() != a.is_null() {
                    let present = if e.is_null() { a } else { e };
                    if nullness_explained_by_mask(present, bg) {
                        masked_diff = true;
                        continue;
                    }
                    return (
                        Some(format!("counters: 一侧为 null（expected={}）", brief(e))),
                        masked_diff,
                    );
                }
                if !hm_golden::json_eq_canonical(e, a) {
                    masked_diff = true;
                }
                (mask_counters_for(e, bg), mask_counters_for(a, bg))
            }
            "secrets" => {
                if e.is_null() != a.is_null() {
                    return (
                        Some(format!("secrets: 一侧为 null（expected={}）", brief(e))),
                        masked_diff,
                    );
                }
                if !hm_golden::json_eq_canonical(e, a) {
                    masked_diff = true;
                }
                (mask_secrets(e), mask_secrets(a))
            }
            _ => (e.clone(), a.clone()),
        };
        if let Some(path) = first_diff(&e2, &a2, k) {
            return (Some(path), masked_diff);
        }
    }
    (None, masked_diff)
}

fn brief(v: &Value) -> String {
    let s = v.to_string();
    if s.len() > 160 {
        format!("{}…", &s[..160])
    } else {
        s
    }
}

/// 第一处不符的路径与两边的值。
fn first_diff(expected: &Value, actual: &Value, path: &str) -> Option<String> {
    if hm_golden::json_eq_canonical(expected, actual) {
        return None;
    }
    match (expected, actual) {
        (Value::Object(e), Value::Object(a)) => {
            let keys: BTreeSet<&String> = e.keys().chain(a.keys()).collect();
            for k in keys {
                let (ev, av) = (
                    e.get(k).unwrap_or(&Value::Null),
                    a.get(k).unwrap_or(&Value::Null),
                );
                if let Some(p) = first_diff(ev, av, &format!("{path}.{k}")) {
                    return Some(p);
                }
            }
            Some(format!("{path}: 键集合不同"))
        }
        (Value::Array(e), Value::Array(a)) => {
            if e.len() != a.len() {
                return Some(format!(
                    "{path}: 长度 expected={} actual={}",
                    e.len(),
                    a.len()
                ));
            }
            for (i, (ev, av)) in e.iter().zip(a).enumerate() {
                if let Some(p) = first_diff(ev, av, &format!("{path}[{i}]")) {
                    return Some(p);
                }
            }
            None
        }
        _ => Some(format!(
            "{path}: expected={} actual={}",
            brief(expected),
            brief(actual)
        )),
    }
}

fn case_dirs() -> Vec<PathBuf> {
    let dir = hm_golden::golden_root().join("power");
    let mut out: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("读 fixtures/golden/power")
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect();
    out.sort();
    out
}

#[test]
fn tracker_vm_matches_golden() {
    if !hm_golden::golden_available() {
        println!("skip: 金标尚未导出");
        return;
    }
    let mut total = 0usize;
    let mut strict_total = 0usize;
    let mut unmasked_ok = 0usize;
    let mut masked_ok = 0usize;
    let mut chunk_unknown = (0usize, 0usize);
    let mut partial_input = (0usize, 0usize);
    let mut failures: Vec<(String, String)> = Vec::new();
    let mut deferred: Vec<(String, String)> = Vec::new();
    let mut errors: Vec<(String, String)> = Vec::new();

    for dir in case_dirs() {
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let meta = read_meta(&dir);
        if !meta.has_vm {
            continue;
        }
        let mixed = meta.chunks.iter().any(|c| c.catchup) && !meta.chunks.iter().all(|c| c.catchup);
        let deferred_case = mixed || meta.feeds_other_logs;
        total += 1;
        if !deferred_case {
            strict_total += 1;
        }
        let expected: Value = match std::fs::read_to_string(dir.join("vm.json"))
            .map_err(|e| e.to_string())
            .and_then(|s| serde_json::from_str(&s).map_err(|e| e.to_string()))
        {
            Ok(v) => v,
            Err(e) => {
                errors.push((name, format!("读 vm.json: {e}")));
                continue;
            }
        };
        let actual = match run_case(&dir, &meta) {
            Ok(v) => v,
            Err(e) => {
                errors.push((name, e));
                continue;
            }
        };
        let (unmasked, masked_diff) = compare(&expected, &actual, &meta);
        if deferred_case {
            let bucket = if mixed {
                &mut chunk_unknown
            } else {
                &mut partial_input
            };
            bucket.1 += 1;
            match unmasked {
                None => bucket.0 += 1,
                Some(path) => deferred.push((name.clone(), path)),
            }
        } else {
            match unmasked {
                None => unmasked_ok += 1,
                Some(path) => failures.push((name.clone(), path)),
            }
        }
        if !masked_diff {
            masked_ok += 1;
        }
    }

    let pct = |n: usize, d: usize| {
        if d == 0 {
            0.0
        } else {
            n as f64 * 100.0 / d as f64
        }
    };
    println!("── W1-tracker 金标对拍 ──");
    println!("case 总数                 : {total}");
    println!(
        "掩码外通过（严格集）      : {unmasked_ok}/{strict_total}（{:.2}%）",
        pct(unmasked_ok, strict_total)
    );
    println!(
        "掩码内也通过（全集）      : {masked_ok}/{total}（{:.2}%）",
        pct(masked_ok, total)
    );
    println!(
        "分块归属未知（混批）      : {}/{} 通过",
        chunk_unknown.0, chunk_unknown.1
    );
    println!(
        "输入未完整导出            : {}/{} 通过",
        partial_input.0, partial_input.1
    );
    if !deferred.is_empty() {
        println!("上面两桶里未通过的 {} 个：", deferred.len());
        for (name, path) in &deferred {
            println!("  {name}: {path}");
        }
    }
    if !errors.is_empty() {
        println!("重放出错 {} 个：", errors.len());
        for (name, e) in errors.iter().take(20) {
            println!("  {name}: {e}");
        }
    }
    if !failures.is_empty() {
        println!("掩码外失败 {} 个：", failures.len());
        for (name, path) in failures.iter().take(40) {
            println!("  {name}: {path}");
        }
    }
    assert!(errors.is_empty(), "有 case 重放出错，见上表");
    assert!(
        failures.is_empty(),
        "掩码外必须 100% 通过，当前 {unmasked_ok}/{strict_total}"
    );
}

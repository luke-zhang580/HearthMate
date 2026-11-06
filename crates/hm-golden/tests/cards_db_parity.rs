//! 生产卡库 ↔ 夹具卡库口径对拍（集成时补）。
//!
//! `hm_core::CardsDb` 有两个实现：
//!
//! | 实现 | 出处 | 用途 |
//! | --- | --- | --- |
//! | [`FixtureCardsDb`] | `hm-golden/src/cards_fixture.rs` | 金标重放（`bg_vm` / `tracker_vm`） |
//! | `hm_data::cards::CardsDb` | hm-data | 生产卡库，hm-app 真正用的那个 |
//!
//! 金标对拍跑的是夹具库，于是「夹具库过了金标」并不等于「生产库过了金标」——
//! 夹具是照着 `archive/electron-ts:src/main/cards.ts` 手抄的子集，抄漏一条没人会发现。本文件逐项比：
//!
//! 1. **战棋随从池**：两库都读随包 `data/cards-snapshot-zhCN.json.gz`，`bg_minions_by_tier()`
//!    全量逐桶逐卡相等（这是 `bgPool` VM 的全部输入）；
//! 2. **战棋 VM**：抽 20 个 `bg != null` 的快照 case，**生产库**读与金标同源的固定历史快照
//!    （[`hm_golden::replay_snapshot`]）重放，与金标 `vm.json` 的 `bg` / `bgPool` 比对（走生产 Tracker，整棵比对）；
//! 3. **构筑 VM**：抽 20 个快照 case，两个库都读随包快照各重放一遍，11 个 VM 的 JSON 必须逐字节相等。
//!    这里比的是 Rust↔Rust：夹具↔金标的那一档由 `tests/tracker_vm.rs` 锁住（全部 power case 的 `vm.json`）。
//!
//! 抽样是**确定性**的：case 目录名排序后按固定步长取，不用随机数。
//!
//! 4. **生成池**：`collectible_pool` / `past_pool` 两边实现口径相同（见夹具库 `collectible_pool`
//!    的注释：不可生成系列、普通生成限制、按卡名去重且 CORE 优先），本文件末尾单列两组对拍。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use hm_core::bg::BgOps;
use hm_core::events::PowerEvent;
use hm_core::tracker::Tracker;
use hm_core::CardsDb as CardsDbTrait;
use hm_golden::cards_fixture::{
    bundled_production_db, production_snapshot_db, FixtureCardsDb, SharedCardsDb, SharedProdDb,
};
use hm_golden::{golden_root, json_eq_canonical, repo_root, require_file, require_golden};
use serde_json::{json, Value};

/// 每档各抽多少个 case。
const SAMPLE: usize = 20;

fn snapshot_file() -> PathBuf {
    repo_root().join("data").join("cards-snapshot-zhCN.json.gz")
}

fn power_root() -> PathBuf {
    golden_root().join("power")
}

fn fixture_db() -> Arc<FixtureCardsDb> {
    use std::sync::OnceLock;
    static CELL: OnceLock<Arc<FixtureCardsDb>> = OnceLock::new();
    CELL.get_or_init(|| {
        Arc::new(FixtureCardsDb::from_snapshot(&snapshot_file()).expect("夹具库读 zhCN 快照"))
    })
    .clone()
}

fn prod_db() -> Arc<hm_data::cards::CardsDb> {
    bundled_production_db().0
}

fn read_meta(dir: &Path) -> Option<(String, bool)> {
    let raw = std::fs::read_to_string(dir.join("meta.json")).ok()?;
    let v: Value = serde_json::from_str(&raw).ok()?;
    Some((
        v["cardsDb"].as_str().unwrap_or("snapshot").to_string(),
        v["hasVm"].as_bool().unwrap_or(true),
    ))
}

fn read_vm(dir: &Path) -> Option<Value> {
    let raw = std::fs::read_to_string(dir.join("vm.json")).ok()?;
    serde_json::from_str(&raw).ok()
}

fn read_events(dir: &Path) -> Result<Vec<PowerEvent>, String> {
    hm_golden::case_events(dir)
}

/// 排序后的快照 case 目录；`want_bg` 时只留 `vm.bg != null` 的。
fn snapshot_cases(want_bg: bool) -> Vec<PathBuf> {
    let root = power_root();
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&root)
        .map(|it| {
            it.filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect()
        })
        .unwrap_or_default();
    dirs.sort();
    dirs.retain(|dir| {
        let Some((cards_db, has_vm)) = read_meta(dir) else {
            return false;
        };
        if cards_db != "snapshot" || !has_vm {
            return false;
        }
        let Some(vm) = read_vm(dir) else {
            return false;
        };
        !want_bg || vm.get("bg").is_some_and(|b| !b.is_null())
    });
    dirs
}

/// 确定性抽样：目录名排序后按固定步长取 `n` 个（不足则全取）。
fn sample(dirs: &[PathBuf], n: usize) -> Vec<&PathBuf> {
    if dirs.len() <= n {
        return dirs.iter().collect();
    }
    let step = dirs.len() / n;
    (0..n).map(|i| &dirs[i * step]).collect()
}

fn tracker_vm(dir: &Path, cards: Box<dyn CardsDbTrait>) -> Result<Value, String> {
    let events = read_events(dir)?;
    let mut tracker = Tracker::new(cards)
        .with_bg(Box::new(BgOps::new()))
        .with_rules(Box::new(hm_core::rules::RuleSet::load(
            &hm_golden::rules_dir(),
        )))
        .with_now(Box::new(|| 0));
    tracker.feed_power_events(&events, false, true);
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

#[test]
fn bg_minion_pool_is_identical() {
    require_file(&snapshot_file());
    let want = fixture_db().bg_minions_by_tier();
    let got = prod_db().bg_minions_by_tier();
    assert_eq!(got.len(), want.len(), "酒馆等级档数不一致");
    for ((gt, gc), (wt, wc)) in got.iter().zip(want.iter()) {
        assert_eq!(gt, wt, "等级桶顺序不一致");
        assert_eq!(gc.len(), wc.len(), "等级 {gt} 的随从数不一致");
        assert_eq!(gc, wc, "等级 {gt} 的随从表（含组内序）不一致");
    }
    // 缓存身份：同一份卡表上连续两次必须是同一个 Arc，否则 BgOps 的缓存判定恒不命中。
    assert!(
        Arc::ptr_eq(&prod_db().bg_minions_by_tier(), &got),
        "生产库的 bg_minions_by_tier 没有缓存住同一个 Arc"
    );
}

#[test]
fn production_db_replays_bg_golden() {
    let _ = require_golden();
    require_file(&snapshot_file());
    let cases = snapshot_cases(true);
    let picked = sample(&cases, SAMPLE);
    assert!(!picked.is_empty(), "没有可用的快照 bg case");
    let cache = tempfile::tempdir().expect("historical cache");
    let db = SharedProdDb(Arc::new(
        production_snapshot_db(&hm_golden::replay_snapshot(), cache.path())
            .expect("production DB with historical input"),
    ));
    let mut checked = 0usize;
    for dir in &picked {
        let expected = read_vm(dir).expect("vm.json");
        let actual = tracker_vm(dir, Box::new(db.clone())).expect("生产 Tracker 重放");
        let got_bg = &actual["bg"];
        let got_pool = &actual["bgPool"];
        let name = dir.file_name().unwrap_or_default().to_string_lossy();
        assert!(
            json_eq_canonical(got_bg, &expected["bg"]),
            "{name}: 生产卡库重放出的 bg 与金标不符"
        );
        assert!(
            json_eq_canonical(got_pool, &expected["bgPool"]),
            "{name}: 生产卡库重放出的 bgPool 与金标不符"
        );
        checked += 1;
    }
    println!(
        "生产卡库 bg 金标：{checked}/{checked} 通过（抽样自 {} 个）",
        cases.len()
    );
}

#[test]
fn production_and_fixture_agree_on_tracker_vm() {
    let _ = require_golden();
    require_file(&snapshot_file());
    let cases = snapshot_cases(false);
    let picked = sample(&cases, SAMPLE);
    assert!(!picked.is_empty(), "没有可用的快照 case");
    let mut checked = 0usize;
    for dir in &picked {
        let name = dir.file_name().unwrap_or_default().to_string_lossy();
        let with_fixture =
            tracker_vm(dir, Box::new(SharedCardsDb(fixture_db()))).expect("夹具库重放");
        let with_prod = tracker_vm(dir, Box::new(SharedProdDb(prod_db()))).expect("生产库重放");
        assert_eq!(
            with_prod, with_fixture,
            "{name}: 生产卡库与夹具卡库跑出的 VM 不一致"
        );
        checked += 1;
    }
    println!(
        "生产库↔夹具库 VM 一致：{checked}/{checked}（抽样自 {} 个）",
        cases.len()
    );
}

/// `collectible_pool` 两库同口径。
///
/// 喂的是**仓库真表里的过滤器**：`genPool.json` 的 `generated` + `manual` 按键序
/// 等距抽 40 条，每条在两个库上各跑一次，返回的卡（id 序列，含顺序）必须逐个相等。
/// 覆盖面比手写几个过滤器大得多——递归 `any`、`ids`、职业限定、费用区间都在真表里。
///
/// 只比 `Wild`：`Standard` 的合法系列在生产库可被运行期 `card-sets-v1.json` 刷新，夹具库只认
/// 内置 [`hm_data::cards::db::STANDARD_SETS`]；本测试的空缓存下两边恰好相同，不代表产品口径。
///
/// `Past` 来源的过滤器另走 `past_pool` 全量对拍，并要求至少比过一条、两边都是 `Some`——
/// 随包 build 不再是过去系列表覆盖的那一版时两边都回 `None`，对拍会静默空转（TST-7）。
#[test]
fn collectible_pool_agrees_between_the_two_dbs() {
    require_file(&snapshot_file());
    let rules = hm_core::rules::RuleSet::load(&repo_root().join("data").join("rules"));
    assert!(rules.rule_data_issues().is_empty(), "仓库规则表应当干净");
    let mut all: Vec<(String, hm_core::rules::gen_pool::GenPoolFilter)> = rules
        .gen_pool()
        .rules()
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    assert!(
        all.len() > 100,
        "生成池规则只有 {} 条，扫描面塌了",
        all.len()
    );
    let picked: Vec<_> = all
        .iter()
        .step_by((all.len() / 40).max(1))
        .take(40)
        .collect();

    let fixture = fixture_db();
    let prod = prod_db();
    let mut past = 0usize;
    for (id, filter) in &all {
        if filter.source == Some(hm_core::rules::gen_pool::GenPoolSource::Past) {
            let f = filter.without_source();
            let want = prod.past_pool(&f, Some("MAGE"));
            assert!(
                want.is_some(),
                "{id}：生产库的过去系列池为 None（随包 build 不在过去系列表的覆盖范围内？）"
            );
            assert_eq!(fixture.past_pool(&f, Some("MAGE")), want, "{id}");
            past += 1;
        }
    }
    assert!(
        past > 0,
        "genPool 里没有 Past 来源的过滤器，past_pool 对拍空转"
    );
    let mut checked = 0usize;
    for (id, filter) in &picked {
        for klass in [None, Some("MAGE")] {
            let ids = |v: Vec<hm_core::cards_db::CardData>| -> Vec<String> {
                v.into_iter().map(|c| c.id).collect()
            };
            let a = ids(CardsDbTrait::collectible_pool(
                fixture.as_ref(),
                filter,
                hm_core::cards_db::CardPoolFormat::Wild,
                klass,
            ));
            let b = ids(CardsDbTrait::collectible_pool(
                prod.as_ref(),
                filter,
                hm_core::cards_db::CardPoolFormat::Wild,
                klass,
            ));
            assert_eq!(a, b, "{id}（klass={klass:?}）：两库的生成池不一致");
            checked += 1;
        }
    }
    assert!(checked >= 40, "抽样面塌了：只比了 {checked} 次");
    println!(
        "collectible_pool 两库一致：{checked} 组（抽样自 {} 条规则），past_pool {past} 条",
        all.len()
    );
}

/// 普通生成限制两库同口径，并核对边界样例：奇闻（POOL-5，`FABLED` / `FABLED_PLUS` 比照
/// 泰坦，明确的同名机制池与 `ids` 豁免）与不可生成系列（RPL-3：旧核心影子 `CORE_HIDDEN`
/// 的过期费用 / 种族不顶替原卡）。
#[test]
fn generation_limits_agree_between_the_two_dbs() {
    use hm_core::cards_db::CardPoolFormat::{Standard, Wild};
    require_file(&snapshot_file());
    let fixture = fixture_db();
    let prod = prod_db();
    for (raw, format, klass, has, lacks) in [
        (
            r#"{"type":"MINION","cost":5,"anyClass":true}"#,
            Standard,
            None,
            "",
            "TIME_211",
        ),
        (
            r#"{"type":"MINION","cost":5,"anyClass":true,"mechanic":"FABLED"}"#,
            Standard,
            None,
            "TIME_211",
            "",
        ),
        (
            r#"{"type":"MINION","cost":10}"#,
            Wild,
            Some("WARLOCK"),
            "",
            "TIME_005",
        ),
        (
            r#"{"cost":10,"mechanic":"FABLED_PLUS"}"#,
            Wild,
            Some("WARLOCK"),
            "TIME_005",
            "",
        ),
        (
            r#"{"anyClass":true,"ids":["TIME_211","TIME_005"]}"#,
            Wild,
            None,
            "TIME_211 TIME_005",
            "",
        ),
        (
            r#"{"type":"MINION","cost":6,"anyClass":true}"#,
            Wild,
            None,
            "",
            "CORE_ICC_910",
        ),
        (
            r#"{"type":"MINION","cost":5,"anyClass":true}"#,
            Wild,
            None,
            "ICC_910",
            "TIME_211",
        ),
        (
            r#"{"type":"MINION","cost":2,"anyClass":true}"#,
            Wild,
            None,
            "MAW_017",
            "CORE_MAW_017",
        ),
        (
            r#"{"type":"MINION","race":"DRAENEI","anyClass":true}"#,
            Wild,
            None,
            "MAW_017",
            "",
        ),
        // `card-support-questions.md` Q25：任务与几张有一手说明的单卡不进普通生成池，点名机制与 `ids` 照常
        (
            r#"{"type":"SPELL","cost":1,"anyClass":true}"#,
            Wild,
            None,
            "",
            "UNG_028 ULD_131 TLC_229",
        ),
        (
            r#"{"type":"SPELL","cost":1,"anyClass":true,"mechanic":"QUEST"}"#,
            Wild,
            None,
            "UNG_028 ULD_131",
            "",
        ),
        (
            r#"{"type":"SPELL","cost":10,"anyClass":true}"#,
            Wild,
            None,
            "",
            "TOY_378",
        ),
        (
            r#"{"type":"MINION","cost":10,"anyClass":true}"#,
            Wild,
            None,
            "",
            "DMF_254",
        ),
        (
            r#"{"anyClass":true,"ids":["TOY_378","DMF_254"]}"#,
            Wild,
            None,
            "TOY_378 DMF_254",
            "",
        ),
    ] {
        let filter: hm_core::rules::gen_pool::GenPoolFilter =
            serde_json::from_str(raw).expect("过滤器 JSON");
        let ids = |db: &dyn CardsDbTrait| -> Vec<String> {
            db.collectible_pool(&filter, format, klass)
                .into_iter()
                .map(|c| c.id)
                .collect()
        };
        let got = ids(fixture.as_ref());
        assert_eq!(
            got,
            ids(prod.as_ref()),
            "{raw}（{format:?}，{klass:?}）：两库的生成池不一致"
        );
        for id in has.split_whitespace() {
            assert!(got.iter().any(|c| c == id), "{raw}：应含 {id}");
        }
        for id in lacks.split_whitespace() {
            assert!(!got.iter().any(|c| c == id), "{raw}：不应含 {id}");
        }
    }
}

/// R21b 补充表：补充表涉及的每张卡，两库给出相同的母卡与衍生卡（两库都只读卡库快照，官网关联数据与
/// Firestone 包都不装，差别只可能来自补充表的接法）。
#[test]
fn related_supplement_agrees_between_the_two_dbs() {
    require_file(&snapshot_file());
    let fixture = fixture_db();
    let prod = SharedProdDb(prod_db());
    let supplement: Value = serde_json::from_str(
        &std::fs::read_to_string(repo_root().join("crates/hm-data/data/related-supplement.json"))
            .expect("读补充表"),
    )
    .expect("补充表是 JSON");
    let mut ids: Vec<String> = Vec::new();
    for (src, entry) in supplement["related"].as_object().expect("related 段") {
        ids.push(src.clone());
        ids.extend(entry["tokens"].as_object().expect("tokens").keys().cloned());
    }
    ids.sort();
    ids.dedup();
    let names = |cards: &[hm_core::cards_db::CardData]| -> Vec<String> {
        cards.iter().map(|c| c.id.clone()).collect()
    };
    for id in &ids {
        let want = CardsDbTrait::related_groups_of(fixture.as_ref(), id);
        let got = CardsDbTrait::related_groups_of(&prod, id);
        assert_eq!(
            (names(&got.parents), names(&got.tokens)),
            (names(&want.parents), names(&want.tokens)),
            "{id}：两库的母卡 / 衍生卡不一致"
        );
    }
    let flamespitter = CardsDbTrait::related_groups_of(&prod, "BE_552");
    assert!(names(&flamespitter.tokens).contains(&"BE_553t".to_string()));
}

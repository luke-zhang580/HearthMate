//! 生产卡库 ↔ 夹具卡库口径对拍（集成时补）。
//!
//! `hm_core::CardsDb` 有两个实现：
//!
//! | 实现 | 出处 | 用途 |
//! | --- | --- | --- |
//! | [`FixtureCardsDb`] | `hm-golden/src/cards_fixture.rs` | 金标重放（`bg_vm` / `tracker_vm`） |
//! | `hm_data::cards::CardsDb` | W1-cards-cloud | 生产卡库，hm-app 真正用的那个 |
//!
//! 金标对拍跑的是夹具库，于是「夹具库过了金标」并不等于「生产库过了金标」——
//! 夹具是照着 `archive/electron-ts:src/main/cards.ts` 手抄的子集，抄漏一条没人会发现。本文件把两者喂同一份
//! `data/cards-snapshot-zhCN.json.gz`，再逐项比：
//!
//! 1. **战棋随从池**：`bg_minions_by_tier()` 全量逐桶逐卡相等（这是 `bgPool` VM 的全部输入）；
//! 2. **战棋 VM**：抽 20 个 `bg != null` 的快照 case，用**生产库**重放，与金标
//!    `vm.json` 的 `bg` / `bgPool` 比对（口径同 `tests/bg_vm.rs`，一样剔除 `sim*`）；
//! 3. **构筑 VM**：抽 20 个快照 case，两个库各重放一遍，11 个 VM 的 JSON 必须逐字节相等。
//!    这里比的是 Rust↔Rust：夹具↔TS 的那一档已由 `tests/tracker_vm.rs` 锁住（413/413）。
//!
//! 抽样是**确定性**的：case 目录名排序后按固定步长取，不用随机数。
//!
//! `collectible_pool` 的签名已由 W2-core 收口成 `(filter, format, klass) -> Vec<CardData>`，
//! 两边实现口径相同（可收藏 / 非 VANILLA / 格式合法 / `card_matches_gen_pool` 命中，
//! 按卡名去重且 CORE 优先），本文件末尾单列一组对拍。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use hm_core::bg::BgOps;
use hm_core::events::PowerEvent;
use hm_core::tracker::Tracker;
use hm_core::CardsDb as CardsDbTrait;
use hm_golden::cards_fixture::{production_snapshot_db, FixtureCardsDb, SharedCardsDb};
use hm_golden::power::ConstructedStub;
use hm_golden::{golden_available, golden_root, json_eq_canonical, repo_root};
use serde_json::{json, Value};

/// 每档各抽多少个 case。
const SAMPLE: usize = 20;

fn snapshot_file() -> PathBuf {
    repo_root().join("data").join("cards-snapshot-zhCN.json.gz")
}

fn power_root() -> PathBuf {
    golden_root().join("power")
}

/// 本测试的临时缓存目录（生产库构造时会去读 `card-sets-v1.json`；空目录即回落内置白名单）。
fn cache_dir() -> PathBuf {
    std::env::temp_dir().join(format!("hm-golden-cardsdb-parity-{}", std::process::id()))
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
    use std::sync::OnceLock;
    static CELL: OnceLock<Arc<hm_data::cards::CardsDb>> = OnceLock::new();
    CELL.get_or_init(|| {
        let dir = cache_dir();
        std::fs::create_dir_all(&dir).expect("建临时缓存目录");
        Arc::new(production_snapshot_db(&snapshot_file(), &dir).expect("生产库读 zhCN 快照"))
    })
    .clone()
}

/// `Arc<hm_data::cards::CardsDb>` 的 trait 转发（`Tracker` 要 `Box<dyn CardsDb>`）。
#[derive(Debug, Clone)]
struct SharedProdDb(Arc<hm_data::cards::CardsDb>);

impl CardsDbTrait for SharedProdDb {
    fn get(&self, card_id: &str) -> Option<&hm_core::cards_db::CardData> {
        CardsDbTrait::get(&*self.0, card_id)
    }
    fn get_by_alias(&self, card_id: &str) -> Option<&hm_core::cards_db::CardData> {
        CardsDbTrait::get_by_alias(&*self.0, card_id)
    }
    fn get_by_dbf(&self, dbf_id: i64) -> Option<&hm_core::cards_db::CardData> {
        CardsDbTrait::get_by_dbf(&*self.0, dbf_id)
    }
    fn related_groups_of(&self, card_id: &str) -> hm_core::cards_db::RelatedGroups {
        CardsDbTrait::related_groups_of(&*self.0, card_id)
    }
    fn secrets_of_class(
        &self,
        class: &str,
        format: hm_core::cards_db::CardPoolFormat,
    ) -> Vec<hm_core::cards_db::CardData> {
        CardsDbTrait::secrets_of_class(&*self.0, class, format)
    }
    fn collectible_pool(
        &self,
        filter: &hm_core::rules::gen_pool::GenPoolFilter,
        format: hm_core::cards_db::CardPoolFormat,
        klass: Option<&str>,
    ) -> Vec<hm_core::cards_db::CardData> {
        CardsDbTrait::collectible_pool(&*self.0, filter, format, klass)
    }
    fn class_of(&self, card_id: &str) -> Option<String> {
        CardsDbTrait::class_of(&*self.0, card_id)
    }
    fn is_dark_gift(&self, card_id: &str) -> bool {
        CardsDbTrait::is_dark_gift(&*self.0, card_id)
    }
    fn pool_looks_like_dark_gifts(&self, ids: &[&str]) -> bool {
        CardsDbTrait::pool_looks_like_dark_gifts(&*self.0, ids)
    }
    fn special_pool_key(&self, ids: &[&str]) -> Option<String> {
        CardsDbTrait::special_pool_key(&*self.0, ids)
    }
    fn is_standard_set(&self, set: &str) -> bool {
        CardsDbTrait::is_standard_set(&*self.0, set)
    }
    /// 必须转发：随从池的 `Arc` 身份就是 `BgOps::bg_pool_vm` 的缓存判定依据。
    fn bg_minions_by_tier(&self) -> hm_core::cards_db::BgMinionPool {
        CardsDbTrait::bg_minions_by_tier(&*self.0)
    }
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

/// 剔除 `sim*` 顶层字段（口径同 `tests/bg_vm.rs`：本版本不移植战斗模拟）。
fn strip_sim_fields(value: &Value) -> Value {
    let Some(obj) = value.as_object() else {
        return value.clone();
    };
    Value::Object(
        obj.iter()
            .filter(|(k, _)| !k.starts_with("sim"))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
    )
}

fn tracker_vm(dir: &Path, cards: Box<dyn CardsDbTrait>) -> Result<Value, String> {
    let events = read_events(dir)?;
    let mut tracker = Tracker::new(cards).with_now(Box::new(|| 0));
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
    if !snapshot_file().is_file() {
        eprintln!("随包快照不存在，跳过");
        return;
    }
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
    if !golden_available() || !snapshot_file().is_file() {
        eprintln!("金标或随包快照不存在，跳过");
        return;
    }
    let cases = snapshot_cases(true);
    let picked = sample(&cases, SAMPLE);
    assert!(!picked.is_empty(), "没有可用的快照 bg case");
    let db = SharedProdDb(prod_db());
    let mut checked = 0usize;
    for dir in &picked {
        let expected = read_vm(dir).expect("vm.json");
        let events = read_events(dir).expect("events.jsonl");
        let mut bg = BgOps::new();
        let mut cs = ConstructedStub::new();
        for ev in &events {
            cs.feed(&mut bg, &db, ev);
        }
        let got_bg = serde_json::to_value(bg.bg_vm(&cs.ctx(&db))).expect("bg VM");
        let got_pool = serde_json::to_value(bg.bg_pool_vm(&cs.ctx(&db))).expect("bgPool VM");
        let name = dir.file_name().unwrap_or_default().to_string_lossy();
        assert!(
            json_eq_canonical(
                &strip_sim_fields(&got_bg),
                &strip_sim_fields(&expected["bg"])
            ),
            "{name}: 生产卡库重放出的 bg 与金标不符"
        );
        assert!(
            json_eq_canonical(&got_pool, &expected["bgPool"]),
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
    if !golden_available() || !snapshot_file().is_file() {
        eprintln!("金标或随包快照不存在，跳过");
        return;
    }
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

/// `collectible_pool`（W2-core 收口后的签名）两库同口径。
///
/// 喂的是**仓库真表里的过滤器**：`genPool.json` 的 `generated` + `manual` 按键序
/// 等距抽 40 条，每条在两个库上各跑一次，返回的卡（id 序列，含顺序）必须逐个相等。
/// 覆盖面比手写几个过滤器大得多——递归 `any`、`ids`、职业限定、费用区间都在真表里。
///
/// 只比 `Wild`：`Standard` 的合法系列在生产库来自 `card-sets-v1.json`（可被运行期刷新），
/// 在夹具库是 `archive/electron-ts:src/main/cards.ts` 的硬编码常量，两者本就不保证同步，比了是假红。
#[test]
fn collectible_pool_agrees_between_the_two_dbs() {
    if !snapshot_file().is_file() {
        eprintln!("随包快照不存在，跳过");
        return;
    }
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
        "collectible_pool 两库一致：{checked} 组（抽样自 {} 条规则）",
        all.len()
    );
}

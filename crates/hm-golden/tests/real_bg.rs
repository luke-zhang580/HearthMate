//! 真实战棋日志的语义断言（B3-18）。
//!
//! `fixtures/golden/power/real-bg-*` 的 `vm.json` / `records.json` 只是 Rust 产出的回归快照；
//! 快照「对不对」要靠这里——每条断言的期望值都来自日志本身（行号见注释），与
//! `review/B3/gt.py` 那种只读 GameState 行的独立实体跟踪器逐张核对过，**不**取自被测代码。
//!
//! 样本（HearthSim/hsreplay-test-data，CC0）：
//!
//! | case | 形态 |
//! | --- | --- |
//! | `real-bg-139963` | 2022 单人，本地 PlayerID 5、酒馆座位 PlayerID 13，第 1 名 |
//! | `real-bg-36393` | 2019 单人，本地 PlayerID 3、酒馆座位 PlayerID 11，第 4 名 |
//! | `real-bg-duo-206605` | 2024 Duo（HSReplay XML 转写），本地 PlayerID 2、队友 3、座位 10 |
//!
//! 检查点用**原始行号**（1 起，按 `\n` 切，含空行）——与日志文本、`gt.py` 的输出同一口径。

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use hm_core::log::power::PowerLogParser;
use hm_core::rules::RuleSet;
use hm_core::tracker::deckstring_impl::HmDeckstring;
use hm_core::tracker::Tracker;
use hm_core::types::{BgPoolVM, BgVM, GameVM, MatchRecord};
use hm_golden::cards_fixture::{FixtureCardsDb, SharedCardsDb};

/// 金标墙钟（`MANIFEST.nowMs`）。
const NOW_MS: i64 = 1_789_819_200_000;

fn rule_set() -> &'static Arc<RuleSet> {
    static CELL: OnceLock<Arc<RuleSet>> = OnceLock::new();
    CELL.get_or_init(|| Arc::new(RuleSet::load(&hm_golden::rules_dir())))
}

fn snapshot_db() -> Arc<FixtureCardsDb> {
    static CELL: OnceLock<Arc<FixtureCardsDb>> = OnceLock::new();
    CELL.get_or_init(|| {
        let path = hm_golden::repo_root()
            .join("data")
            .join("cards-snapshot-zhCN.json.gz");
        Arc::new(
            FixtureCardsDb::from_snapshot(&path)
                .expect("读 zhCN 快照")
                .with_rules(Arc::clone(rule_set())),
        )
    })
    .clone()
}

fn case_dir(case: &str) -> PathBuf {
    hm_golden::golden_root().join("power").join(case)
}

/// 生产 `PowerLogParser` + `Tracker` + `BgOps`，按原始行号分段喂。
struct Replay {
    parser: Arc<Mutex<PowerLogParser>>,
    tracker: Tracker,
    records: Arc<Mutex<Vec<MatchRecord>>>,
    lines: Vec<String>,
    /// 下一条要喂的行（0 起下标 = 行号 - 1）。
    cursor: usize,
}

impl Replay {
    fn open(case: &str) -> Self {
        let text = hm_golden::read_case_text(&case_dir(case), "input.log")
            .unwrap_or_else(|e| panic!("{case}: {e}"));
        let lines = text
            .split('\n')
            .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
            .collect();
        let parser = Arc::new(Mutex::new(PowerLogParser::new()));
        let on_reset = Arc::clone(&parser);
        let records: Arc<Mutex<Vec<MatchRecord>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&records);
        let mut tracker = Tracker::new(Box::new(SharedCardsDb(snapshot_db())))
            .with_now(Box::new(|| NOW_MS))
            .with_rules(Box::new(rule_set().as_ref().clone()))
            .with_bg(Box::new(hm_core::bg::BgOps::new()))
            .with_deckstring(Box::new(HmDeckstring))
            .with_power_reset(Box::new(move || {
                if let Ok(mut p) = on_reset.lock() {
                    p.reset();
                }
            }));
        tracker.on_match = Box::new(move |rec, _| {
            if let Ok(mut out) = sink.lock() {
                out.push(rec);
            }
        });
        Self {
            parser,
            tracker,
            records,
            lines,
            cursor: 0,
        }
    }

    /// 喂到第 `line` 行（含）为止；`usize::MAX` = 整份。
    fn feed_through(&mut self, line: usize) -> &mut Self {
        let stop = line.min(self.lines.len());
        let mut events = Vec::new();
        {
            let mut p = self.parser.lock().expect("解析器锁");
            for raw in &self.lines[self.cursor..stop] {
                if !raw.is_empty() {
                    p.handle_line_into(raw, &mut events);
                }
            }
        }
        self.cursor = stop.max(self.cursor);
        self.tracker.feed_power_events(&events, false, true);
        self
    }

    fn game(&self) -> GameVM {
        self.tracker.game_vm()
    }

    fn bg(&mut self) -> BgVM {
        self.tracker.bg_vm().expect("战棋局必有 BgVM")
    }

    fn pool(&mut self) -> BgPoolVM {
        self.tracker.bg_pool_vm().expect("战棋局必有随从池")
    }

    fn records(&self) -> Vec<MatchRecord> {
        self.records.lock().expect("战绩锁").clone()
    }
}

/// 三份整局日志都只投出一条战绩，模式、本地玩家名与日志一致。
#[test]
fn real_logs_record_exactly_one_match() {
    if !hm_golden::golden_available() {
        return;
    }
    for (case, game_type, my_name) in [
        ("real-bg-139963", "GT_BATTLEGROUNDS", "MuNGGG#2882"),
        ("real-bg-36393", "GT_BATTLEGROUNDS", "BehEh#1355"),
        ("real-bg-duo-206605", "GT_BATTLEGROUNDS_DUO", "BehEh#1355"),
    ] {
        let mut r = Replay::open(case);
        r.feed_through(usize::MAX);
        let recs = r.records();
        assert_eq!(recs.len(), 1, "{case}: 整局只该投出一条战绩");
        assert_eq!(recs[0].game_type.as_deref(), Some(game_type), "{case}");
        assert_eq!(recs[0].my_name.as_deref(), Some(my_name), "{case}");
        // 大厅 8 人 / Duo 4 队都没有「对手」这个概念（L-21）
        assert_eq!(recs[0].opp_name, None, "{case}");
    }
}

/// 回合号就是 GameEntity 的 TURN：139963 第 12983 行才进入 TURN 10。
#[test]
fn game_turn_follows_game_entity_turn() {
    if !hm_golden::golden_available() {
        return;
    }
    let mut r = Replay::open("real-bg-139963-shop");
    r.feed_through(usize::MAX);
    assert_eq!(r.game().turn, 9);
    assert!(r.game().in_game);
    assert!(!r.pool().tiers.is_empty(), "战棋局随从池 VM 非空");
    assert!(r.bg().heroes.iter().all(|h| !h.hero_card_id.is_empty()));
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

fn my_hero_ids(bg: &BgVM) -> Vec<String> {
    bg.heroes
        .iter()
        .filter(|h| h.is_mine == Some(true))
        .map(|h| h.hero_card_id.clone())
        .collect()
}

/// B3-02：本地玩家开局拿到的 `TB_BaconShop_HERO_PH` 是占位，不是 Bob 也不是「我的英雄」。
/// 139963 第 159–202 行 4 名候选进我方手牌（273–278 行的三选一 Choices 同样列出这 4 名）。
#[test]
fn hero_picks_are_offered_while_placeholder_is_in_play() {
    if !hm_golden::golden_available() {
        return;
    }
    let mut r = Replay::open("real-bg-139963-pick");
    r.feed_through(usize::MAX);
    let picks: Vec<String> = r
        .bg()
        .hero_picks
        .unwrap_or_default()
        .into_iter()
        .map(|p| p.hero_card_id)
        .collect();
    assert_eq!(
        sorted(picks),
        sorted(vec![
            "TB_BaconShop_HERO_23".into(),
            "TB_BaconShop_HERO_67".into(),
            "TB_BaconShop_HERO_49_SKIN_A".into(),
            "BG22_HERO_003".into(),
        ]),
        "英雄候选"
    );
    assert!(
        r.bg()
            .heroes
            .iter()
            .all(|h| h.hero_card_id != "TB_BaconShop_HERO_PH"),
        "占位英雄不上屏"
    );
}

/// B3-02：选定的英雄（139963 第 445 行 93 号进 PLAY）才是我方英雄，战绩也记它。
#[test]
fn chosen_hero_replaces_placeholder_everywhere() {
    if !hm_golden::golden_available() {
        return;
    }
    for (case, hero) in [
        ("real-bg-139963", "TB_BaconShop_HERO_49_SKIN_A"),
        ("real-bg-36393", "TB_BaconShop_HERO_38"),
        ("real-bg-duo-206605", "TB_BaconShop_HERO_15"),
    ] {
        let mut r = Replay::open(case);
        r.feed_through(usize::MAX);
        assert_eq!(
            my_hero_ids(&r.bg()),
            vec![hero.to_string()],
            "{case}: 我方英雄行"
        );
        let rec = &r.records()[0];
        assert_eq!(
            rec.bg_hero_card_id.as_deref(),
            Some(hero),
            "{case}: 战绩英雄"
        );
    }
}

/// B3-02：真英雄被当重复拒收时生命不跟踪——36393 的本地英雄 78 号 DAMAGE 一路涨到 52
/// （40 血，第 4 名出局）。以前血线恒为占位的 40。
#[test]
fn chosen_hero_health_is_tracked_to_elimination() {
    if !hm_golden::golden_available() {
        return;
    }
    let mut r = Replay::open("real-bg-36393");
    r.feed_through(usize::MAX);
    let bg = r.bg();
    let mine = bg
        .heroes
        .iter()
        .find(|h| h.is_mine == Some(true))
        .expect("我方英雄行");
    assert_eq!(mine.health, 0, "DAMAGE 52 ≥ HEALTH 40：出局");
    assert_eq!(mine.effective_health, None, "出局后没有有效生命");
    let curve = bg.hp_curve.unwrap_or_default();
    assert!(
        curve.iter().any(|p| p.mine > 0 && p.mine < 40),
        "中途掉过血：{curve:?}"
    );
}

/// B3-02：随从池占用只记我方 PLAY + HAND 的随从。139963 第 12982 行（第 9 回合商店末尾）
/// 我方场上 BGS_055×2、BG21_029、BGS_001、BG_TID_713×2、BGS_127，手牌空（gt.py 核对）。
#[test]
fn pool_holding_matches_board_in_shop_phase() {
    if !hm_golden::golden_available() {
        return;
    }
    let mut r = Replay::open("real-bg-139963-shop");
    r.feed_through(usize::MAX);
    // 2022 年的随从多数已不在随包卡库（2026）的池里，直接核对占用记账本身
    let mut seen: Vec<(String, i64)> = r
        .tracker
        .bg
        .bg_pool_seen
        .iter()
        .map(|(k, v)| (k.clone(), *v))
        .collect();
    seen.sort();
    assert_eq!(
        seen,
        vec![
            ("BG21_029".to_string(), 1),
            ("BGS_001".to_string(), 1),
            ("BGS_055".to_string(), 2),
            ("BGS_127".to_string(), 1),
            ("BG_TID_713".to_string(), 2),
        ]
    );
}

/// 手动排查用：`DBG_CASE=<case> DBG_LINES=12982,20506 cargo test -p hm-golden --test real_bg
/// dump_bg_session -- --ignored --nocapture`，在给定行号打印战棋会话的关键内部字段。
#[test]
#[ignore = "手动排查用，见文档注释"]
fn dump_bg_session() {
    let case = std::env::var("DBG_CASE").unwrap_or("real-bg-139963-shop".into());
    let stops: Vec<usize> = std::env::var("DBG_LINES")
        .unwrap_or("12982".into())
        .split(',')
        .filter_map(|s| s.parse().ok())
        .collect();
    let mut r = Replay::open(&case);
    for s in stops {
        r.feed_through(s);
        let b = &r.tracker.bg;
        println!(
            "== {s} inCombat={} collecting={} frozen={} myHero={} nextOpp={} playerHero={:?}",
            b.bg_in_combat,
            b.bg_board_collecting,
            b.bg_board_frozen,
            b.bg_my_hero_eid,
            b.bg_next_opp_pid,
            b.bg_player_hero
        );
        println!("   held={:?}", b.bg_pool_held);
        println!(
            "   myPlay={:?}",
            b.bg_my_play_minions
                .iter()
                .map(|(k, v)| (*k, v.card_id.clone()))
                .collect::<Vec<_>>()
        );
        println!(
            "   shop={:?}",
            b.bg_shop
                .iter()
                .map(|(k, v)| (*k, v.card_id.clone()))
                .collect::<Vec<_>>()
        );
        println!(
            "   heroes={:?}",
            b.heroes_bg
                .values()
                .map(|h| (
                    h.entity_id,
                    h.player_id,
                    h.hero_card_id.clone(),
                    h.health,
                    h.damage,
                    h.place
                ))
                .collect::<Vec<_>>()
        );
        println!("   game myTurn={} turn={}", r.game().my_turn, r.game().turn);
    }
}

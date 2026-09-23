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

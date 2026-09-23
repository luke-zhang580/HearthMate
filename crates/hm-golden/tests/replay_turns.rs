//! WP-4E / F1-10：本机 Power.log 片段重放（`hm_core::replay`）在真实日志上的逐回合快照与文字战报。
//!
//! 重放走的是与实时追踪同一套生产解析器 + Tracker，所以这里的对照面是**同一份日志实时喂完后**
//! 的产出：`vm.json`（终局 VM）与 `matches.json` / `records.json`（战绩，含逐次打出的 timeline）。
//! 另有只取自日志本身的断言：回合号连续不重、先后手交替、战棋轮数与名次。
//!
//! | case | 形态 |
//! | --- | --- |
//! | `real-arena-underground-2026-09-10` | 地下竞技场，后手（coin），12 个日志回合，胜 |
//! | `real-bg-36393` | 战棋单人（HearthSim CC0），12 轮，第 4 名 |

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use hm_core::replay::{replay_power_lines, replay_report};
use hm_core::tracker::game_round;
use hm_core::types::{MatchReplayVM, MatchSide};
use hm_golden::cards_fixture::{FixtureCardsDb, SharedCardsDb};
use serde_json::Value;

fn snapshot_db() -> Arc<FixtureCardsDb> {
    static CELL: OnceLock<Arc<FixtureCardsDb>> = OnceLock::new();
    CELL.get_or_init(|| {
        let path = hm_golden::repo_root()
            .join("data")
            .join("cards-snapshot-zhCN.json.gz");
        hm_golden::require_file(&path);
        Arc::new(FixtureCardsDb::from_snapshot(&path).expect("读 zhCN 快照"))
    })
    .clone()
}

fn case_dir(case: &str) -> PathBuf {
    hm_golden::require_golden().join("power").join(case)
}

fn read_json(case: &str, name: &str) -> Value {
    let text = hm_golden::read_case_text(&case_dir(case), name)
        .unwrap_or_else(|e| panic!("{case}/{name}: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{case}/{name} 不是 JSON：{e}"))
}

fn replay(case: &str) -> MatchReplayVM {
    let text = hm_golden::read_case_text(&case_dir(case), "input.log")
        .unwrap_or_else(|e| panic!("{case}: {e}"));
    let lines = hm_golden::split_log(&text);
    replay_power_lines(
        lines.iter().copied(),
        Box::new(SharedCardsDb(snapshot_db())),
    )
}

fn card_ids(list: &Value) -> Vec<String> {
    list.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|c| c["cardId"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn real_arena_replay_has_one_snapshot_per_turn_matching_live_tracking() {
    let case = "real-arena-underground-2026-09-10";
    let vm = replay(case);
    assert!(!vm.bg_mode);
    assert_eq!(vm.result.as_deref(), Some("WON"));
    assert_eq!(vm.game_type.as_deref(), Some("GT_UNDERGROUND_ARENA"));
    assert_eq!(vm.truncated, None);
    assert_eq!(vm.turns_capped, None);

    // 日志本身：12 个日志回合，每个一条、不重不漏；后手 → 奇数回合对手、偶数回合我方
    let turns: Vec<i64> = vm.turns.iter().map(|t| t.turn).collect();
    assert_eq!(turns, (1..=12).collect::<Vec<i64>>());
    for t in &vm.turns {
        let want = if t.turn % 2 == 0 {
            MatchSide::Me
        } else {
            MatchSide::Opp
        };
        assert_eq!(t.side, want, "turn {} 的行动方", t.turn);
        assert_eq!(t.round, game_round(t.turn));
        assert!(t.bg.is_none());
    }

    // 逐回合打出 = 实时追踪写进战绩的 timeline（按 回合 × 行动方 计数）
    let records = read_json(case, "matches.json");
    let timeline = records[0]["timeline"]
        .as_array()
        .expect("战绩带 timeline")
        .clone();
    let count = |turn: i64, side: &str| {
        timeline
            .iter()
            .filter(|p| p["turn"].as_i64() == Some(turn) && p["side"].as_str() == Some(side))
            .count()
    };
    let mut total = 0usize;
    for t in &vm.turns {
        assert_eq!(
            t.me.played.len(),
            count(t.turn, "me"),
            "turn {} 我方",
            t.turn
        );
        assert_eq!(
            t.opp.played.len(),
            count(t.turn, "opp"),
            "turn {} 对手",
            t.turn
        );
        total += t.me.played.len() + t.opp.played.len();
    }
    assert_eq!(total, timeline.len(), "timeline 每一条都落在某个回合里");

    // 末回合 = 实时喂完后的终局 VM
    let live = read_json(case, "vm.json");
    let last = vm.turns.last().expect("有快照");
    assert_eq!(last.me.hero_hp, live["game"]["myHeroHp"].as_i64());
    assert_eq!(last.opp.hero_hp, live["game"]["oppHeroHp"].as_i64());
    assert_eq!(last.me.mana_max, live["game"]["myManaMax"].as_i64());
    assert_eq!(Some(last.opp.hand), live["opp"]["handSize"].as_i64());
    assert_eq!(Some(last.opp.deck), live["opp"]["deckCount"].as_i64());
    let mine: Vec<String> = last.me.board.iter().map(|c| c.card_id.clone()).collect();
    assert_eq!(mine, card_ids(&live["board"]["mine"]));
    let opp: Vec<String> = last.opp.board.iter().map(|c| c.card_id.clone()).collect();
    assert_eq!(opp, card_ids(&live["board"]["opp"]));
    // 卡名来自卡库（不是回落的 cardId）
    assert!(last
        .me
        .board
        .iter()
        .all(|c| !c.name.is_empty() && c.name != c.card_id));

    // 文字战报：12 个回合头 + 结果行
    let report = replay_report(&vm, &|_| None);
    let heads = report
        .iter()
        .filter(|l| l.starts_with("第 ") && l.contains(" 回合 · "))
        .count();
    assert_eq!(heads, 12);
    assert_eq!(report.last().map(String::as_str), Some("结果：胜利"));
}

#[test]
fn real_bg_replay_lists_every_round_and_the_final_place() {
    let case = "real-bg-36393";
    let vm = replay(case);
    assert!(vm.bg_mode);
    assert_eq!(vm.game_type.as_deref(), Some("GT_BATTLEGROUNDS"));

    // 日志本身：TURN 到 24（每轮商店 + 战斗各 1），第 4 名
    let rounds: Vec<i64> = vm.turns.iter().map(|t| t.round).collect();
    assert_eq!(rounds, (1..=12).collect::<Vec<i64>>(), "每轮一条");
    assert_eq!(vm.bg_place, Some(4));
    for t in &vm.turns {
        let bg = t.bg.as_ref().expect("战棋快照");
        assert_eq!(t.side, MatchSide::Me);
        // 开局头一两轮标签可能还没到：有值就必须在合法范围内
        assert!(bg.tech_level.is_none_or(|x| (1..=6).contains(&x)), "{bg:?}");
        assert!(bg.place.is_none_or(|x| (1..=8).contains(&x)), "{bg:?}");
    }
    // 末轮 = 实时喂完后的终局 VM（我方英雄行 + 上次战斗阵容）
    let records = read_json(case, "records.json");
    assert_eq!(records[0]["bgPlace"].as_i64(), Some(4));
    assert_eq!(records[0]["turns"].as_i64(), Some(12));
    let live = read_json(case, "vm.json");
    let hero = live["bg"]["heroes"]
        .as_array()
        .and_then(|a| a.iter().find(|h| h["isMine"].as_bool() == Some(true)))
        .expect("我方英雄行");
    let last = vm.turns.last().and_then(|t| t.bg.as_ref()).expect("末轮");
    assert_eq!(last.health, hero["health"].as_i64());
    assert_eq!(last.tech_level, hero["techLevel"].as_i64());
    assert_eq!(last.place, hero["place"].as_i64());
    let board: Vec<String> = last.board.iter().map(|c| c.card_id.clone()).collect();
    assert_eq!(board, card_ids(&live["bg"]["myCombatBoard"]["cards"]));

    let report = replay_report(&vm, &|_| None);
    let heads = report
        .iter()
        .filter(|l| l.starts_with("第 ") && l.ends_with(" 轮"))
        .count();
    assert_eq!(heads, 12);
    assert_eq!(
        report.last().map(String::as_str),
        Some("最终名次：第 4 名"),
        "战棋报名次不报胜负"
    );
}
